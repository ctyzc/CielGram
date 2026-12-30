//! Секретные чаты: запросы к Telegram, хранение на диске и очередь отправки.
//!
//! Каждый чат лежит в своём файле `secret/<номер>.bin`, зашифрованном ключом программы. Пришедшее
//! сначала записывается на диск и только потом считается полученным: сервер второй раз его не отдаст.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use grammers_client::{InvocationError, tl};

use super::{Refs, Tx, background::now_secs, download, secret_demo::Demo, uploading};
use crate::{
    lang::tr,
    model::{Chat, ChatKind, Event, MediaInfo, MediaKind, Msg, Voice},
    secret::{
        Ask, Row, Stage, chat_id,
        crypt::{FileKey, Group},
        talk::{News, Note, Packet, Place, Say, Sent, Service, Talk, Upload},
        wire::{File, Media, Sort},
    },
    shared::{self, Tab},
};

/// Файл шифруется в памяти целиком.
const LIMIT: u64 = 200 << 20;
/// До такого размера фото, голосовые и кружки скачиваются сами.
const BY_ITSELF: i64 = 10 << 20;
const PAGE: usize = 60;

/// Что пришло от Telegram про секретные чаты.
#[derive(Clone, Debug, PartialEq)]
pub enum Arrived {
    Asked { id: i32, hash: i64, user: i64, half: Vec<u8>, date: i64 },
    Agreed { id: i32, hash: i64, half: Vec<u8>, print: i64 },
    Gone { id: i32, erase: bool },
    Packet { id: i32, packet: Packet },
    Read { id: i32, max: i64, at: i64 },
    Typing { id: i32 },
}

pub(super) fn update(u: &tl::enums::Update) -> Option<Arrived> {
    use tl::enums::{EncryptedChat as C, EncryptedMessage as M, Update as U};
    Some(match u {
        U::Encryption(x) => match &x.chat {
            C::Requested(c) => Arrived::Asked { id: c.id, hash: c.access_hash, user: c.admin_id, half: c.g_a.clone(), date: i64::from(c.date) },
            C::Chat(c) => Arrived::Agreed { id: c.id, hash: c.access_hash, half: c.g_a_or_b.clone(), print: c.key_fingerprint },
            C::Discarded(c) => Arrived::Gone { id: c.id, erase: c.history_deleted },
            _ => return None,
        },
        U::NewEncryptedMessage(x) => match &x.message {
            M::Message(m) => Arrived::Packet { id: m.chat_id, packet: Packet { data: m.bytes.clone(), date: i64::from(m.date), file: place(&m.file) } },
            M::Service(m) => Arrived::Packet { id: m.chat_id, packet: Packet { data: m.bytes.clone(), date: i64::from(m.date), file: None } },
        },
        U::EncryptedMessagesRead(x) => Arrived::Read { id: x.chat_id, max: i64::from(x.max_date), at: i64::from(x.date) },
        U::EncryptedChatTyping(x) => Arrived::Typing { id: x.chat_id },
        _ => return None,
    })
}

fn place(file: &tl::enums::EncryptedFile) -> Option<Place> {
    match file {
        tl::enums::EncryptedFile::File(f) => Some(Place { id: f.id, hash: f.access_hash, dc: f.dc_id, size: f.size, print: f.key_fingerprint }),
        tl::enums::EncryptedFile::Empty => None,
    }
}

/// Кто выполняет запросы.
pub(super) enum Server {
    Telegram { client: grammers_client::Client, refs: Refs },
    Demo(Demo),
}

/// Чем кончилась отправка.
pub(super) enum Refusal {
    /// Нет связи или сервер занят: повторить.
    Later,
    /// Чата больше нет.
    Closed,
    /// Именно это сообщение не взяли.
    No(String),
}

impl From<InvocationError> for Refusal {
    fn from(e: InvocationError) -> Self {
        match &e {
            InvocationError::Rpc(r) if matches!(r.name.as_str(), "ENCRYPTION_DECLINED" | "ENCRYPTION_ID_INVALID" | "CHAT_ID_INVALID" | "USER_DELETED") => Self::Closed,
            InvocationError::Rpc(r) if r.code == 400 || r.code == 403 => Self::No(e.to_string()),
            _ => Self::Later,
        }
    }
}

fn peer(id: i32, hash: i64) -> tl::enums::InputEncryptedChat {
    tl::types::InputEncryptedChat { chat_id: id, access_hash: hash }.into()
}

struct Remote(Place);

impl grammers_client::media::Downloadable for Remote {
    fn to_raw_input_location(&self) -> Option<tl::enums::InputFileLocation> {
        Some(tl::types::InputEncryptedFileLocation { id: self.0.id, access_hash: self.0.hash }.into())
    }

    fn size(&self) -> Option<usize> {
        usize::try_from(self.0.size).ok()
    }

    fn dc_id(&self) -> Option<i32> {
        Some(self.0.dc)
    }
}

impl Server {
    async fn group(&self) -> anyhow::Result<(Group, Vec<u8>)> {
        let Self::Telegram { client, .. } = self else { return Ok((Demo::group(), Vec::new())) };
        match client.invoke(&tl::functions::messages::GetDhConfig { version: 0, random_length: 256 }).await? {
            tl::enums::messages::DhConfig::Config(c) => {
                let group = Group { g: c.g, p: c.p, version: c.version };
                let checked = group.clone();
                tokio::task::spawn_blocking(move || checked.check()).await??;
                Ok((group, c.random))
            }
            tl::enums::messages::DhConfig::NotModified(_) => anyhow::bail!("messages.getDhConfig: not modified"),
        }
    }

    /// Номер чата, ключ доступа и время.
    async fn request(&self, user: i64, half: Vec<u8>) -> anyhow::Result<(i32, i64, i64)> {
        let (client, refs) = match self {
            Self::Demo(demo) => return Ok(demo.request(user, half)),
            Self::Telegram { client, refs } => (client, refs),
        };
        let to = refs.lock().ok().and_then(|r| r.get(&user).copied()).ok_or_else(|| anyhow::anyhow!(tr("чат не найден", "chat not found")))?;
        let random_id = i32::from_le_bytes(crate::secret::crypt::random());
        match client.invoke(&tl::functions::messages::RequestEncryption { user_id: to.into(), random_id, g_a: half }).await? {
            tl::enums::EncryptedChat::Waiting(c) => Ok((c.id, c.access_hash, i64::from(c.date))),
            _ => anyhow::bail!("messages.requestEncryption: unexpected answer"),
        }
    }

