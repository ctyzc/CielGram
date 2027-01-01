//! Темы в группах (форумы): список тем, сообщения одной темы, отметка о прочтении.
//!
//! Отправка идёт обычным путём: сообщение попадает в тему, если отвечает на её первое
//! сообщение или на любое сообщение внутри неё.

use crate::lang::tr;
use std::collections::HashMap;

use grammers_client::{Client, tl};
use grammers_session::types::{PeerId, PeerRef};

use super::{Tx, previews, to_msg};
use crate::model::{Cmd, Event, Msg, Topic};

/// Сколько сообщений темы берётся за раз.
const PAGE: i32 = 40;

/// Номер общей темы.
const GENERAL: i32 = 1;

/// Тема сообщения (0 — общая) и номер того, на что оно на самом деле отвечает.
pub(super) fn place(raw: &tl::enums::Message) -> (i32, Option<i32>) {
    let (id, header) = match raw {
        tl::enums::Message::Message(m) => (m.id, m.reply_to.as_ref()),
        tl::enums::Message::Service(m) => {
            // Само сообщение о создании темы — её начало.
            if matches!(m.action, tl::enums::MessageAction::TopicCreate(_)) {
                return (m.id, None);
            }
            (m.id, m.reply_to.as_ref())
        }
        tl::enums::Message::Empty(_) => return (0, None),
    };
    let _ = id;
    match header {
        Some(tl::enums::MessageReplyHeader::Header(h)) => split(h.forum_topic, h.reply_to_msg_id, h.reply_to_top_id),
        _ => (0, None),
    }
}

/// В теме «ответ» без `top` — это просто принадлежность к теме, а не цитата.
fn split(forum_topic: bool, reply_to: Option<i32>, top: Option<i32>) -> (i32, Option<i32>) {
    if !forum_topic {
        return (0, reply_to);
    }
    match top {
        Some(top) => (top, reply_to.filter(|r| *r != top)),
        None => (reply_to.unwrap_or(0), None),
    }
}

pub(super) async fn run(client: &Client, tx: &Tx, refs: &HashMap<i64, PeerRef>, cmd: Cmd) -> anyhow::Result<()> {
    let peer = |chat: i64| refs.get(&chat).copied().ok_or_else(|| anyhow::anyhow!(tr("чат не найден", "chat not found")));
    match cmd {
        Cmd::Topics { chat } => {
            let Listed { list, drafts, all } = topics(client, peer(chat)?).await?;
            let _ = tx.send(Event::Topics { chat, list, drafts, all }).await;
        }
        Cmd::TopicSound { chat, topic } => {
            let quiet = sound(client, peer(chat)?, topic).await;
            let _ = tx.send(Event::TopicSound { chat, topic, quiet }).await;
        }
        Cmd::TopicNewer { chat, topic, after } => {
            let mut msgs = page(client, tx, peer(chat)?, chat, topic, after.saturating_add(1), -PAGE).await?;
            msgs.retain(|m| m.id > after);
            let end = msgs.len() < PAGE as usize;
            let _ = tx.send(Event::TopicNewer { chat, topic, after, msgs, end }).await;
        }
        Cmd::ReadTopics { chat } => read_all(client, peer(chat)?).await?,
        Cmd::OpenTopic { chat, topic } => history(client, tx, peer(chat)?, chat, topic, 0).await?,
        Cmd::TopicOlder { chat, topic, before_id } => history(client, tx, peer(chat)?, chat, topic, before_id).await?,
        Cmd::ReadTopic { chat, topic, max_id } => read(client, peer(chat)?, topic, max_id).await?,
        _ => {}
    }
    Ok(())
}

/// Больше этого тем не читаем: запас на самые большие группы.
const MAX_TOPICS: usize = 1000;

fn quiet(settings: &tl::enums::PeerNotifySettings) -> Option<i32> {
    let tl::enums::PeerNotifySettings::Settings(s) = settings;
    s.mute_until
}

