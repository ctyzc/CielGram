//! Как уходит обычное сообщение: без звука и отложенно, если так велит режим призрака.
//! Здесь же «в сети», «печатает» и отметки о прочтении по просьбе человека.

use std::{collections::HashMap, sync::Mutex, time::Duration};

use grammers_client::{Client, message::InputMessage, message::Message, tl};
use grammers_session::types::{PeerKind, PeerRef};

use super::{Tx, outbox, previews, to_msg};
use crate::{ghost, model::Event, schedule};

/// Как отправить одно сообщение.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Way {
    pub silent: bool,
    /// Когда Telegram его отправит, по часам сервера.
    pub at: Option<i32>,
}

/// Насколько часы сервера впереди здешних и когда это узнали.
static CLOCK: Mutex<Option<(std::time::Instant, i64)>> = Mutex::new(None);
const CLOCK_FRESH: Duration = Duration::from_secs(600);

async fn server_now(client: &Client) -> anyhow::Result<i64> {
    let known = CLOCK.lock().ok().and_then(|c| *c).filter(|(at, _)| at.elapsed() < CLOCK_FRESH);
    if let Some((_, ahead)) = known {
        return Ok(schedule::now() + ahead);
    }
    let tl::enums::Config::Config(config) = client.invoke(&tl::functions::help::GetConfig {}).await?;
    let ahead = i64::from(config.date) - schedule::now();
    if let Ok(mut clock) = CLOCK.lock() {
        *clock = Some((std::time::Instant::now(), ahead));
    }
    Ok(schedule::now() + ahead)
}

impl Way {
    /// Спрашивается прямо перед отправкой: файл мог грузиться долго.
    pub(super) async fn now(client: &Client) -> anyhow::Result<Self> {
        let manner = ghost::get().manner();
        ghost::touched();
        let at = match manner.later {
            true => Some(i32::try_from(server_now(client).await? + ghost::delay(crate::settings::proxied()))?),
            false => None,
        };
        Ok(Self { silent: manner.silent, at })
    }

    pub(super) fn apply(self, message: InputMessage) -> InputMessage {
        let message = message.silent(self.silent);
        match self.at {
            Some(at) => message.schedule_date(Some(std::time::UNIX_EPOCH + Duration::from_secs(at.max(0) as u64))),
            None => message,
        }
    }

    pub(super) fn plain(self) -> bool {
        self == Self::default()
    }
}

/// Отправленное сразу показывается в чате. Отложенное придёт само, когда наступит его время:
/// до этого у него номер из другой нумерации.
pub(super) async fn finish(client: &Client, tx: &Tx, chat: i64, sent: &Message, way: Way) {
    if way.at.is_some() {
        waits(tx, chat).await;
        return;
    }
    if let Some(p) = previews() {
        p.want(client, tx, chat, sent);
    }
    let mut msg = to_msg(sent);
    msg.chat_id = chat;
    let _ = tx.send(Event::New(msg)).await;
}

/// Список запланированных изменился.
pub(super) async fn waits(tx: &Tx, chat: i64) {
    let _ = tx.send(Event::Scheduled(schedule::Reply::Changed { chat })).await;
}

/// Пересылает сообщения. `bare` — без имени автора.
#[allow(clippy::too_many_arguments)]
pub(super) async fn forward(client: &Client, tx: &Tx, to: i64, target: PeerRef, source: PeerRef, ids: &[i32], place: Option<i32>, bare: bool) -> anyhow::Result<()> {
    let way = Way::now(client).await?;
    if way.plain() && place.is_none() && !bare {
        for m in client.forward_messages(target, ids, source).await?.into_iter().flatten() {
            finish(client, tx, to, &m, way).await;
        }
        return Ok(());
    }
    let request = tl::functions::messages::ForwardMessages {
        silent: way.silent,
        background: false,
        with_my_score: false,
        drop_author: bare,
        drop_media_captions: false,
        from_peer: source.into(),
        id: ids.to_vec(),
        random_id: ids.iter().map(|_| outbox::random_id()).collect(),
        to_peer: target.into(),
        top_msg_id: place,
        reply_to: None,
        schedule_date: way.at,
        schedule_repeat_period: None,
        send_as: None,
        noforwards: false,
        quick_reply_shortcut: None,
        allow_paid_floodskip: false,
        effect: None,
        video_timestamp: None,
        allow_paid_stars: None,
        suggested_post: None,
        from_ephemeral: false,
    };
    let answer = client.invoke(&request).await?;
    if way.at.is_some() {
        waits(tx, to).await;
        return Ok(());
    }
    let new: Vec<i32> = request.random_id.iter().filter_map(|r| outbox::sent_id(&answer, *r)).collect();
    for m in client.get_messages_by_id(target, &new).await?.into_iter().flatten() {
        finish(client, tx, to, &m, way).await;
    }
    Ok(())
}