    async fn accept(&self, (id, hash): (i32, i64), half: Vec<u8>, print: i64) -> anyhow::Result<()> {
        match self {
            Self::Demo(demo) => demo.accept(id, &half, print),
            Self::Telegram { client, .. } => {
                let answer = client.invoke(&tl::functions::messages::AcceptEncryption { peer: peer(id, hash), g_b: half, key_fingerprint: print }).await?;
                anyhow::ensure!(matches!(answer, tl::enums::EncryptedChat::Chat(_)), tr("чат уже закрыт", "the chat is already closed"));
            }
        }
        Ok(())
    }

    async fn discard(&self, id: i32, erase: bool) -> anyhow::Result<()> {
        if let Self::Telegram { client, .. } = self {
            match client.invoke(&tl::functions::messages::DiscardEncryption { delete_history: erase, chat_id: id }).await {
                Err(e) if !["ENCRYPTION_ALREADY_DECLINED", "ENCRYPTION_ID_INVALID", "CHAT_ID_INVALID"].iter().any(|n| e.is(n)) => return Err(e.into()),
                _ => {}
            }
        }
        Ok(())
    }

    async fn send(&self, (id, hash): (i32, i64), s: &Sent) -> Result<(i64, Option<Place>), Refusal> {
        use tl::{enums::InputEncryptedFile as F, functions::messages as f, types as t};
        let client = match self {
            Self::Demo(demo) => return Ok(demo.send(id, s)),
            Self::Telegram { client, .. } => client,
        };
        let (peer, random_id, data) = (peer(id, hash), s.random, s.data.clone());
        let answer = if s.service {
            client.invoke(&f::SendEncryptedService { peer, random_id, data }).await?
        } else if let Some(file) = &s.file {
            let file: F = match file.clone() {
                Upload::Fresh { id, parts, md5: Some(md5_checksum), print } => t::InputEncryptedFileUploaded { id, parts, md5_checksum, key_fingerprint: print }.into(),
                Upload::Fresh { id, parts, md5: None, print } => t::InputEncryptedFileBigUploaded { id, parts, key_fingerprint: print }.into(),
                Upload::There { id, hash } => t::InputEncryptedFile { id, access_hash: hash }.into(),
            };
            client.invoke(&f::SendEncryptedFile { silent: s.silent, peer, random_id, data, file }).await?
        } else {
            client.invoke(&f::SendEncrypted { silent: s.silent, peer, random_id, data }).await?
        };
        Ok(match answer {
            tl::enums::messages::SentEncryptedMessage::Message(m) => (i64::from(m.date), None),
            tl::enums::messages::SentEncryptedMessage::SentEncryptedFile(m) => (i64::from(m.date), place(&m.file)),
        })
    }

    async fn upload(&self, data: Vec<u8>, print: i32, meter: &mut uploading::Meter) -> anyhow::Result<Upload> {
        let client = match self {
            Self::Demo(demo) => return Ok(demo.keep(data, print)),
            Self::Telegram { client, .. } => client,
        };
        Ok(match uploading::bytes(client, data, meter).await?.raw {
            tl::enums::InputFile::File(f) => Upload::Fresh { id: f.id, parts: f.parts, md5: Some(f.md5_checksum), print },
            tl::enums::InputFile::Big(f) => Upload::Fresh { id: f.id, parts: f.parts, md5: None, print },
            _ => anyhow::bail!("unexpected upload"),
        })
    }

    async fn read(&self, (id, hash): (i32, i64), max: i64) {
        if let Self::Telegram { client, .. } = self {
            let _ = client.invoke(&tl::functions::messages::ReadEncryptedHistory { peer: peer(id, hash), max_date: max as i32 }).await;
        }
    }

    async fn typing(&self, (id, hash): (i32, i64)) {
        if let Self::Telegram { client, .. } = self {
            let _ = client.invoke(&tl::functions::messages::SetEncryptedTyping { peer: peer(id, hash), typing: true }).await;
        }
    }
}

struct Inner {
    server: Server,
    tx: Tx,
    /// `None` — демо и проверки: на диск ничего не пишется.
    dir: Option<PathBuf>,
    /// Неоткрытый аккаунт: вложения сами не качаются.
    light: bool,
    talks: Mutex<BTreeMap<i32, Talk>>,
    wake: tokio::sync::Notify,
}

#[derive(Clone)]
pub(super) struct Secrets(Arc<Inner>);

impl Secrets {
    /// `dir` — папка аккаунта.
    pub(super) fn new(server: Server, tx: Tx, dir: Option<&Path>, light: bool) -> Self {
        let dir = dir.map(|d| d.join("secret"));
        let talks = dir.as_deref().map(load).unwrap_or_default();
        Self(Arc::new(Inner { server, tx, dir, light, talks: Mutex::new(talks), wake: tokio::sync::Notify::new() }))
    }

    pub(super) fn spawn(server: Server, tx: Tx, dir: Option<&Path>, light: bool) -> (Self, tokio::task::JoinHandle<()>) {
        let secrets = Self::new(server, tx, dir, light);
        let worker = secrets.clone();
        let task = tokio::spawn(async move {
            worker.rows().await;
            worker.work().await;
        });
        (secrets, task)
    }

    fn talks(&self) -> MutexGuard<'_, BTreeMap<i32, Talk>> {
        self.0.talks.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Меняет чат и сразу записывает его на диск.
    fn with<T>(&self, id: i32, edit: impl FnOnce(&mut Talk) -> T) -> Option<T> {
        let mut talks = self.talks();
        let talk = talks.get_mut(&id)?;
        let out = edit(talk);
        self.save(talk);
        self.0.wake.notify_one();
        Some(out)
    }

    /// Готовый чат: для демо и проверок.
    pub(super) fn insert(&self, talk: Talk) {
        self.talks().insert(talk.id, talk);
        self.0.wake.notify_one();
    }

    /// Папка для файлов; в демо — временная.
    fn folder(&self) -> PathBuf {
        self.0.dir.clone().unwrap_or_else(|| std::env::temp_dir().join(format!("ciel-secret-{}", std::process::id())))
    }

