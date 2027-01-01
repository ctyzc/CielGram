//! Неоткрытые аккаунты: лёгкий поток, который только слушает новые сообщения, чтобы о них
//! сообщить и посчитать непрочитанные. Историю не читает, ничего не помечает прочитанным и
//! своих файлов не пишет, кроме состояния обновлений внутри сессии этого аккаунта и фото
//! написавшего для уведомления.
//! Перед открытием аккаунта его поток останавливается: файл сессии нужен окну.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use grammers_client::{Client, update::Update};
use grammers_mtsender::{SenderPool, UpdatesConfiguration};
use grammers_session::storages::SqliteSession;

use super::{Stopper, fetch_photo, load_json, name_of, raw_event, setting};
use crate::calls::engine::Update as Call;
use crate::filters::Filters;
use crate::lang::tr;
use crate::model::{Chat, ChatKind, Event};
use crate::notify::{Rules, Scope};
use crate::tray::Answer;

/// Ответ из окошка уведомления: чат и что написали.
pub type Replies = tokio::sync::mpsc::UnboundedSender<(i64, Answer, String)>;

/// Старше этого сообщение только считается: после долгого перерыва их приходит пачка.
const FRESH: i64 = 120;

pub enum Watch {
    /// Сколько непрочитанных в чатах со звуком.
    Unread(u32),
    Message { id: i64, chat: String, text: String, silent: bool, tone: Option<i64>, answer: Option<Answer> },
    /// Ответ из окошка не ушёл.
    Unsent { id: i64, chat: String, error: String },
    /// Звонят: сигнала здесь нет, только уведомление. `call` отдают открывающему аккаунт.
    Ringing { user: i64, name: String, call: Call },
    /// Звонок кончился, так и не открытый.
    Missed { call: i64 },
}

/// Что из обновления о звонке стоит передать окну. Старое после перерыва не в счёт.
fn call_news(update: Call, now: i64, name: impl Fn(i64) -> String) -> Option<Watch> {
    match update {
        Call::Requested { user, date, .. } if now - date < FRESH => Some(Watch::Ringing { user, name: name(user), call: update }),
        Call::Discarded { id, .. } => Some(Watch::Missed { call: id }),
        _ => None,
    }
}

struct Info {
    name: String,
    muted: bool,
    archived: bool,
    forum: bool,
    unread: u32,
    top: i32,
}

/// Счётчики чатов: начинаются с кэша списка этого аккаунта.
#[derive(Default)]
struct Counter(HashMap<i64, Info>);

impl Counter {
    fn new(chats: Vec<Chat>) -> Self {
        Self(chats.into_iter().map(|c| (c.id, Info { name: c.name, muted: c.muted, archived: c.archived, forum: c.forum, unread: c.unread.max(0) as u32, top: c.top })).collect())
    }

    fn mute(&mut self, changed: &[(i64, bool)]) {
        for (chat, muted) in changed {
            if let Some(c) = self.0.get_mut(chat) {
                c.muted = *muted;
            }
        }
    }

    /// Входящее сообщение. Возвращает имя чата, если о нём стоит сообщить: у чата есть звук
    /// или в сообщении упомянули меня. `topic` — молчит ли тема форума, для остальных `None`.
    fn incoming(&mut self, chat: i64, id: i32, name: &str, mentioned: bool, quiet: bool, topic: Option<bool>) -> Option<String> {
        let info = self.0.entry(chat).or_insert_with(|| Info { name: name.to_string(), muted: quiet, archived: false, forum: false, unread: 0, top: 0 });
        if id <= info.top {
            return None;
        }
        info.top = id;
        info.unread += 1;
        (!topic.unwrap_or(info.muted) || mentioned).then(|| info.name.clone())
    }

    /// Со звуком ли чат, если это форум: в нём решает тема.
    fn forum_muted(&self, chat: i64) -> Option<bool> {
        self.0.get(&chat).filter(|c| c.forum).map(|c| c.muted)
    }

