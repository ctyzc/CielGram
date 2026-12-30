//! Фото авторов в группах и то, что есть только у постов канала: просмотры и подпись.

use std::{collections::HashSet, sync::Arc};

use grammers_client::{Client, message::Message, peer::Peer, tl};
use grammers_session::{Session as _, storages::SqliteSession, types::{PeerId, PeerRef}};

use super::{Tx, data, fetch_photo};
use crate::model::Event;

/// Сессия открытого аккаунта.
static SESSION: std::sync::Mutex<Option<Arc<SqliteSession>>> = std::sync::Mutex::new(None);
/// Комментаторы, чьи имена уже спрошены.
static NAMED: std::sync::LazyLock<std::sync::Mutex<HashSet<i64>>> = std::sync::LazyLock::new(Default::default);

/// Сессия хранит ключи доступа встреченных людей: по ним берутся фото комментаторов.
pub(super) fn remember_session(session: Arc<SqliteSession>) {
    if let Ok(mut s) = SESSION.lock() {
        *s = Some(session);
    }
}

pub(super) fn peer_id(peer: &tl::enums::Peer) -> PeerId {
    match peer {
        tl::enums::Peer::User(x) => PeerId::user_unchecked(x.user_id),
        tl::enums::Peer::Chat(x) => PeerId::chat_unchecked(x.chat_id),
        tl::enums::Peer::Channel(x) => PeerId::channel_unchecked(x.channel_id),
    }
}

/// Кружки у комментариев: имя и фото последних комментаторов поста.
pub(super) fn want_repliers(client: &Client, tx: &Tx, m: &Message) {
    let tl::enums::Message::Message(raw) = &m.raw else { return };
    let Some(tl::enums::MessageReplies::Replies(r)) = &raw.replies else { return };
    let Some(dir) = data().map(|d| d.join("avatars")) else { return };
    for peer in r.recent_repliers.iter().flatten().take(3) {
        let id = peer_id(peer).bot_api_dialog_id_unchecked();
        if !NAMED.lock().is_ok_and(|mut a| a.insert(id)) {
            continue;
        }
        let (client, tx, path, here) = (client.clone(), tx.clone(), dir.join(format!("{id}.jpg")), beside(m, peer));
        let peer = peer_id(peer);
        tokio::spawn(async move {
            let again = || {
                if let Ok(mut n) = NAMED.lock() {
                    n.remove(&id);
                }
            };
            let found = match here {
                Some(found) => found,
                // В самом ответе человека не оказалось: вдруг он встречался раньше.
                None => match met(&client, peer).await {
                    Some(found) => found,
                    None => return again(),
                },
            };
            let _ = tx.send(Event::Face { id, name: found.name().unwrap_or_default().to_string() }).await;
            if std::fs::metadata(&path).is_ok_and(|f| f.len() > 0) {
                let _ = tx.send(Event::Avatar { chat: id, path }).await;
                return;
            }
            match fetch_photo(&client, &found, &path, &GATE, Default::default()).await {
                Ok(true) => {
                    let _ = tx.send(Event::Avatar { chat: id, path }).await;
                }
                Ok(false) => {}
                Err(()) => again(),
            }
        });
    }
}

/// Участник, присланный вместе с сообщением. Библиотека отдаёт оттуда только отправителя,
/// поэтому спрашиваем её о копии, где отправитель — он.
fn beside(m: &Message, peer: &tl::enums::Peer) -> Option<Peer> {
    let mut probe = m.clone();
    let tl::enums::Message::Message(raw) = &mut probe.raw else { return None };
    raw.from_id = Some(peer.clone());
    probe.sender().cloned()
}

/// Человек, о котором библиотека уже знает из полученных сообщений.
pub(super) async fn known(user: i64) -> Option<PeerRef> {
    let session = SESSION.lock().ok()?.clone()?;
    session.peer_ref(PeerId::user(user)?).await.ok()?
}

async fn met(client: &Client, peer: PeerId) -> Option<Peer> {
    let session = SESSION.lock().ok()?.clone()?;
    let _permit = GATE.acquire().await.ok()?;
    let known = session.peer_ref(peer).await.ok()??;
    client.resolve_peer(known).await.ok()
}