struct Listed {
    list: Vec<Topic>,
    drafts: Vec<(i32, String)>,
    all: bool,
}

async fn topics(client: &Client, peer: PeerRef) -> anyhow::Result<Listed> {
    let mut found = Listed { list: Vec::new(), drafts: Vec::new(), all: false };
    let mut known = std::collections::HashSet::new();
    let (mut offset_date, mut offset_id, mut offset_topic) = (0, 0, 0);
    while known.len() < MAX_TOPICS {
        let tl::enums::messages::ForumTopics::Topics(answer) =
            client.invoke(&tl::functions::messages::GetForumTopics { peer: peer.into(), q: None, offset_date, offset_id, offset_topic, limit: 100 }).await?;
        let before = known.len();
        let next = answer.topics.iter().rev().find_map(|t| match t {
            tl::enums::ForumTopic::Topic(t) => Some((t.id, t.top_message, t.date)),
            tl::enums::ForumTopic::Deleted(_) => None,
        });
        known.extend(answer.topics.iter().map(tl::enums::ForumTopic::id));
        let dates: HashMap<i32, i32> = answer
            .messages
            .iter()
            .filter_map(|m| match m {
                tl::enums::Message::Message(m) => Some((m.id, m.date)),
                tl::enums::Message::Service(m) => Some((m.id, m.date)),
                tl::enums::Message::Empty(_) => None,
            })
            .collect();
        let total = answer.count.max(0) as usize;
        read_page(answer, &dates, &mut found);
        // Ничего нового не пришло или пришло всё.
        if known.len() == before || known.len() >= total {
            found.all = true;
            break;
        }
        let Some((id, top, created)) = next else { break };
        (offset_topic, offset_id, offset_date) = (id, top, dates.get(&top).copied().unwrap_or(created));
    }
    Ok(found)
}

fn read_page(answer: tl::types::messages::ForumTopics, dates: &HashMap<i32, i32>, found: &mut Listed) {
    // Последние сообщения тем: у события и у вложения без подписи своего текста нет.
    let names: HashMap<i64, String> = answer
        .users
        .iter()
        .filter_map(|u| match u {
            tl::enums::User::User(u) => Some((u.id, [u.first_name.as_deref(), u.last_name.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" "))),
            _ => None,
        })
        .collect();
    let last: HashMap<i32, String> = answer
        .messages
        .iter()
        .filter_map(|m| {
            let (id, from) = match m {
                tl::enums::Message::Message(m) => (m.id, &m.from_id),
                tl::enums::Message::Service(m) => (m.id, &m.from_id),
                tl::enums::Message::Empty(_) => return None,
            };
            let who = match from {
                Some(tl::enums::Peer::User(u)) => names.get(&u.user_id).map_or("", String::as_str),
                _ => "",
            };
            Some((id, super::list_line(m, who)))
        })
        .collect();
    for t in answer.topics {
        let tl::enums::ForumTopic::Topic(t) = t else { continue };
        // Закреплённые могут прийти и на следующей странице.
        if t.hidden || found.list.iter().any(|x| x.id == t.id) {
            continue;
        }
        if let Some(draft) = &t.draft {
            found.drafts.push((t.id, super::live::draft_text(draft)));
        }
        found.list.push(Topic {
            id: t.id,
            last_text: last.get(&t.top_message).cloned().unwrap_or_default(),
            last_date: dates.get(&t.top_message).map_or(0, |d| i64::from(*d)),
            unread: t.unread_count,
            read_outbox: t.read_outbox_max_id,
            color: t.icon_color as u32,
            pinned: t.pinned,
            closed: t.closed,
            top: t.top_message,
            quiet: quiet(&t.notify_settings),
            title: t.title,
        });
    }
}