    fn save(&self, talk: &mut Talk) {
        let dir = &self.folder();
        for note in talk.notes.iter_mut().filter(|n| !n.thumb.is_empty()) {
            let thumb = std::mem::take(&mut note.thumb);
            let _ = std::fs::create_dir_all(dir).and_then(|()| crate::vault::write(&thumb_path(dir, talk.id, note.id), &thumb));
        }
        if self.0.dir.is_none() {
            return;
        }
        let saved = serde_json::to_vec(talk).map_err(std::io::Error::other).and_then(|bytes| {
            std::fs::create_dir_all(dir)?;
            crate::vault::replace(&dir.join(format!("{}.bin", talk.id)), &bytes)
        });
        if let Err(e) = saved {
            let _ = self.0.tx.try_send(Event::Error(tf!("Секретный чат не записан на диск: {e}", "The secret chat was not saved to disk: {e}")));
        }
    }

    async fn tell(&self, event: Event) {
        let _ = self.0.tx.send(event).await;
    }

    async fn fail(&self, e: impl std::fmt::Display) {
        self.tell(Event::Error(e.to_string())).await;
    }

    /// Весь список чатов для окна.
    async fn rows(&self) {
        // Черта «Непрочитанные» встаёт перед первым из них: служебные строки в счёт не идут.
        let marks = |t: &Talk| Some((chat_id(t.id), t.notes.iter().find(|n| !n.out && !n.read && n.service.is_none())?.id - 1));
        let (rows, marks) = {
            let talks = self.talks();
            (talks.values().map(row).collect(), talks.values().filter_map(marks).collect())
        };
        self.tell(Event::ReadMarks(marks)).await;
        self.tell(Event::Secret(rows)).await;
    }

    pub(super) async fn arrive(&self, arrived: Arrived) {
        let now = now_secs();
        match arrived {
            Arrived::Asked { id, hash, user, half, date } => {
                let name = super::name_known(user);
                {
                    let mut talks = self.talks();
                    if talks.contains_key(&id) || !crate::vault::lasting() && self.0.dir.is_some() {
                        return;
                    }
                    let mut talk = Talk::asked(id, hash, user, name, half, date);
                    self.save(&mut talk);
                    talks.insert(id, talk);
                }
                self.rows().await;
            }
            Arrived::Agreed { id, hash, half, print } => {
                let Some(result) = self.with(id, |t| {
                    if t.stage != Stage::Waiting {
                        return Ok(Vec::new());
                    }
                    t.hash = hash;
                    t.agreed(&half, print, now)
                }) else { return };
                match result {
                    Ok(news) => self.report(id, news).await,
                    Err(_) => self.broken(id).await,
                }
            }
            Arrived::Gone { id, erase } => {
                // Предложение отозвали или приняли на другом устройстве: показывать нечего.
                let asked = self.talks().get(&id).is_some_and(|t| t.stage == Stage::Asked);
                if asked {
                    self.forget(id).await;
                    return;
                }
                let known = self.with(id, |t| {
                    t.close();
                    if erase {
                        t.notes.clear();
                    }
                });
                if known.is_some() {
                    if erase {
                        self.wipe(id, None);
                        self.tell(Event::Cleared { chat: chat_id(id) }).await;
                    }
                    self.rows().await;
                }
            }
            Arrived::Packet { id, packet } => match self.with(id, |t| t.receive(packet, now)) {
                Some(Ok(news)) => self.report(id, news).await,
                Some(Err(_)) => self.broken(id).await,
                None => {}
            },
            Arrived::Read { id, max, at } => {
                if let Some(news) = self.with(id, |t| t.read_by_peer(max, at)).flatten() {
                    self.report(id, vec![news]).await;
                }
            }
            Arrived::Typing { id } => {
                if self.talks().contains_key(&id) {
                    self.tell(Event::Typing { chat: chat_id(id), on: true }).await;
                }
            }
        }
    }

    /// Счётчики или ключи не сходятся: продолжать такой чат небезопасно.
    async fn broken(&self, id: i32) {
        let name = self.with(id, |t| {
            t.close();
            t.name.clone()
        });
        let _ = self.0.server.discard(id, false).await;
        self.rows().await;
        self.fail(tf!("Секретный чат с {} закрыт: сообщения не прошли проверку", "The secret chat with {} was closed: its messages failed the check", name.unwrap_or_default())).await;
    }

    async fn report(&self, id: i32, news: Vec<News>) {
        let chat = chat_id(id);
        let mut quiet = true;
        for one in news {
            quiet &= matches!(one, News::Typing(_));
            match one {
                News::Added(n) => {
                    let msg = self.talks().get(&id).and_then(|t| t.find(n).map(|n| self.show(t, n)));
                    if let Some((msg, media)) = msg {
                        if !msg.outgoing {
                            self.tell(Event::Typing { chat, on: false }).await;
                        }
                        self.tell(Event::New(msg)).await;
                        self.picture(chat, n, media).await;
                        self.fetch_itself(id, &[n]);
                    }
                }
                News::Changed(n) => {
                    let opened = self.talks().get(&id).and_then(|t| t.find(n)).is_some_and(|n| n.opened);
                    if opened {
                        self.tell(Event::ContentsRead { chat: Some(chat), ids: vec![n] }).await;
                    }
                }
                News::Gone(ids) => {
                    self.wipe(id, Some(&ids));
                    self.tell(Event::Deleted { chat: Some(chat), ids }).await;
                }
                News::Emptied => {
                    self.wipe(id, None);
                    self.tell(Event::Cleared { chat }).await;
                }
                News::Read(max_id) => self.tell(Event::ReadOutbox { chat, max_id }).await,
                News::Typing(on) => self.tell(Event::Typing { chat, on }).await,
                News::Stage => {}
            }
        }
        if !quiet {
            self.rows().await;
        }
    }

    async fn picture(&self, chat: i64, id: i32, path: Option<PathBuf>) {
        if let Some(path) = path {
            self.tell(Event::MediaReady { chat, id, path }).await;
        }
    }