/// Маленькое фото профиля. О незнакомых Telegram присылает неполную запись: её ключ доступа
/// годится только для фото, и библиотека таких людей считает неизвестными.
pub(super) struct Face {
    peer: tl::enums::InputPeer,
    photo_id: i64,
    dc_id: i32,
}

impl grammers_client::media::Downloadable for Face {
    fn to_raw_input_location(&self) -> Option<tl::enums::InputFileLocation> {
        Some(tl::types::InputPeerPhotoFileLocation { big: false, peer: self.peer.clone(), photo_id: self.photo_id }.into())
    }

    fn dc_id(&self) -> Option<i32> {
        Some(self.dc_id)
    }
}

/// `None` — фото нет или в записи не хватает ключа доступа.
pub(super) fn face(peer: &Peer) -> Option<Face> {
    match peer {
        Peer::User(user) => {
            let tl::enums::User::User(u) = &user.raw else { return None };
            let (photo, access_hash) = (user.photo()?, u.access_hash?);
            let peer = tl::types::InputPeerUser { user_id: u.id, access_hash }.into();
            Some(Face { peer, photo_id: photo.photo_id, dc_id: photo.dc_id })
        }
        Peer::Channel(channel) => room(&channel.raw, channel.photo()?),
        Peer::Group(group) => match &group.raw {
            tl::enums::Chat::Channel(raw) => room(raw, group.photo()?),
            _ => None,
        },
        _ => None,
    }
}

fn room(raw: &tl::types::Channel, photo: &tl::types::ChatPhoto) -> Option<Face> {
    let peer = tl::types::InputPeerChannel { channel_id: raw.id, access_hash: raw.access_hash? }.into();
    Some(Face { peer, photo_id: photo.photo_id, dc_id: photo.dc_id })
}

pub(super) fn views(m: &Message) -> i32 {
    match &m.raw {
        tl::enums::Message::Message(x) => x.views.unwrap_or(0),
        _ => 0,
    }
}

pub(super) fn signature(m: &Message) -> String {
    match &m.raw {
        tl::enums::Message::Message(x) => x.post_author.clone().unwrap_or_default(),
        _ => String::new(),
    }
}

/// Уже спрошенные в этом запуске.
static ASKED: std::sync::LazyLock<std::sync::Mutex<HashSet<i64>>> = std::sync::LazyLock::new(Default::default);
pub(super) fn reset() {
    // Сессию прежнего аккаунта не держим: иначе её файл останется открытым.
    if let Ok(mut s) = SESSION.lock() {
        *s = None;
    }
    if let Ok(mut n) = NAMED.lock() {
        n.clear();
    }
    if let Ok(mut a) = ASKED.lock() {
        a.clear();
    }
}

/// Не больше четырёх загрузок разом: фото авторов не должны задерживать остальное.
static GATE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

/// Просит фото автора в группе: человека или канала, от имени которого пишут.
pub(super) fn want(client: &Client, tx: &Tx, m: &Message) {
    let Some(sender) = m.sender() else { return };
    let id = sender.id().bot_api_dialog_id_unchecked();
    if m.outgoing() || id == m.peer_id().bot_api_dialog_id_unchecked() || !ASKED.lock().is_ok_and(|mut a| a.insert(id)) {
        return;
    }
    let Some(dir) = data().map(|d| d.join("avatars")) else { return };
    let path = dir.join(format!("{id}.jpg"));
    if std::fs::metadata(&path).is_ok_and(|f| f.len() > 0) {
        let _ = tx.try_send(Event::Avatar { chat: id, path });
        return;
    }
    let (client, tx, sender) = (client.clone(), tx.clone(), sender.clone());
    tokio::spawn(async move {
        match fetch_photo(&client, &sender, &path, &GATE, Default::default()).await {
            Ok(true) => {
                let _ = tx.send(Event::Avatar { chat: id, path }).await;
            }
            Ok(false) => {}
            // Следующее его сообщение спросит фото ещё раз.
            Err(()) => {
                if let Ok(mut a) = ASKED.lock() {
                    a.remove(&id);
                }
            }
        }
    });
}