/// Читает чат по просьбе человека, что бы ни говорил режим призрака. `max` 0 — всё.
pub(super) async fn read(client: &Client, tx: &Tx, refs: &HashMap<i64, PeerRef>, chat: i64, topic: Option<i32>, max: i32) -> anyhow::Result<()> {
    let Some(peer) = refs.get(&chat).copied().filter(|_| !crate::migrated::is_old(max)) else { return Ok(()) };
    if let Some(topic) = topic {
        client.invoke(&tl::functions::messages::ReadDiscussion { peer: peer.into(), msg_id: topic, read_max_id: max }).await?;
    } else if peer.id.kind() == PeerKind::Channel {
        client.invoke(&tl::functions::channels::ReadHistory { channel: peer.into(), max_id: max }).await?;
    } else {
        client.invoke(&tl::functions::messages::ReadHistory { peer: peer.into(), max_id: max }).await?;
    }
    ghost::touched();
    if max == 0 && topic.is_none() {
        let _ = tx.send(Event::ReadInbox { chat, unread: 0, max: 0 }).await;
    }
    Ok(())
}

/// Что собеседник увидит под именем.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Doing {
    Typing,
    Voice,
    Round,
    File,
}

/// «Печатает» и подобное; молчит, если так велит призрак.
pub(super) async fn tell(client: &Client, refs: &HashMap<i64, PeerRef>, chat: i64, topic: Option<i32>, doing: Doing) {
    if ghost::get().typing.on {
        return;
    }
    // Каналу и самому себе сообщать нечего: сервер такое отклонит, и это не ошибка для человека.
    let Some(peer) = refs.get(&chat).copied() else { return };
    let action = match doing {
        Doing::Typing => tl::enums::SendMessageAction::SendMessageTypingAction,
        Doing::Voice => tl::enums::SendMessageAction::SendMessageRecordAudioAction,
        Doing::Round => tl::enums::SendMessageAction::SendMessageRecordRoundAction,
        Doing::File => tl::types::SendMessageUploadDocumentAction { progress: 0 }.into(),
    };
    let _ = client.invoke(&tl::functions::messages::SetTyping { peer: peer.into(), top_msg_id: topic, action }).await;
}

/// Повторяет «отправляет файл», пока жив: Telegram гасит надпись через шесть секунд.
pub(super) struct Telling(tokio::task::JoinHandle<()>);

impl Telling {
    pub(super) fn new(client: &Client, refs: &HashMap<i64, PeerRef>, chat: i64, doing: Doing) -> Self {
        let client = client.clone();
        let refs: HashMap<i64, PeerRef> = refs.get(&chat).map(|p| (chat, *p)).into_iter().collect();
        Self(tokio::spawn(async move {
            loop {
                tell(&client, &refs, chat, None, doing).await;
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }))
    }
}

impl Drop for Telling {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Раз в столько Telegram ждёт подтверждения, что мы ещё в сети.
const REPEAT: Duration = Duration::from_secs(55);

/// Что сказать серверу о присутствии.
fn presence(hide: bool, leave: bool, here: bool, said: Option<bool>, due: bool, touched: bool) -> Option<bool> {
    if hide {
        // Сказали «в сети», а потом скрыли — уходим. Действие могло включить «в сети» само.
        return ((said == Some(true)) || (leave && touched)).then_some(false);
    }
    match (here, said) {
        (true, Some(true)) => due.then_some(true),
        (true, _) => Some(true),
        (false, Some(true)) => Some(false),
        (false, _) => None,
    }
}

/// Следит за окном: «в сети», пока на него смотрят, и «не в сети» сразу после, если так выбрано.
pub(super) async fn keep_presence(client: Client) {
    let mut said: Option<(bool, std::time::Instant)> = None;
    loop {
        tokio::time::sleep(Duration::from_secs(3)).await;
        let rules = ghost::get();
        let due = said.is_none_or(|(_, at)| at.elapsed() >= REPEAT);
        let next = presence(rules.online.on, rules.offline.on, crate::tray::focused(), said.map(|s| s.0), due, ghost::take_touched());
        if let Some(online) = next {
            if client.invoke(&tl::functions::account::UpdateStatus { offline: !online }).await.is_ok() {
                said = Some((online, std::time::Instant::now()));
            } else if !online {
                // Не дошло: попробуем в следующий раз.
                ghost::touched();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::presence;

    #[test]
    fn a_ghost_is_never_shown_online() {
        for (here, due) in [(true, true), (true, false), (false, true)] {
            assert_eq!(presence(true, false, here, None, due, true), None);
            assert_ne!(presence(true, true, here, Some(true), due, true), Some(true));
        }
        // Отправил сообщение — сервер мог включить «в сети»: гасим, но только если просили.
        assert_eq!(presence(true, true, true, None, true, true), Some(false));
        assert_eq!(presence(true, true, true, Some(false), true, false), None);
        // Спрятались, уже показавшись.
        assert_eq!(presence(true, false, true, Some(true), false, false), Some(false));
    }

    #[test]
    fn an_open_status_follows_the_window() {
        assert_eq!(presence(false, false, true, None, true, false), Some(true));
        assert_eq!(presence(false, false, true, Some(true), false, true), None);
        assert_eq!(presence(false, false, true, Some(true), true, false), Some(true));
        assert_eq!(presence(false, false, false, Some(true), false, false), Some(false));
        assert_eq!(presence(false, false, false, Some(false), true, false), None);
        assert_eq!(presence(false, false, false, None, true, false), None);
    }
}