    /// Стирает файлы сообщений; `None` — всего чата.
    fn wipe(&self, id: i32, notes: Option<&[i32]>) {
        let Ok(files) = std::fs::read_dir(self.folder()) else { return };
        for file in files.flatten() {
            let name = file.file_name();
            let Some((chat, note)) = name.to_str().and_then(owner) else { continue };
            if chat == id && notes.is_none_or(|n| n.contains(&note)) {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }

    /// Убирает чат совсем.
    async fn forget(&self, id: i32) {
        if self.talks().remove(&id).is_none() {
            return;
        }
        self.wipe(id, None);
        if let Some(dir) = &self.0.dir {
            let _ = std::fs::remove_file(dir.join(format!("{id}.bin")));
        }
        self.tell(Event::ChatGone { chat: chat_id(id) }).await;
        self.rows().await;
    }

    /// Отправляет очередь, стирает истёкшее. Живёт, пока открыт аккаунт.
    async fn work(&self) {
        loop {
            let now = now_secs();
            let ids: Vec<i32> = self.talks().keys().copied().collect();
            let mut wait = Duration::from_secs(60);
            for id in ids {
                let burning = self.talks().get(&id).is_some_and(|t| t.next_burn().is_some_and(|at| at <= now) || t.wants_key(now));
                if burning && let Some(news) = self.with(id, |t| t.tick(now)) {
                    self.report(id, news).await;
                }
                if !self.push(id).await {
                    wait = wait.min(Duration::from_secs(3));
                }
                if let Some(at) = self.talks().get(&id).and_then(Talk::next_burn) {
                    wait = wait.min(Duration::from_secs((at - now_secs()).max(0) as u64) + Duration::from_millis(200));
                }
            }
            tokio::select! {
                () = self.0.wake.notified() => {}
                () = tokio::time::sleep(wait) => {}
            }
        }
    }

    /// Отправляет всё, что ждёт. `false` — связи нет, попробуем позже.
    async fn push(&self, id: i32) -> bool {
        let mut waiting = false;
        loop {
            let next = self.talks().get(&id).filter(|t| t.stage == Stage::Ready).and_then(|t| Some(((t.id, t.hash), t.next()?.clone())));
            let Some((to, sent)) = next else { break };
            match self.0.server.send(to, &sent).await {
                Ok((date, place)) => {
                    if waiting {
                        self.tell(Event::Waiting { chat: chat_id(id), on: false }).await;
                        waiting = false;
                    }
                    let file = place.map(|p| Upload::There { id: p.id, hash: p.hash });
                    let news = self.with(id, |t| t.sent(sent.seq, date, file)).flatten();
                    self.report(id, news.into_iter().collect()).await;
                }
                Err(Refusal::Later) => {
                    self.tell(Event::Waiting { chat: chat_id(id), on: true }).await;
                    return false;
                }
                Err(Refusal::Closed) => {
                    self.with(id, Talk::close);
                    self.rows().await;
                    return true;
                }
                Err(Refusal::No(error)) => {
                    let failed = self.with(id, |t| t.refused(sent.seq)).flatten();
                    if let Some(News::Changed(n)) = failed {
                        let note = self.with(id, |t| t.notes.iter().position(|x| x.id == n).map(|at| t.notes.remove(at))).flatten();
                        self.report(id, vec![News::Gone(vec![n])]).await;
                        if let Some(note) = note {
                            self.tell(Event::SendFailed { chat: chat_id(id), text: note.text, reply_to: note.reply, edit: None, error }).await;
                        }
                    }
                }
            }
        }
        self.tell(Event::Waiting { chat: chat_id(id), on: false }).await;
        true
    }

    /// Тексты ставятся в очередь по порядку, остальное может ждать сети и других не держит.
    pub(super) async fn take(&self, ask: Ask) {
        if matches!(ask, Ask::Text { .. } | Ask::Timer { .. } | Ask::Delete { .. }) {
            self.ask(ask).await;
        } else {
            let me = self.clone();
            tokio::spawn(async move { me.ask(ask).await });
        }
    }

    async fn ask(&self, ask: Ask) {
        let now = now_secs();
        match ask {
            Ask::Start { user } => {
                if let Err(e) = self.start(user).await {
                    self.fail(e).await;
                }
            }
            Ask::Agree { chat } => {
                if let Err(e) = self.agree(number(chat)).await {
                    self.fail(e).await;
                }
            }
            Ask::Close { chat, delete } => {
                let id = number(chat);
                let Some(stage) = self.talks().get(&id).map(|t| t.stage) else { return };
                if stage != Stage::Closed && let Err(e) = self.0.server.discard(id, delete).await {
                    self.fail(e).await;
                    return;
                }
                if delete || stage == Stage::Asked {
                    self.forget(id).await;
                } else {
                    self.with(id, Talk::close);
                    self.rows().await;
                }
            }
            Ask::Timer { chat, seconds } => {
                if let Some(n) = self.with(number(chat), |t| t.set_timer(seconds, now)).flatten() {
                    self.report(number(chat), vec![News::Added(n)]).await;
                }
            }
            Ask::Load { chat } => self.page(chat, None, |msgs| Event::History { chat, msgs, older: false }).await,
            Ask::Older { chat, before } => self.page(chat, Some(before), |msgs| Event::History { chat, msgs, older: true }).await,
            Ask::Around { chat, id } => self.around(chat, id).await,
            Ask::Find { chat, query } => {
                let low = query.to_lowercase();
                let msgs = self.pick(number(chat), |n| n.text.to_lowercase().contains(&low)).into_iter().rev().take(100).map(|(m, _)| m).collect();
                self.tell(Event::SearchResults { chat, query, msgs }).await;
            }
            Ask::Text { chat, text, reply, plain } => {
                let (words, spans) = if plain { (text.clone(), Vec::new()) } else { crate::markup::parse(&text) };
                if !self.say(number(chat), Say { text: words, spans, reply, silent: silent(), ..Say::default() }, None).await {
                    self.tell(Event::SendFailed { chat, text, reply_to: reply, edit: None, error: over().into() }).await;
                }
            }
            Ask::Files { chat, paths, caption, reply } => self.files(chat, paths, caption, reply).await,
            Ask::Voice { chat, voice, reply } => {
                if let Err(e) = self.voice(chat, &voice, reply).await {
                    self.tell(Event::VoiceFailed { chat, voice, reply_to: reply, error: e.to_string() }).await;
                }
            }
            Ask::Delete { chat, ids } => {
                if let Some(gone) = self.with(number(chat), |t| t.delete(&ids)) {
                    self.report(number(chat), vec![News::Gone(gone)]).await;
                }
            }
            Ask::Empty { chat } => {
                if self.with(number(chat), Talk::empty).is_some() {
                    self.report(number(chat), vec![News::Emptied]).await;
                }
            }
            Ask::Seen { chat, up_to } => {
                let id = number(chat);
                let to = self.talks().get(&id).map(|t| (t.id, t.hash));
                if let (Some(to), Some(max)) = (to, self.with(id, |t| t.seen(up_to.unwrap_or(i32::MAX), now)).flatten()) {
                    self.rows().await;
                    self.0.server.read(to, max).await;
                }
            }
            Ask::Opened { chat, id } => {
                if self.with(number(chat), |t| t.open(id, true, now)) == Some(true) {
                    self.tell(Event::ContentsRead { chat: Some(chat), ids: vec![id] }).await;
                }
            }
            Ask::Fetch { chat, id, to } => match self.fetch(chat, id, to).await {
                Ok(()) => {}
                Err(e) => self.tell(Event::DownloadFailed { chat, id, error: e.to_string() }).await,
            },
            Ask::Typing { chat } => {
                let to = self.talks().get(&number(chat)).filter(|t| t.stage == Stage::Ready).map(|t| (t.id, t.hash));
                if let Some(to) = to.filter(|_| !crate::ghost::get().typing.on) {
                    self.0.server.typing(to).await;
                }
            }
            Ask::Mute { chat, on } => {
                self.with(number(chat), |t| t.muted = on);
                self.rows().await;
            }
            Ask::Pin { chat, on } => {
                self.with(number(chat), |t| t.pinned = on);
                self.rows().await;
            }
            Ask::Counts { chat } => {
                let counts = Tab::ALL.map(|tab| self.pick(number(chat), |n| in_tab(n, tab)).len() as i32);
                self.tell(Event::Shared(shared::Reply::Counts { chat, counts: Ok(counts) })).await;
            }
            Ask::Shared { chat, tab, before } => {
                let mut found = self.pick(number(chat), |n| in_tab(n, tab) && (before == 0 || n.id < before));
                found.reverse();
                let end = found.len() <= shared::PAGE;
                found.truncate(shared::PAGE);
                let (msgs, media): (Vec<Msg>, Vec<_>) = found.into_iter().unzip();
                let ids: Vec<i32> = msgs.iter().map(|m| m.id).collect();
                self.tell(Event::Shared(shared::Reply::Page { chat, tab, before, result: Ok((msgs, end)) })).await;
                for (id, path) in ids.into_iter().zip(media) {
                    self.picture(chat, id, path).await;
                }
            }
        }
    }

    async fn start(&self, user: i64) -> anyhow::Result<()> {
        anyhow::ensure!(crate::vault::lasting() || self.0.dir.is_none(), tr("ключ хранилища недоступен, секретный чат не пережил бы перезапуск", "the storage key is not available, a secret chat would not survive a restart"));
        let (group, salt) = self.0.server.group().await?;
        let (mut talk, half) = Talk::start(user, super::name_known(user), group, &salt)?;
        (talk.id, talk.hash, talk.date) = self.0.server.request(user, half).await?;
        let id = talk.id;
        self.save(&mut talk);
        self.talks().insert(id, talk);
        self.rows().await;
        self.tell(Event::SecretOpen(chat_id(id))).await;
        if let Server::Demo(demo) = &self.0.server {
            demo.answer(id);
        }
        Ok(())
    }

    async fn agree(&self, id: i32) -> anyhow::Result<()> {
        let (group, salt) = self.0.server.group().await?;
        // Половину отправляем раньше, чем меняем чат: если сервер откажет, предложение останется.
        let Some(mut talk) = self.talks().get(&id).filter(|t| t.stage == Stage::Asked).cloned() else { return Ok(()) };
        let (half, print) = talk.agree(group, &salt, now_secs())?;
        self.0.server.accept((id, talk.hash), half, print).await?;
        self.save(&mut talk);
        let early = self.talks().insert(id, talk).map(|t| t.early).unwrap_or_default();
        self.0.wake.notify_one();
        self.rows().await;
        // Собеседник мог успеть написать, пока сервер нам отвечал.
        for packet in early {
            Box::pin(self.arrive(Arrived::Packet { id, packet })).await;
        }
        Ok(())
    }

    /// `body` — содержимое файла: свою отправку тоже можно открыть.
    async fn say(&self, id: i32, say: Say, body: Option<Vec<u8>>) -> bool {
        let Some(n) = self.with(id, |t| t.say(say, now_secs())).flatten() else { return false };
        if let Some(body) = body {
            let path = self.talks().get(&id).and_then(|t| self.path(t.id, t.find(n)?));
            if let Some(path) = path {
                let _ = crate::vault::write(&path, &body);
            }
        }
        self.report(id, vec![News::Added(n)]).await;
        true
    }

    async fn files(&self, chat: i64, paths: Vec<PathBuf>, caption: String, reply: Option<i32>) {
        let size = |p: &PathBuf| std::fs::metadata(p).map_or(0, |m| m.len());
        let mut meter = uploading::Meter::new(&self.0.tx, chat, paths.iter().map(size).sum());
        let (text, spans) = crate::markup::parse(&caption);
        let pictures = paths.len() > 1 && paths.iter().all(|p| super::outgoing::kind_of(p, size(p)) != super::outgoing::Kind::File);
        let album = pictures.then(|| i64::from_le_bytes(crate::secret::crypt::random()));
        for (n, path) in paths.iter().enumerate() {
            let sent = async {
                anyhow::ensure!(size(path) <= LIMIT, tr("в секретный чат можно отправить файл до 200 МБ", "a secret chat takes files up to 200 MB"));
                let from = path.clone();
                let (mut file, body) = tokio::task::spawn_blocking(move || prepare(&from)).await??;
                file.size = body.len() as i64;
                let mut data = body.clone();
                file.key.seal(&mut data);
                let upload = tokio::select! {
                    up = self.0.server.upload(data, file.key.print(), &mut meter) => up?,
                    () = uploading::CANCEL.notified() => anyhow::bail!(tr("отправка отменена", "the upload was cancelled")),
                };
                let first = n == 0;
                let say = Say { text: if first { text.clone() } else { String::new() }, spans: if first { spans.clone() } else { Vec::new() }, media: Some(Media::File(Box::new(file))), file: Some(upload), reply: reply.filter(|_| first), album, silent: silent() };
                anyhow::ensure!(self.say(number(chat), say, Some(body)).await, over());
                Ok(())
            };
            if let Err(e) = sent.await {
                let text = if n == 0 { caption.clone() } else { String::new() };
                self.tell(Event::SendFailed { chat, text, reply_to: reply, edit: None, error: e.to_string() }).await;
                break;
            }
        }
        super::outgoing::forget_pasted(paths);
    }

    async fn voice(&self, chat: i64, voice: &Voice, reply: Option<i32>) -> anyhow::Result<()> {
        let body = crate::vault::read(&voice.path)?;
        let key = FileKey::fresh();
        let side = if voice.round.is_some() { crate::camera::SIDE as i32 } else { 0 };
        let file = File {
            sort: if voice.round.is_some() { Sort::Round } else { Sort::Voice },
            thumb: voice.round.clone().unwrap_or_default(),
            thumb_w: side,
            thumb_h: side,
            w: side,
            h: side,
            duration: voice.seconds as i32,
            size: body.len() as i64,
            mime: if voice.round.is_some() { "video/mp4" } else { "audio/ogg" }.into(),
            name: String::new(),
            wave: voice.waveform.clone(),
            key,
        };
        let mut data = body.clone();
        file.key.seal(&mut data);
        let mut meter = uploading::Meter::new(&self.0.tx, chat, data.len() as u64);
        let upload = self.0.server.upload(data, file.key.print(), &mut meter).await?;
        let say = Say { media: Some(Media::File(Box::new(file))), file: Some(upload), reply, silent: silent(), ..Say::default() };
        anyhow::ensure!(self.say(number(chat), say, Some(body)).await, over());
        let _ = std::fs::remove_file(&voice.path);
        Ok(())
    }

    /// Сообщения чата, для которых `keep`, со своими картинками.
    fn pick(&self, id: i32, keep: impl Fn(&Note) -> bool) -> Vec<(Msg, Option<PathBuf>)> {
        let talks = self.talks();
        let Some(talk) = talks.get(&id) else { return Vec::new() };
        talk.notes.iter().filter(|n| keep(n)).map(|n| self.show(talk, n)).collect()
    }

    async fn page(&self, chat: i64, before: Option<i32>, event: impl FnOnce(Vec<Msg>) -> Event) {
        let mut found = self.pick(number(chat), |n| before.is_none_or(|b| n.id < b));
        found.drain(..found.len().saturating_sub(PAGE));
        self.deliver(chat, found, event).await;
    }

    async fn around(&self, chat: i64, id: i32) {
        let mut found = self.pick(number(chat), |_| true);
        let at = found.iter().position(|(m, _)| m.id >= id).unwrap_or(found.len());
        found.truncate(at + PAGE);
        found.drain(..at.saturating_sub(PAGE));
        self.deliver(chat, found, |msgs| Event::Around { chat, msgs, target: id }).await;
    }

    async fn deliver(&self, chat: i64, found: Vec<(Msg, Option<PathBuf>)>, event: impl FnOnce(Vec<Msg>) -> Event) {
        let (msgs, media): (Vec<Msg>, Vec<_>) = found.into_iter().unzip();
        let ids: Vec<i32> = msgs.iter().map(|m| m.id).collect();
        self.tell(event(msgs)).await;
        for (id, path) in ids.iter().zip(media) {
            self.picture(chat, *id, path).await;
        }
        self.fetch_itself(number(chat), &ids);
    }

    /// Где лежит файл сообщения, когда он есть.
    fn path(&self, id: i32, note: &Note) -> Option<PathBuf> {
        let file = note.file()?;
        let dir = self.folder();
        let _ = std::fs::create_dir_all(&dir);
        let ext = match file.sort {
            Sort::Photo => "jpg",
            Sort::Voice => "ogg",
            Sort::Video | Sort::Round | Sort::Gif => crate::video::cache_ext(&file.name, &file.mime),
            _ => "file",
        };
        Some(dir.join(format!("{id}_{}.{ext}", note.id)))
    }

    /// Сообщение для ленты и картинка к нему, если она уже на диске.
    fn show(&self, talk: &Talk, note: &Note) -> (Msg, Option<PathBuf>) {
        let ready = self.path(talk.id, note).filter(|_| note.file().is_some_and(|f| f.sort == Sort::Photo) && !note.closed()).filter(|p| p.is_file());
        let thumb = || Some(thumb_path(&self.folder(), talk.id, note.id)).filter(|p| p.is_file());
        (message(talk, note), ready.or_else(thumb))
    }

    /// Небольшое показываем сразу, не дожидаясь щелчка.
    fn fetch_itself(&self, id: i32, notes: &[i32]) {
        if self.0.light {
            return;
        }
        let wanted: Vec<i32> = {
            let talks = self.talks();
            let Some(talk) = talks.get(&id) else { return };
            let small = |n: &&Note| n.place.is_some() && !n.closed() && n.file().is_some_and(|f| f.size <= BY_ITSELF && matches!(f.sort, Sort::Photo | Sort::Voice | Sort::Round));
            talk.notes.iter().filter(|n| notes.contains(&n.id)).filter(small).filter(|n| self.path(id, n).is_some_and(|p| !p.exists())).map(|n| n.id).collect()
        };
        if wanted.is_empty() {
            return;
        }
        let me = self.clone();
        tokio::spawn(async move {
            for n in wanted {
                if let Ok(Some(path)) = me.bring(chat_id(id), n, false).await
                    && me.talks().get(&id).and_then(|t| t.find(n)?.file().map(|f| f.sort == Sort::Photo)) == Some(true)
                {
                    me.tell(Event::MediaReady { chat: chat_id(id), id: n, path }).await;
                }
            }
        });
    }

    /// Скачивает и расшифровывает файл. `None` — отменили.
    async fn bring(&self, chat: i64, id: i32, loud: bool) -> anyhow::Result<Option<PathBuf>> {
        let known = self.talks().get(&number(chat)).and_then(|t| {
            let note = t.find(id)?;
            Some((self.path(t.id, note)?, note.file()?.clone(), note.place))
        });
        let (path, file, place) = known.ok_or_else(|| anyhow::anyhow!(tr("сообщение не найдено", "message not found")))?;
        if path.is_file() {
            return Ok(Some(path));
        }
        let place = place.ok_or_else(|| anyhow::anyhow!(tr("файл не сохранился", "the file was not kept")))?;
        anyhow::ensure!(place.print == file.key.print(), tr("файл не подходит к своему ключу", "the file does not match its key"));
        anyhow::ensure!(place.size as u64 <= LIMIT + 16, tr("файл слишком большой", "the file is too large"));
        let mut data = Vec::new();
        match &self.0.server {
            Server::Demo(demo) => data = demo.bytes(place.id),
            Server::Telegram { client, .. } => {
                let _moving = super::net::Transfer::new();
                let ticket = download::Ticket::new((chat, id));
                let mut parts = client.iter_download(&Remote(place));
                while let Some(part) = parts.next().await? {
                    if ticket.cancelled() {
                        return Ok(None);
                    }
                    data.extend(part);
                    anyhow::ensure!(data.len() as u64 <= LIMIT + 16, "too large");
                    super::net::moved();
                    if loud {
                        let percent = (data.len() as i64 * 100 / place.size.max(1)).min(99) as u8;
                        self.tell(Event::Progress { chat, id, percent }).await;
                    }
                }
            }
        }
        let size = usize::try_from(file.size)?;
        let to = path.clone();
        tokio::task::spawn_blocking(move || {
            file.key.open(&mut data, size)?;
            crate::vault::replace(&to, &data)?;
            anyhow::Ok(())
        })
        .await??;
        // Пока качали, сообщение могло исчезнуть: его файл не нужен.
        if self.talks().get(&number(chat)).is_none_or(|t| t.find(id).is_none()) {
            let _ = std::fs::remove_file(&path);
            return Ok(None);
        }
        Ok(Some(path))
    }

    async fn fetch(&self, chat: i64, id: i32, to: Option<PathBuf>) -> anyhow::Result<()> {
        let Some(mut path) = self.bring(chat, id, true).await? else { return Ok(()) };
        let file = self.talks().get(&number(chat)).and_then(|t| t.find(id)?.file().map(|f| (f.sort, f.name.clone())));
        // Фото, видео и голосовые открываются в окне, остальное ложится в «Загрузки» обычным файлом.
        if let Some((Sort::File | Sort::Audio, name)) = file {
            let name = if name.is_empty() { format!("file_{id}.bin") } else { crate::files::safe_name(&name) };
            let dir = crate::options::downloads();
            std::fs::create_dir_all(&dir)?;
            let open = to.unwrap_or_else(|| crate::options::free_path(&dir, &name));
            std::fs::write(&open, crate::vault::read(&path)?)?;
            path = open;
        } else if file.is_some_and(|(sort, _)| sort == Sort::Photo) {
            self.tell(Event::MediaReady { chat, id, path: path.clone() }).await;
        }
        self.tell(Event::Downloaded { chat, id, path }).await;
        Ok(())
    }
}

fn number(chat: i64) -> i32 {
    (chat - chat_id(0)) as i32
}

fn silent() -> bool {
    crate::ghost::get().manner().silent
}

fn over() -> &'static str {
    tr("секретный чат закрыт или ещё не принят", "the secret chat is closed or not accepted yet")
}

fn thumb_path(dir: &Path, chat: i32, note: i32) -> PathBuf {
    dir.join(format!("{chat}_{note}.thumb.jpg"))
}

/// Чей это файл: `<чат>_<сообщение>.…`.
fn owner(name: &str) -> Option<(i32, i32)> {
    let (chat, rest) = name.split_once('_')?;
    Some((chat.parse().ok()?, rest.split('.').next()?.parse().ok()?))
}

fn load(dir: &Path) -> BTreeMap<i32, Talk> {
    let Ok(files) = std::fs::read_dir(dir) else { return BTreeMap::new() };
    let read = |path: &Path| serde_json::from_slice::<Talk>(&crate::vault::read(path).ok()?).ok();
    files.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "bin")).filter_map(|p| read(&p)).map(|t| (t.id, t)).collect()
}