    fn apply(&mut self, event: &Event) {
        match *event {
            Event::ReadInbox { chat, unread, .. } => {
                if let Some(c) = self.0.get_mut(&chat) {
                    c.unread = unread.max(0) as u32;
                }
            }
            Event::ChatFlags { chat, muted, archived, .. } => {
                if let Some(c) = self.0.get_mut(&chat) {
                    c.muted = muted.unwrap_or(c.muted);
                    c.archived = archived.unwrap_or(c.archived);
                }
            }
            _ => {}
        }
    }

    fn total(&self) -> u32 {
        let now = crate::alerts::get();
        let one = |n: u32| if now.count_messages { n } else { n.min(1) };
        self.0.values().filter(|c| (now.count_muted || !c.muted) && !c.archived).map(|c| one(c.unread)).sum()
    }
}

/// Секретные чаты неоткрытого аккаунта.
#[derive(Default)]
struct Secret {
    rows: Option<HashMap<i64, crate::secret::Row>>,
    unread: u32,
}

impl Secret {
    /// Текст в уведомление не попадает: только то, что он есть.
    fn news(&mut self, event: Event, now: i64) -> Option<Watch> {
        let about = |row: &crate::secret::Row, text: &str, silent| Watch::Message { id: row.chat.id, chat: row.chat.name.clone(), text: text.to_string(), silent, tone: None, answer: None };
        match event {
            Event::New(m) if !m.outgoing && m.service.is_none() && now - m.date < FRESH => {
                let row = self.rows.as_ref()?.get(&m.chat_id).filter(|r| !r.chat.muted)?;
                Some(about(row, tr("Новое сообщение", "New message"), m.silent))
            }
            Event::Secret(rows) => {
                let alerts = crate::alerts::get();
                let one = |n: i32| if alerts.count_messages { n.max(0) as u32 } else { u32::from(n > 0) };
                self.unread = rows.iter().filter(|r| alerts.count_muted || !r.chat.muted).map(|r| one(r.chat.unread)).sum();
                let before = self.rows.replace(rows.iter().map(|r| (r.chat.id, r.clone())).collect())?;
                let offer = rows.iter().find(|r| r.stage == crate::secret::Stage::Asked && !before.contains_key(&r.chat.id))?;
                Some(about(offer, tr("Предлагает секретный чат", "Offers a secret chat"), false))
            }
            _ => None,
        }
    }
}

/// Слушает аккаунт из папки `dir`. Поток кончается по `Stopper` или если аккаунт не открыть.
pub fn watch(root: PathBuf, dir: PathBuf) -> (async_channel::Receiver<Watch>, Replies, Stopper) {
    let (say, said) = tokio::sync::mpsc::unbounded_channel();
    let (tx, rx) = async_channel::unbounded();
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("tg-watch".into())
        .spawn(move || {
            if let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() {
                // Ошибки не показываем: открытый аккаунт работает и без соседей.
                rt.block_on(listen(root, dir, tx, said, stop_rx));
                drop(rt);
            }
            let _ = done_tx.send(());
        })
        .ok();
    (rx, say, Stopper { stop: stop_tx, done: done_rx })
}