/// Звук темы. Не ответил — `None`: тема живёт по настройке группы.
pub(super) async fn sound(client: &Client, peer: PeerRef, topic: i32) -> Option<i32> {
    let peer = tl::types::InputNotifyForumTopic { peer: peer.into(), top_msg_id: topic }.into();
    let ask = tl::functions::account::GetNotifySettings { peer };
    let answer = tokio::time::timeout(std::time::Duration::from_secs(5), client.invoke(&ask)).await;
    answer.ok()?.ok().and_then(|s| quiet(&s))
}

/// Звук темы поменяли на другом устройстве: чат, тема и новая настройка.
pub(super) fn sound_update(u: &tl::enums::Update) -> Option<(i64, i32, Option<i32>)> {
    let tl::enums::Update::NotifySettings(x) = u else { return None };
    let tl::enums::NotifyPeer::NotifyForumTopic(p) = &x.peer else { return None };
    Some((super::live::peer_id(&p.peer), p.top_msg_id, quiet(&x.notify_settings)))
}

/// Что поменялось в темах на другом устройстве.
pub(super) fn event(u: &tl::enums::Update) -> Option<Event> {
    use tl::enums::Update as U;
    let channel = |id| grammers_session::types::PeerId::channel_unchecked(id).bot_api_dialog_id_unchecked();
    match u {
        U::NotifySettings(_) => sound_update(u).map(|(chat, topic, quiet)| Event::TopicSound { chat, topic, quiet }),
        U::DraftMessage(x) if x.saved_peer_id.is_none() => {
            let topic = x.top_msg_id?;
            Some(Event::TopicDraft { chat: super::live::peer_id(&x.peer), topic, text: super::live::draft_text(&x.draft) })
        }
        U::ReadChannelDiscussionInbox(x) => Some(Event::TopicRead { chat: channel(x.channel_id), topic: x.top_msg_id, max: x.read_max_id }),
        U::ReadChannelDiscussionOutbox(x) => Some(Event::TopicOutbox { chat: channel(x.channel_id), topic: x.top_msg_id, max: x.read_max_id }),
        U::PinnedForumTopic(x) => Some(Event::TopicsChanged { chat: super::live::peer_id(&x.peer) }),
        U::PinnedForumTopics(x) => Some(Event::TopicsChanged { chat: super::live::peer_id(&x.peer) }),
        _ => None,
    }
}

/// К чему относится черновик: у общей темы он лежит у самого чата.
pub(super) fn draft_place(topic: Option<i32>) -> Option<tl::enums::InputReplyTo> {
    let topic = topic.filter(|t| *t != GENERAL)?;
    Some(
        tl::types::InputReplyToMessage {
            reply_to_msg_id: topic,
            top_msg_id: Some(topic),
            reply_to_peer_id: None,
            quote_text: None,
            quote_entities: None,
            quote_offset: None,
            monoforum_peer_id: None,
            todo_item_id: None,
            poll_option: None,
            quote_rich: None,
        }
        .into(),
    )
}

/// Сообщения из ответа в виде библиотеки (с отправителями и вложениями), от старых к новым.
async fn load(client: &Client, tx: &Tx, peer: PeerRef, chat: i64, answer: tl::enums::messages::Messages) -> anyhow::Result<Vec<Msg>> {
    use tl::enums::messages::Messages as M;
    let raw = match answer {
        M::Messages(x) => x.messages,
        M::Slice(x) => x.messages,
        M::ChannelMessages(x) => x.messages,
        M::NotModified(_) => Vec::new(),
    };
    let mut ids: Vec<i32> = raw.iter().map(|m| m.id()).collect();
    ids.sort_unstable();
    let mut msgs = Vec::new();
    if ids.is_empty() {
        return Ok(msgs);
    }
    for m in client.get_messages_by_id(peer, &ids).await?.into_iter().flatten() {
        if let Some(p) = previews() {
            p.want(client, tx, chat, &m);
        }
        msgs.push(to_msg(&m));
    }
    Ok(msgs)
}