fn in_tab(note: &Note, tab: Tab) -> bool {
    let sort = note.file().filter(|_| !note.closed()).map(|f| f.sort);
    match tab {
        Tab::Media => matches!(sort, Some(Sort::Photo | Sort::Video)),
        Tab::Files => sort == Some(Sort::File),
        Tab::Links => note.spans.iter().any(|s| matches!(s.kind, crate::model::SpanKind::Link(_))),
        Tab::Music => sort == Some(Sort::Audio),
        Tab::Voice => matches!(sort, Some(Sort::Voice | Sort::Round)),
    }
}

/// Готовит файл к отправке: фото ужимается, как в Telegram, у видео узнаём размеры и обложку.
fn prepare(path: &Path) -> anyhow::Result<(File, Vec<u8>)> {
    use super::outgoing::{Kind, fitting, kind_of};
    let size = std::fs::metadata(path)?.len();
    let kind = fitting(path, kind_of(path, size));
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mime = mime_guess::from_path(path).first_raw().unwrap_or("application/octet-stream").to_string();
    let mut file = File { sort: Sort::File, thumb: Vec::new(), thumb_w: 0, thumb_h: 0, w: 0, h: 0, duration: 0, size: 0, mime, name, wave: Vec::new(), key: FileKey::fresh() };
    if kind == Kind::Photo && let Some(pic) = crate::photo::decode(path) {
        let pic = if pic.width().max(pic.height()) > 1280 { pic.resize(1280, 1280, image::imageops::FilterType::Triangle) } else { pic };
        (file.sort, file.w, file.h, file.mime, file.name) = (Sort::Photo, pic.width() as i32, pic.height() as i32, "image/jpeg".into(), String::new());
        small(&pic, &mut file)?;
        let body = jpeg(&pic, 87)?;
        return Ok((file, body));
    }
    if kind == Kind::Video {
        let cover = super::outgoing::temp_media().join(format!("cover-{}.jpg", i64::from_le_bytes(crate::secret::crypt::random())));
        if let Ok((w, h, duration)) = crate::video::probe(path, &cover) {
            (file.sort, file.w, file.h, file.duration) = (Sort::Video, w, h, duration.as_secs() as i32);
            if let Some(pic) = crate::photo::decode(&cover) {
                small(&pic, &mut file)?;
            }
        }
        let _ = std::fs::remove_file(cover);
    }
    Ok((file, crate::vault::read(path)?))
}

