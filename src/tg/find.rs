//! Поиск людей, групп и каналов по всему Telegram, переход по открытой ссылке и вступление.

use grammers_client::{Client, tl};
use grammers_session::types::{PeerAuth, PeerId, PeerRef};

use super::{Refs, Tx};
use crate::{
    find::{Found, Invite, Preview},
    lang::tr,
    model::{Chat, ChatKind, Cmd, Event},
};

fn peer_id(p: &tl::enums::Peer) -> PeerId {
    match p {
        tl::enums::Peer::User(x) => PeerId::user_unchecked(x.user_id),
        tl::enums::Peer::Chat(x) => PeerId::chat_unchecked(x.chat_id),
        tl::enums::Peer::Channel(x) => PeerId::channel_unchecked(x.channel_id),
    }
}

/// Имя для `@`: обычное, а у тех, у кого только коллекционные, — первое действующее из них.
pub(super) fn handle(plain: Option<&str>, list: Option<&[tl::enums::Username]>) -> String {
    let collectible = || list?.iter().find_map(|tl::enums::Username::Username(u)| u.active.then_some(u.username.as_str()));
    plain.filter(|n| !n.is_empty()).or_else(collectible).unwrap_or("").to_string()
}

/// Строка списка для найденного и ключ доступа к нему. `None` — в ответе нет самого участника.
fn describe(peer: &tl::enums::Peer, users: &[tl::enums::User], chats: &[tl::enums::Chat]) -> Option<(Found, PeerRef)> {
    let pid = peer_id(peer);
    let id = pid.bot_api_dialog_id_unchecked();
    let mut chat = super::live::saved_chat(id);
    let mut readonly = false;
    let (hash, outside) = match peer {
        tl::enums::Peer::User(x) => {
            let u = users.iter().find_map(|u| match u {
                tl::enums::User::User(u) if u.id == x.user_id => Some(u),
                _ => None,
            })?;
            if !u.is_self {
                chat.name = [u.first_name.as_deref(), u.last_name.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" ");
                chat.kind = if u.bot { ChatKind::Bot } else if u.contact { ChatKind::Contact } else { ChatKind::NonContact };
            }
            chat.app = u.bot_has_main_app;
            chat.username = handle(u.username.as_deref(), u.usernames.as_deref());
            (u.access_hash.unwrap_or(0), false)
        }
        _ => chats.iter().inspect(|c| {
            let same = match c {
                tl::enums::Chat::Channel(c) => pid == PeerId::channel_unchecked(c.id),
                tl::enums::Chat::Chat(c) => pid == PeerId::chat_unchecked(c.id),
                _ => false,
            };
            readonly |= same && !super::rights::can_write(c);
        }).find_map(|c| match c {
            tl::enums::Chat::Channel(c) if pid == PeerId::channel_unchecked(c.id) => {
                chat.name = c.title.clone();
                chat.kind = if c.broadcast { ChatKind::Channel } else { ChatKind::Group };
                chat.username = handle(c.username.as_deref(), c.usernames.as_deref());
                chat.forum = c.forum;
                Some((c.access_hash.unwrap_or(0), c.left))
            }
            tl::enums::Chat::Chat(c) if pid == PeerId::chat_unchecked(c.id) => {
                chat.name = c.title.clone();
                chat.kind = ChatKind::Group;
                Some((0, false))
            }
            _ => None,
        })?,
    };
    Some((Found { chat, outside, readonly }, PeerRef { id: pid, auth: PeerAuth::from_hash(hash) }))
}

fn remember(refs: &Refs, (found, peer): (Found, PeerRef)) -> Found {
    if let Ok(mut r) = refs.lock() {
        r.entry(found.chat.id).or_insert(peer);
    }
    found
}

/// Группа или канал из ответа Telegram: запись для окна и ключ доступа в общих адресах.
pub(super) fn room(refs: &Refs, peer: &tl::enums::Peer, chats: &[tl::enums::Chat]) -> Option<Found> {
    describe(peer, &[], chats).map(|f| remember(refs, f))
}