async fn listen(root: PathBuf, dir: PathBuf, tx: async_channel::Sender<Watch>, mut said: tokio::sync::mpsc::UnboundedReceiver<(i64, Answer, String)>, mut stop: tokio::sync::oneshot::Receiver<()>) {
    let session_file = dir.join(crate::accounts::SESSION);
    // Пустой файл сессии не создаём.
    if !session_file.is_file() {
        return;
    }
    let (Some(api_id), Some(_)) = (setting(&root, "TG_ID").and_then(|i| i.parse::<i32>().ok()), setting(&root, "TG_HASH")) else {
        return;
    };
    let mut counter = Counter::new(load_json(&dir.join("chats.json")).unwrap_or_default());
    let mut rules: Rules = load_json(&dir.join(super::live::NOTIFY_FILE)).unwrap_or_default();
    counter.mute(&rules.all(now_secs()));
    rules.changes(now_secs());
    let _ = tx.send(Watch::Unread(counter.total())).await;
    let Ok(session) = SqliteSession::open(&session_file).await else { return };
    let session = Arc::new(session);
    // Тот же прокси, что и у открытого аккаунта. Не вышло его поднять — не подключаемся вовсе.
    let Ok(params) = super::connection_params(&session).await else { return };
    let SenderPool { runner, updates, handle } = SenderPool::with_configuration(session, api_id, params);
    let client = Client::new(handle);
    tokio::spawn(runner.run());

    // Без связи ждём и пробуем снова; выход из аккаунта на сервере заканчивает поток.
    loop {
        let authorized = tokio::select! {
            _ = &mut stop => return,
            a = client.is_authorized() => a,
        };
        match authorized {
            Ok(true) => break,
            Ok(false) => return,
            Err(_) => tokio::select! {
                _ = &mut stop => return,
                _ = tokio::time::sleep(Duration::from_secs(30)) => {}
            },
        }
    }
    // Фото неоткрытого аккаунта, если его ещё не скачали: по нему он узнаётся в списке.
    {
        let (client, dir) = (client.clone(), dir.clone());
        tokio::spawn(async move {
            let _ = super::me::keep_photo(&client, &dir).await;
        });
    }
    let Ok(mut stream) = client.stream_updates(updates, UpdatesConfiguration { catch_up: true }).await else { return };
    // Сообщения секретных чатов сервер отдаёт один раз: их надо расшифровать и записать сразу.
    let (news_tx, news) = async_channel::unbounded();
    let (secrets, _work) = super::secret::Secrets::spawn(super::secret::Server::Telegram { client: client.clone(), refs: Default::default() }, news_tx, Some(&dir), true);
    let mut secret = Secret::default();
    let mut filters = Filters::load(Some(root.join("filters.json")));
    let mut save = tokio::time::interval(Duration::from_secs(3));
    save.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let avatars = dir.join("avatars");
    let _ = std::fs::create_dir_all(&avatars);
    // Чьи фото уже качаются для уведомлений.
    let mut asked = HashSet::new();
    // Звук тем форумов, о которых уже спросили.
    let mut topics: HashMap<(i64, i32), Option<i32>> = HashMap::new();
    let gate = Arc::new(tokio::sync::Semaphore::new(2));
    // Кому можно ответить из окошка: только тем, о ком уже сообщали.
    let mut peers = HashMap::new();
    loop {
        tokio::select! {
            biased;
            _ = &mut stop => break,
            Some((chat, answer, text)) = said.recv() => {
                let error = match peers.get(&chat) {
                    Some(peer) => {
                        let message = super::formatted(&text).link_preview(true).reply_to(answer.to);
                        match client.send_message(*peer, message).await {
                            Ok(_) => {
                                // Как в Telegram: ответил — значит прочитал.
                                if !crate::ghost::get().reads.on || crate::ghost::get().reads_after_action() {
                                    let _ = client.mark_as_read(*peer).await;
                                }
                                None
                            }
                            Err(e) => Some(e.to_string()),
                        }
                    }
                    None => Some(tr("чат не найден", "chat not found").to_string()),
                };
                if let Some(error) = error {
                    let name = counter.0.get(&chat).map(|c| c.name.clone()).unwrap_or_default();
                    let _ = tx.send(Watch::Unsent { id: chat, chat: name, error }).await;
                }
            }
            Ok(event) = news.recv() => {
                let before = secret.unread;
                if let Some(told) = secret.news(event, now_secs()) {
                    let _ = tx.send(told).await;
                }
                if secret.unread != before {
                    let _ = tx.send(Watch::Unread(counter.total() + secret.unread)).await;
                }
            }
            update = stream.next() => {
                let before = counter.total();
                counter.mute(&rules.changes(now_secs()));
                match update {
                    Ok(Update::NewMessage(m)) if !m.outgoing() && m.action().is_none() => {
                        let chat = m.peer_id().bot_api_dialog_id_unchecked();
                        let name = m.peer().map(name_of).unwrap_or_default();
                        let kind = match m.peer() {
                            Some(grammers_client::peer::Peer::Channel(_)) => ChatKind::Channel,
                            Some(grammers_client::peer::Peer::User(_)) => ChatKind::NonContact,
                            _ => ChatKind::Group,
                        };
                        if kind == ChatKind::Channel {
                            filters.add_channel(chat);
                        }
                        // Чата ещё нет в кэше списка: звук берём из настроек.
                        let quiet = rules.newcomer(chat, Scope::of(kind), now_secs());
                        if !filters.drops(&super::to_msg(&m)) {
                            let topic = match counter.forum_muted(chat) {
                                Some(muted) => {
                                    let message: &grammers_client::message::Message = &m;
                                    let topic = super::forum::place(&message.raw).0.max(1);
                                    if let (None, Ok(Some(peer))) = (topics.get(&(chat, topic)), m.peer_ref().await) {
                                        topics.insert((chat, topic), super::forum::sound(&client, peer, topic).await);
                                    }
                                    let own = topics.get(&(chat, topic)).copied().flatten();
                                    Some(crate::model::topic_muted(own, muted, now_secs()))
                                }
                                None => None,
                            };
                            if let Some(name) = counter.incoming(chat, m.id(), &name, m.mentioned(), quiet.unwrap_or(false), topic) {
                                if now_secs() - m.date().as_second() < FRESH {
                                    let manner = rules.manner(chat);
                                    let silent = manner.silent || super::is_silent(&m);
                                    let text = if manner.hidden { tr("Новое сообщение", "New message").to_string() } else if m.text().is_empty() { tr("Вложение", "Attachment").to_string() } else { m.text().chars().take(120).collect() };
                                    // В канале отвечать нечем; без текста в окошке не видно, на что.
                                    let mut answer = None;
                                    if kind != ChatKind::Channel && !manner.hidden {
                                        if let Ok(Some(peer)) = m.peer_ref().await {
                                            peers.insert(chat, peer);
                                            answer = Some(Answer { msg: m.id(), to: (kind == ChatKind::Group).then(|| m.id()) });
                                        }
                                    }
                                    let _ = tx.send(Watch::Message { id: chat, chat: name, text, silent, tone: manner.tone, answer }).await;
                                    let path = avatars.join(format!("{chat}.jpg"));
                                    if let Some(peer) = m.peer().filter(|_| !path.is_file() && asked.insert(chat)) {
                                        let (client, peer, gate) = (client.clone(), peer.clone(), gate.clone());
                                        tokio::spawn(async move {
                                            let _ = fetch_photo(&client, &peer, &path, &gate, Duration::ZERO).await;
                                        });
                                    }
                                }
                            }
                        }
                    }
                    Ok(Update::Raw(r)) => {
                        if let Some(u) = super::secret::update(&r.raw) {
                            secrets.arrive(u).await;
                        }
                        let caller = |user| counter.0.get(&user).map(|c| c.name.clone()).unwrap_or_default();
                        if let Some(news) = super::calls::update(&r.raw).and_then(|u| call_news(u, now_secs(), caller)) {
                            let _ = tx.send(news).await;
                        }
                        if let Some((chat, topic, quiet)) = super::forum::sound_update(&r.raw) {
                            topics.insert((chat, topic), quiet);
                        }
                        if let Some(changed) = rules.apply(&r.raw, now_secs()) {
                            counter.mute(&changed);
                        }
                        if let Some(event) = raw_event(&r.raw) {
                            counter.apply(&event);
                        }
                    }
                    Ok(_) => {}
                    Err(_) => tokio::time::sleep(Duration::from_secs(1)).await,
                }
                if counter.total() != before {
                    let _ = tx.send(Watch::Unread(counter.total() + secret.unread)).await;
                }
            }
            _ = save.tick() => {
                let before = counter.total();
                counter.mute(&rules.changes(now_secs()));
                if counter.total() != before {
                    let _ = tx.send(Watch::Unread(counter.total() + secret.unread)).await;
                }
                let _ = stream.sync_update_state().await;
            }
        }
    }
    let _ = stream.sync_update_state().await;
}