fn small(pic: &image::DynamicImage, file: &mut File) -> anyhow::Result<()> {
    let thumb = pic.thumbnail(160, 160);
    (file.thumb_w, file.thumb_h, file.thumb) = (thumb.width() as i32, thumb.height() as i32, jpeg(&thumb, 60)?);
    Ok(())
}

fn jpeg(pic: &image::DynamicImage, quality: u8) -> image::ImageResult<Vec<u8>> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality).encode_image(&image::DynamicImage::ImageRgb8(pic.to_rgb8()))?;
    Ok(out)
}

fn row(talk: &Talk) -> Row {
    let last = talk.notes.last();
    let text = match (last, talk.stage) {
        (_, Stage::Waiting) => tr("Ждём, пока собеседник примет чат", "Waiting for the other side to accept").to_string(),
        (_, Stage::Asked) => tr("Предлагает секретный чат", "Offers a secret chat").to_string(),
        (Some(note), _) => message(talk, note).quote_line(),
        (None, Stage::Closed) => tr("Секретный чат завершён", "The secret chat has ended").to_string(),
        (None, Stage::Ready) => tr("Секретный чат создан", "The secret chat is ready").to_string(),
    };
    Row {
        chat: Chat {
            id: chat_id(talk.id),
            name: talk.name.clone(),
            last_text: text,
            last_date: last.map_or(talk.date, |n| n.date),
            unread: talk.notes.iter().filter(|n| !n.out && !n.read && n.service.is_none()).count() as i32,
            kind: ChatKind::NonContact,
            read_outbox: talk.notes.iter().filter(|n| n.out && n.read).map(|n| n.id).max().unwrap_or(0),
            last_out: last.is_some_and(|n| n.out && n.service.is_none()),
            username: String::new(),
            pinned: talk.pinned,
            muted: talk.muted,
            archived: false,
            unread_mark: talk.stage == Stage::Asked,
            forum: false,
            app: false,
            top: last.map_or(0, |n| n.id),
        },
        user: talk.user,
        stage: talk.stage,
        mine: talk.creator,
        picture: talk.picture.clone(),
        ttl: talk.ttl,
    }
}