/// То же, но ничего не запоминает: чат уже известен.
pub(super) fn seen_room(id: PeerId, chats: &[tl::enums::Chat]) -> Option<Found> {
    let peer = match id.kind() {
        grammers_session::types::PeerKind::Channel => tl::types::PeerChannel { channel_id: id.bare_id()? }.into(),
        _ => tl::types::PeerChat { chat_id: id.bare_id()? }.into(),
    };
    describe(&peer, &[], chats).map(|(found, _)| found)
}

/// Группа обсуждения из ответа Telegram: запись для окна и ключ доступа в общих адресах.
pub(super) fn discussion(refs: &Refs, peer: &tl::enums::Peer, chats: &[tl::enums::Chat]) -> Option<Found> {
    matches!(peer, tl::enums::Peer::Channel(_)).then(|| describe(peer, &[], chats)).flatten().map(|f| remember(refs, f))
}

async fn search(client: &Client, refs: &Refs, query: &str) -> anyhow::Result<Vec<Found>> {
    let request = tl::functions::contacts::Search { broadcasts: false, bots: false, q: query.to_string(), limit: 20 };
    let tl::enums::contacts::Found::Found(all) = client.invoke(&request).await?;
    let mut out: Vec<Found> = Vec::new();
    for peer in all.my_results.iter().chain(&all.results) {
        if let Some(found) = describe(peer, &all.users, &all.chats) {
            if !out.iter().any(|f| f.chat.id == found.0.chat.id) {
                out.push(remember(refs, found));
            }
        }
    }
    Ok(out)
}