/// Кусок темы по правилам `getHistory`: `add_offset` сдвигает его в сторону новых.
async fn page(client: &Client, tx: &Tx, peer: PeerRef, chat: i64, topic: i32, offset_id: i32, add_offset: i32) -> anyhow::Result<Vec<Msg>> {
    let ask = tl::functions::messages::GetReplies { peer: peer.into(), msg_id: topic, offset_id, offset_date: 0, add_offset, limit: PAGE, max_id: 0, min_id: 0, hash: 0 };
    let answer = client.invoke(&ask).await?;
    load(client, tx, peer, chat, answer).await
}

/// Кусок темы вокруг сообщения.
pub(super) async fn around(client: &Client, tx: &Tx, peer: PeerRef, chat: i64, topic: i32, id: i32) -> anyhow::Result<Vec<Msg>> {
    page(client, tx, peer, chat, topic, id.saturating_add(1), -PAGE / 2).await
}

/// Поиск внутри одной ветки, от новых к старым.
pub(super) async fn search(client: &Client, tx: &Tx, peer: PeerRef, chat: i64, topic: i32, query: &str) -> anyhow::Result<Vec<Msg>> {
    let mut msgs = find(client, tx, peer, chat, topic, query, tl::enums::MessagesFilter::InputMessagesFilterEmpty, 50).await?;
    msgs.reverse();
    Ok(msgs)
}

pub(super) fn author(who: i64) -> Option<PeerId> {
    PeerId::from_bot_api_dialog_id(who)
}

/// Сообщения одного автора. Участника могли ни разу не видеть отдельно, поэтому адрес ему даёт
/// его же сообщение `at`.
pub(super) async fn search_from(client: &Client, tx: &Tx, peer: PeerRef, chat: i64, who: PeerId, at: i32) -> anyhow::Result<Vec<Msg>> {
    use grammers_session::types::PeerKind;
    let bare = who.bare_id().unwrap_or_default();
    let from = match who.kind() {
        PeerKind::User => tl::types::InputPeerUserFromMessage { peer: peer.into(), msg_id: at, user_id: bare }.into(),
        PeerKind::Channel if who == peer.id => peer.into(),
        PeerKind::Channel => tl::types::InputPeerChannelFromMessage { peer: peer.into(), msg_id: at, channel_id: bare }.into(),
        PeerKind::Chat => peer.into(),
    };
    let mut ask = question("", None, tl::enums::MessagesFilter::InputMessagesFilterEmpty, 100, peer);
    ask.from_id = Some(from);
    let answer = client.invoke(&ask).await?;
    let mut msgs = load(client, tx, peer, chat, answer).await?;
    msgs.reverse();
    Ok(msgs)
}

#[allow(clippy::too_many_arguments)]
async fn find(client: &Client, tx: &Tx, peer: PeerRef, chat: i64, topic: i32, query: &str, filter: tl::enums::MessagesFilter, limit: i32) -> anyhow::Result<Vec<Msg>> {
    let answer = client.invoke(&question(query, Some(topic), filter, limit, peer)).await?;
    load(client, tx, peer, chat, answer).await
}

/// Все закреплённые чата или одной темы, от новых к старым.
pub(super) async fn pins(client: &Client, tx: &Tx, peer: PeerRef, chat: i64, topic: Option<i32>) -> anyhow::Result<Vec<Msg>> {
    let answer = client.invoke(&question("", topic, tl::enums::MessagesFilter::InputMessagesFilterPinned, 100, peer)).await?;
    let mut msgs = load(client, tx, peer, chat, answer).await?;
    msgs.reverse();
    Ok(msgs)
}