fn message(talk: &Talk, note: &Note) -> Msg {
    let service = note.service.as_ref().map(|s| match (s, note.out) {
        (Service::Timer(0), true) => tr("Вы выключили исчезновение сообщений", "You turned off the self-destruct timer").to_string(),
        (Service::Timer(0), false) => tf!("{}: исчезновение сообщений выключено", "{} turned off the self-destruct timer", talk.name),
        (Service::Timer(s), true) => tf!("Сообщения будут исчезать после прочтения: {}", "You set the self-destruct timer to {}", crate::secret::timer_name(*s).to_lowercase()),
        (Service::Timer(s), false) => tf!("{}: сообщения будут исчезать после прочтения, {}", "{} set the self-destruct timer to {}", talk.name, crate::secret::timer_name(*s).to_lowercase()),
        (Service::Screenshot, true) => tr("Вы сделали снимок экрана", "You took a screenshot").to_string(),
        (Service::Screenshot, false) => tf!("{}: сделан снимок экрана", "{} took a screenshot", talk.name),
    });
    let mut text = note.text.clone();
    let mut spans = note.spans.clone();
    let mut media = note.media.as_ref().and_then(|m| media(m, note));
    // Ссылка без текста и место: пузырь не должен быть пустым.
    if let Some(Media::Link(url)) = &note.media && text.is_empty() {
        text = url.clone();
        spans = vec![crate::model::Span { range: 0..url.len(), kind: crate::model::SpanKind::Link(url.clone()) }];
        media = None;
    }
    Msg {
        chat_id: chat_id(talk.id),
        outgoing: note.out,
        sender: if note.out { String::new() } else { talk.name.clone() },
        sender_id: if note.out { 0 } else { talk.user },
        text,
        spans,
        date: note.date,
        reply_to: note.reply,
        service,
        read: note.read,
        media,
        group: note.album,
        ..Msg::blank(note.id)
    }
}