async fn run_one(client: &Client, tx: &Tx, refs: &Refs, cmd: Cmd) -> anyhow::Result<()> {
    match cmd {
        Cmd::Find { query } => {
            let list = search(client, refs, &query).await?;
            let _ = tx.send(Event::Found { query, list }).await;
        }
        Cmd::OpenLink { username, msg } => {
            // Вместо имени бывает номер телефона: `t.me/+381…`.
            let phone = username.strip_prefix('+');
            let missing = || match phone {
                Some(_) => anyhow::anyhow!(tr("По этому номеру никого не нашлось", "Nobody was found by this number")),
                None => anyhow::anyhow!(tf!("@{username} не найден", "@{username} not found")),
            };
            let answer = match phone {
                Some(phone) => client.invoke(&tl::functions::contacts::ResolvePhone { phone: phone.to_string() }).await,
                None => client.invoke(&tl::functions::contacts::ResolveUsername { username: username.clone(), referer: None }).await,
            };
            let tl::enums::contacts::ResolvedPeer::Peer(all) = answer.map_err(|e| {
                if ["USERNAME_", "PHONE_NOT_OCCUPIED"].iter().any(|k| e.to_string().contains(k)) { missing() } else { e.into() }
            })?;
            let found = remember(refs, describe(&all.peer, &all.users, &all.chats).ok_or_else(missing)?);
            let _ = tx.send(Event::Open { found: Box::new(found), msg }).await;
        }
        Cmd::Discuss { chat } => {
            let peer = refs.lock().ok().and_then(|r| r.get(&chat).copied()).ok_or_else(|| anyhow::anyhow!(tr("чат не найден", "chat not found")))?;
            let tl::enums::messages::ChatFull::Full(full) = client.invoke(&tl::functions::channels::GetFullChannel { channel: peer.into() }).await?;
            let linked = match &full.full_chat {
                tl::enums::ChatFull::ChannelFull(c) => c.linked_chat_id,
                _ => None,
            };
            let group = full.chats.into_iter().find(|c| matches!(c, tl::enums::Chat::Channel(c) if Some(c.id) == linked));
            open_room(tx, refs, group.ok_or_else(|| anyhow::anyhow!(tr("У канала больше нет обсуждения", "The channel has no discussion any more")))?).await?;
        }
        Cmd::Join { chat } => {
            let peer = refs.lock().ok().and_then(|r| r.get(&chat).copied()).ok_or_else(|| anyhow::anyhow!(tr("чат не найден", "chat not found")))?;
            client.invoke(&tl::functions::channels::JoinChannel { channel: peer.into() }).await.map_err(|e| {
                if e.to_string().contains("INVITE_REQUEST_SENT") {
                    anyhow::anyhow!(tr("Заявка на вступление отправлена", "The request to join was sent"))
                } else {
                    e.into()
                }
            })?;
            let _ = tx.send(Event::Joined { chat }).await;
        }
        Cmd::CheckInvite(Invite::Chat(hash)) => {
            use tl::enums::ChatInvite as I;
            match client.invoke(&tl::functions::messages::CheckChatInvite { hash: hash.clone() }).await.map_err(invite_error)? {
                I::Already(x) => open_room(tx, refs, x.chat).await?,
                I::Peek(x) => open_room(tx, refs, x.chat).await?,
                I::Invite(x) => {
                    let preview = Preview { link: Invite::Chat(hash), title: x.title, count: x.participants_count, channel: x.broadcast };
                    let _ = tx.send(Event::Invite(Box::new(preview))).await;
                }
            }
        }
        Cmd::AcceptInvite(Invite::Chat(hash)) => {
            use tl::enums::messages::ChatInviteJoinResult as J;
            let J::Ok(done) = client.invoke(&tl::functions::messages::ImportChatInvite { hash }).await.map_err(invite_error)? else {
                anyhow::bail!(tr("Чтобы вступить, нужен шаг, который есть только в официальном Telegram", "Joining needs a step only the official Telegram has"));
            };
            let chats = match done.updates {
                tl::enums::Updates::Updates(u) => u.chats,
                tl::enums::Updates::Combined(u) => u.chats,
                _ => Vec::new(),
            };
            if let Some(chat) = chats.into_iter().next() {
                open_room(tx, refs, chat).await?;
            }
        }
        Cmd::CheckInvite(Invite::Stickers(name)) => {
            let request = tl::functions::messages::GetStickerSet { stickerset: by_name(name.clone()), hash: 0 };
            if let tl::enums::messages::StickerSet::Set(s) = client.invoke(&request).await? {
                let tl::enums::StickerSet::Set(set) = s.set;
                let preview = Preview { link: Invite::Stickers(name), title: set.title, count: set.count, channel: false };
                let _ = tx.send(Event::Invite(Box::new(preview))).await;
            }
        }
        Cmd::AcceptInvite(Invite::Stickers(name)) => {
            client.invoke(&tl::functions::messages::InstallStickerSet { stickerset: by_name(name.clone()), archived: false }).await?;
            let _ = tx.send(Event::StickersChanged).await;
        }
        Cmd::CheckInvite(Invite::Theme(slug)) => {
            let tl::enums::Theme::Theme(theme) = client.invoke(&theme_by(slug.clone())).await?;
            let preview = Preview { link: Invite::Theme(slug), title: theme.title, count: 0, channel: false };
            let _ = tx.send(Event::Invite(Box::new(preview))).await;
        }
        Cmd::AcceptInvite(Invite::Theme(slug)) => {
            let tl::enums::Theme::Theme(theme) = client.invoke(&theme_by(slug)).await?;
            let Some(tl::enums::Document::Document(d)) = theme.document else {
                anyhow::bail!(tr("В этой теме нет файла для компьютера", "This theme has no desktop file"));
            };
            anyhow::ensure!(d.size >= 0 && d.size as u64 <= crate::themes::MAX_FILE, tr("Файл темы слишком большой", "The theme file is too large"));
            let mut parts = client.iter_download(&super::stickers::document(d));
            let mut bytes = Vec::new();
            while let Some(part) = parts.next().await? {
                bytes.extend_from_slice(&part);
                anyhow::ensure!(bytes.len() as u64 <= crate::themes::MAX_FILE, tr("Файл темы слишком большой", "The theme file is too large"));
            }
            let _ = tx.send(Event::ThemeFile { name: theme.title, bytes }).await;
        }
        _ => {}
    }
    Ok(())
}