fn question(query: &str, topic: Option<i32>, filter: tl::enums::MessagesFilter, limit: i32, peer: PeerRef) -> tl::functions::messages::Search {
    tl::functions::messages::Search {
        peer: peer.into(),
        q: query.to_string(),
        from_id: None,
        saved_peer_id: None,
        saved_reaction: None,
        top_msg_id: topic,
        filter,
        min_date: 0,
        max_date: 0,
        offset_id: 0,
        add_offset: 0,
        limit,
        max_id: 0,
        min_id: 0,
        hash: 0,
    }
}

/// Последнее закреплённое сообщение темы.
pub(super) async fn pinned(client: &Client, tx: &Tx, peer: PeerRef, chat: i64, topic: i32) {
    if let Ok(mut found) = find(client, tx, peer, chat, topic, "", tl::enums::MessagesFilter::InputMessagesFilterPinned, 1).await {
        let _ = tx.send(Event::TopicPinned { chat, topic, msg: found.pop() }).await;
    }
}

/// Отмечает прочитанными все темы: одной отметкой на чат Telegram этого не делает.
async fn read_all(client: &Client, peer: PeerRef) -> anyhow::Result<()> {
    if crate::ghost::reads() {
        return Ok(());
    }
    for t in topics(client, peer).await?.list.iter().filter(|t| t.unread > 0) {
        read(client, peer, t.id, t.top).await?;
    }
    Ok(())
}

/// `before_id == 0` — открыть тему, иначе подгрузить более старые.
async fn history(client: &Client, tx: &Tx, peer: PeerRef, chat: i64, topic: i32, before_id: i32) -> anyhow::Result<()> {
    // Ниже этого номера в общей теме остаётся только переписка старой группы.
    if crate::migrated::is_old(before_id) && topic != GENERAL {
        let _ = tx.send(Event::TopicHistory { chat, topic, msgs: Vec::new(), older: true }).await;
        return Ok(());
    }
    if crate::migrated::is_old(before_id) {
        let mut msgs = Vec::new();
        super::older_part(client, tx, chat, peer, before_id, PAGE as usize, &mut msgs).await?;
        msgs.reverse();
        let _ = tx.send(Event::TopicHistory { chat, topic, msgs, older: true }).await;
        return Ok(());
    }
    let mut msgs = page(client, tx, peer, chat, topic, before_id, 0).await?;
    // Общая тема продолжается перепиской группы, из которой получился форум.
    if topic == GENERAL && msgs.len() < PAGE as usize {
        let mut old = Vec::new();
        match super::older_part(client, tx, chat, peer, 0, PAGE as usize - msgs.len(), &mut old).await {
            Err(e) if msgs.is_empty() => return Err(e),
            _ => {}
        }
        old.reverse();
        old.append(&mut msgs);
        msgs = old;
    }
    let _ = tx.send(Event::TopicHistory { chat, topic, msgs, older: before_id != 0 }).await;
    // Прочитанной тему отмечает окно: только оно знает, видят ли её.
    if before_id == 0 {
        pinned(client, tx, peer, chat, topic).await;
    }
    Ok(())
}

async fn read(client: &Client, peer: PeerRef, topic: i32, max_id: i32) -> anyhow::Result<()> {
    if !crate::ghost::reads() {
        client
            .invoke(&tl::functions::messages::ReadDiscussion { peer: peer.into(), msg_id: topic, read_max_id: max_id })
            .await?;
    }
    Ok(())
}