fn media(media: &Media, note: &Note) -> Option<MediaInfo> {
    let mk = |kind, label: String| MediaInfo { kind, label, size: 0, w: 0, h: 0, duration: 0, animated: false, round: false, poll: None, waveform: Vec::new(), unplayed: false, card: None, spoiler: false, once: 0 };
    Some(match media {
        Media::File(f) => {
            let kind = match f.sort {
                Sort::Photo => MediaKind::Photo,
                Sort::Video | Sort::Round | Sort::Gif => MediaKind::Video,
                Sort::Voice => MediaKind::Voice,
                Sort::Audio => MediaKind::Audio,
                Sort::File => MediaKind::File,
            };
            let round = f.sort == Sort::Round;
            // Свои исчезающие видны как есть: закрыты они только у собеседника.
            let once = if note.closed() && !note.out { note.ttl } else { 0 };
            MediaInfo { size: f.size.max(0) as u64, w: f.w, h: f.h, duration: f.duration, animated: f.sort == Sort::Gif, round, waveform: f.wave.clone(), unplayed: !note.opened && (round || kind == MediaKind::Voice), once, ..mk(kind, f.name.clone()) }
        }
        Media::Geo { lat, long } => mk(MediaKind::Other, tf!("Место: {lat:.5}, {long:.5}", "Location: {lat:.5}, {long:.5}")),
        Media::Venue { title, address, .. } => mk(MediaKind::Other, tf!("Место: {title}, {address}", "Location: {title}, {address}")),
        Media::Contact { phone, first, last } => mk(MediaKind::Other, tf!("Контакт: {}, {phone}", "Contact: {}, {phone}", format!("{first} {last}").trim())),
        Media::Sticker { emoji, .. } => mk(MediaKind::Other, tf!("Стикер {emoji}", "Sticker {emoji}")),
        Media::Link(_) => return None,
    })
}