fn theme_by(slug: String) -> tl::functions::account::GetTheme {
    tl::functions::account::GetTheme { format: "tdesktop".into(), theme: tl::types::InputThemeSlug { slug }.into() }
}

fn by_name(short_name: String) -> tl::enums::InputStickerSet {
    tl::enums::InputStickerSet::ShortName(tl::types::InputStickerSetShortName { short_name })
}

fn invite_error(e: grammers_client::InvocationError) -> anyhow::Error {
    let text = e.to_string();
    if text.contains("INVITE_REQUEST_SENT") {
        anyhow::anyhow!(tr("Заявка на вступление отправлена", "The request to join was sent"))
    } else if text.contains("INVITE_HASH") {
        anyhow::anyhow!(tr("Приглашение больше не действует", "This invitation no longer works"))
    } else {
        e.into()
    }
}

/// Открывает группу или канал, пришедший вместе с ответом на приглашение.
async fn open_room(tx: &Tx, refs: &Refs, chat: tl::enums::Chat) -> anyhow::Result<()> {
    let peer = match &chat {
        tl::enums::Chat::Chat(c) => tl::enums::Peer::Chat(tl::types::PeerChat { chat_id: c.id }),
        tl::enums::Chat::Channel(c) => tl::enums::Peer::Channel(tl::types::PeerChannel { channel_id: c.id }),
        _ => anyhow::bail!(tr("Этот чат недоступен", "This chat is not available")),
    };
    if let Some(found) = describe(&peer, &[], std::slice::from_ref(&chat)) {
        let found = Box::new(remember(refs, found));
        let _ = tx.send(Event::Open { found, msg: None }).await;
    }
    Ok(())
}

/// Выполняет команду поиска; `true` — список чатов изменился.
pub(super) async fn run(client: Client, tx: Tx, refs: Refs, cmd: Cmd) -> bool {
    let joining = matches!(cmd, Cmd::Join { .. } | Cmd::AcceptInvite(Invite::Chat(_)));
    // Поиск идёт по мере набора: его отказ (например, «слишком часто») строкой ошибки не мешает.
    let quiet = matches!(cmd, Cmd::Find { .. });
    match run_one(&client, &tx, &refs, cmd).await {
        Ok(()) => joining,
        Err(e) => {
            if !quiet {
                let _ = tx.send(Event::Error(format!("{e}"))).await;
            }
            false
        }
    }
}

/// Придуманные ответы для демо: канал, где меня нет, и человек не из списка.
pub(super) fn demo(query: &str) -> Vec<Found> {
    let chat = |id, name: &str, kind, username: &str| Chat { id, name: name.into(), username: username.into(), kind, ..super::live::saved_chat(id) };
    let all = [
        Found { chat: chat(-1_000_000_000_200, "Канал о ciel", ChatKind::Channel, "ciel_news"), outside: true, readonly: true },
        Found { chat: chat(201, "Ciel Иванов", ChatKind::NonContact, "ciel_ivanov"), outside: false, readonly: false },
    ];
    all.into_iter().filter(|f| f.chat.username.contains(query) || f.chat.name.to_lowercase().contains(query)).collect()
}

#[cfg(test)]
mod tests {
    use super::{handle, tl};

    #[test]
    fn collectible_names_count() {
        let name = |username: &str, active| tl::enums::Username::Username(tl::types::Username { editable: false, active, deletable: false, expired: false, username: username.into() });
        let list = [name("old", false), name("shown", true)];
        assert_eq!(handle(Some("plain"), Some(&list)), "plain");
        assert_eq!(handle(None, Some(&list)), "shown");
        assert_eq!(handle(None, None), "");
    }
}