/// Демо: что отвечает «Telegram» в группе с темами. `true` — команда обработана здесь.
pub(super) async fn demo(cmd: &Cmd, tx: &Tx, sent: &mut i32) -> bool {
    const CHAT: i64 = 2;
    let msg = |id: i32, topic: i32, text: String| Msg {
        id,
        chat_id: CHAT,
        outgoing: false,
        sender: "Анна".into(),
        text,
        date: 1_790_000_000 - 60 * i64::from(10_000 - id),
        reply_to: None,
        edited: false,
        spans: Vec::new(),
        reactions: Vec::new(),
        service: None,
        read: false,
        media: None,
        forwarded: None,
        deleted: false,
        history: Vec::new(), history_at: Vec::new(),
        link: None,
        group: None,
        topic,
        sender_id: 0, views: 0, signature: String::new(), markup: None,
        thread: 0,
        replies: None, quote: None, silent: false, forwards: 0, about: None,
    };
    match cmd {
        Cmd::Topics { chat } => {
            let topic = |id, title: &str, unread, color, pinned, closed| Topic {
                id,
                title: title.into(),
                last_text: format!("Последнее сообщение в теме «{title}»"),
                last_date: crate::days::now() - i64::from(id) * 600,
                unread,
                read_outbox: 0,
                color,
                pinned,
                closed,
                top: id + 12,
                // «Идеи» — без звука, хотя у самой группы звук есть.
                quiet: (id == 200).then_some(i32::MAX),
            };
            let list = vec![
                topic(1, "Общая", 0, 0x6fb9f0, true, false),
                topic(100, "Сборка и релизы", 3, 0x8eee98, false, false),
                topic(200, "Идеи", 1, 0xffd67e, false, false),
                topic(300, "Старое", 0, 0xfb6f5f, false, true),
            ];
            let drafts = vec![(200, "Черновик с телефона".to_string())];
            let _ = tx.send(Event::Topics { chat: *chat, list, drafts, all: true }).await;
        }
        // Вся группа одной лентой: темы вперемешку, как отдаёт Telegram.
        Cmd::OpenChat(chat) if *chat == CHAT => {
            let msgs = [(3, 0), (4, 0), (101, 100), (102, 100), (201, 200), (103, 100), (5, 0), (104, 100), (202, 200), (301, 300), (105, 100), (106, 100), (6, 0), (203, 200), (107, 100), (7, 0)]
                .into_iter()
                .enumerate()
                .map(|(i, (id, topic))| Msg { date: 1_790_000_000 + 60 * i as i64, ..msg(id, topic, format!("Тема {}, сообщение {id}", topic.max(1))) })
                .collect();
            let _ = tx.send(Event::History { chat: *chat, msgs, older: false }).await;
        }
        Cmd::OpenTopic { chat, topic } => {
            let (first, mark) = if *topic == 1 { (2, 0) } else { (*topic + 1, *topic) };
            let mut msgs: Vec<Msg> = (first..first + 12).map(|id| msg(id, mark, format!("Тема {topic}, сообщение {id}"))).collect();
            if *topic == GENERAL && std::env::var_os("CIEL_DEMO_MIGRATED").is_some() {
                // Даты — как у сообщений перед началом темы: демо считает дату из номера, а он тут отрицательный.
                let old = (1..21).map(|i| Msg { id: crate::migrated::old_id(i), ..msg(i - 100, 0, format!("Из старой группы, сообщение {i}")) });
                msgs.splice(0..0, old);
            }
            let _ = tx.send(Event::TopicHistory { chat: *chat, topic: *topic, msgs, older: false }).await;
            let pin = (*topic == 100).then(|| msg(103, 100, "Правила темы".into()));
            let _ = tx.send(Event::TopicPinned { chat: *chat, topic: *topic, msg: pin }).await;
        }
        // Номер темы виден по номеру сообщения: переход из поиска попадает в свою тему.
        Cmd::Jump { chat, id } if *chat == CHAT => {
            let topic = if *id > 100 { id / 100 * 100 } else { 0 };
            let first = topic.max(1) + 1;
            let msgs = (first..first + 12).map(|i| msg(i, topic, format!("Тема {}, сообщение {i}", topic.max(1)))).collect();
            let _ = tx.send(Event::Around { chat: *chat, msgs, target: *id }).await;
        }
        Cmd::Search { chat, topic, query } if *chat == CHAT => {
            let topics = topic.map_or(vec![100, 200, 300], |t| vec![t]);
            let msgs = topics.into_iter().map(|t| msg(t + 5, if t == GENERAL { 0 } else { t }, format!("Тема {t}: {query}"))).collect();
            let _ = tx.send(Event::SearchResults { chat: *chat, query: query.clone(), msgs }).await;
        }
        Cmd::TopicSound { chat, topic } => {
            let _ = tx.send(Event::TopicSound { chat: *chat, topic: *topic, quiet: None }).await;
        }
        Cmd::TopicNewer { chat, topic, after } => {
            let _ = tx.send(Event::TopicNewer { chat: *chat, topic: *topic, after: *after, msgs: Vec::new(), end: true }).await;
        }
        Cmd::ReadTopics { .. } => {}
        Cmd::TopicOlder { chat, topic, .. } => {
            let _ = tx.send(Event::TopicHistory { chat: *chat, topic: *topic, msgs: Vec::new(), older: true }).await;
        }
        Cmd::ReadTopic { .. } => {}
        Cmd::Send { chat, text, reply_to, .. } if *chat == CHAT => {
            // Номера демо-сообщений темы N идут сразу после N, по этому и узнаём тему ответа.
            let root = reply_to.filter(|r| *r >= 100);
            let topic = root.map_or(0, |r| r / 100 * 100);
            *sent += 1;
            let mut m = msg(5000 + *sent, topic, text.clone());
            m.outgoing = true;
            m.reply_to = reply_to.filter(|r| *r != topic);
            let _ = tx.send(Event::New(m)).await;
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::{draft_place, event, split, tl};
    use crate::model::Event;

    #[test]
    fn changes_from_other_devices_name_their_topic() {
        let peer = || tl::enums::Peer::Channel(tl::types::PeerChannel { channel_id: 5 });
        let chat = super::super::live::peer_id(&peer());
        let settings = tl::types::PeerNotifySettings {
            show_previews: None, silent: None, mute_until: Some(77), ios_sound: None, android_sound: None, other_sound: None,
            stories_muted: None, stories_hide_sender: None, stories_ios_sound: None, stories_android_sound: None, stories_other_sound: None,
        };
        let update = |peer| tl::types::UpdateNotifySettings { peer, notify_settings: settings.clone().into() }.into();
        let topic = tl::types::NotifyForumTopic { peer: peer(), top_msg_id: 9 }.into();
        assert!(matches!(event(&update(topic)), Some(Event::TopicSound { chat: c, topic: 9, quiet: Some(77) }) if c == chat));
        assert!(event(&update(tl::enums::NotifyPeer::NotifyUsers)).is_none());
        let draft = |top_msg_id| {
            let draft = tl::types::DraftMessageEmpty { date: None }.into();
            tl::types::UpdateDraftMessage { peer: peer(), top_msg_id, saved_peer_id: None, draft }.into()
        };
        assert!(matches!(event(&draft(Some(9))), Some(Event::TopicDraft { topic: 9, .. })));
        assert!(event(&draft(None)).is_none(), "черновик всего чата сюда не относится");
    }

    #[test]
    fn a_draft_of_the_general_topic_belongs_to_the_chat() {
        assert!(draft_place(None).is_none() && draft_place(Some(1)).is_none());
        assert!(matches!(draft_place(Some(9)), Some(tl::enums::InputReplyTo::Message(m)) if m.top_msg_id == Some(9)));
    }

    #[test]
    fn a_reply_to_the_topic_root_is_not_a_quote() {
        // Обычное сообщение в теме 100.
        assert_eq!(split(true, Some(100), None), (100, None));
        // Ответ на сообщение 105 внутри темы 100.
        assert_eq!(split(true, Some(105), Some(100)), (100, Some(105)));
        assert_eq!(split(true, Some(100), Some(100)), (100, None));
        // Ответ в общей теме.
        assert_eq!(split(false, Some(7), None), (0, Some(7)));
        assert_eq!(split(false, Some(7), Some(5)), (0, Some(7)));
    }
}