pub(super) fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_new_unmuted_messages() {
        let chat = |id, muted, unread, top| Chat { id, name: format!("чат {id}"), last_text: String::new(), last_date: 0, unread, kind: crate::model::ChatKind::Group, last_out: false, read_outbox: 0, username: String::new(), pinned: false, muted, archived: false, unread_mark: false, app: false, forum: false, top };
        let mut c = Counter::new(vec![chat(1, false, 2, 10), chat(2, true, 5, 10)]);
        assert_eq!(c.total(), 2);
        // Уже учтённое в списке не считается.
        assert_eq!(c.incoming(1, 10, "x", false, false, None), None);
        assert_eq!(c.incoming(1, 11, "x", false, false, None).as_deref(), Some("чат 1"));
        assert_eq!(c.incoming(2, 11, "x", false, false, None), None);
        assert_eq!(c.incoming(3, 1, "новый", false, false, None).as_deref(), Some("новый"));
        assert_eq!(c.total(), 4);
        c.apply(&Event::ReadInbox { chat: 1, unread: 0, max: 0 });
        c.apply(&Event::ChatFlags { chat: 3, muted: Some(true), archived: None, unread_mark: None });
        assert_eq!(c.total(), 0);
    }

    #[test]
    fn mentions_and_expired_mutes_are_heard() {
        let chat = |id, muted| Chat { id, name: format!("чат {id}"), last_text: String::new(), last_date: 0, unread: 1, kind: crate::model::ChatKind::Group, last_out: false, read_outbox: 0, username: String::new(), pinned: false, muted, archived: false, unread_mark: false, app: false, forum: false, top: 1 };
        let mut c = Counter::new(vec![chat(1, true), chat(2, true)]);
        assert_eq!(c.incoming(1, 2, "x", true, false, None).as_deref(), Some("чат 1"));
        assert_eq!(c.total(), 0);
        // В форуме решает звук темы, а не группы.
        assert_eq!(c.incoming(1, 3, "x", false, false, Some(false)).as_deref(), Some("чат 1"));
        assert_eq!(c.incoming(1, 4, "x", false, false, Some(true)), None);
        c.mute(&[(1, false)]);
        assert_eq!(c.total(), 4);
    }

    #[test]
    fn a_fresh_call_is_reported_and_an_old_one_is_not() {
        let call = |date| Call::Requested { peer: crate::calls::engine::Peer { id: 9, access_hash: 1 }, user: 5, g_a_hash: Vec::new(), video: false, date };
        let name = |user| format!("человек {user}");
        assert!(matches!(call_news(call(1000), 1010, name), Some(Watch::Ringing { user: 5, name, .. }) if name == "человек 5"));
        assert!(call_news(call(1000), 1000 + FRESH, name).is_none());
        let over = Call::Discarded { id: 9, why: crate::calls::engine::Why::Missed };
        assert!(matches!(call_news(over, 1010, name), Some(Watch::Missed { call: 9 })));
    }

    #[test]
    fn background_account_goes_through_the_proxy() {
        let root = std::env::temp_dir().join(format!("cielgram-proxy-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("config.txt"), "TG_ID=1\nTG_HASH=test\n").unwrap();
        std::fs::write(root.join(crate::accounts::SESSION), "").unwrap();
        // Вместо прокси — свой порт: фоновый поток должен прийти на него.
        let proxy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        proxy.set_nonblocking(true).unwrap();
        let port = proxy.local_addr().unwrap().port();
        let before = crate::settings::proxy();
        crate::settings::set_proxy(format!("tg://proxy?server=127.0.0.1&port={port}&secret=00112233445566778899aabbccddeeff"));
        let (_events, _say, stopper) = watch(root.clone(), root.clone());
        let started = std::time::Instant::now();
        let mut reached = false;
        while !reached && started.elapsed() < Duration::from_secs(20) {
            reached = proxy.accept().is_ok();
            std::thread::sleep(Duration::from_millis(50));
        }
        drop(stopper);
        crate::settings::set_proxy(before);
        let _ = std::fs::remove_dir_all(&root);
        assert!(reached, "the background account did not connect to the proxy");
    }
}
