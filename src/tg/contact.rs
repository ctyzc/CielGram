//! Контакты на стороне Telegram: добавить, переименовать, удалить, жалоба и общие группы.

use anyhow::Context as _;
use grammers_client::{Client, tl};
use grammers_session::types::{PeerKind, PeerRef};

use super::{Refs, Tx, find, groups};
use crate::{
    contact::{Bar, Card, Reply, Request},
    lang::tr,
    model::Event,
};

pub(super) fn bar(settings: &tl::enums::PeerSettings) -> Bar {
    let tl::enums::PeerSettings::Settings(s) = settings;
    Bar { add: s.add_contact, block: s.block_contact, spam: s.report_spam }
}

/// То, что предлагают над перепиской, поменялось: например, на телефоне уже ответили.
pub(super) fn event(u: &tl::enums::Update) -> Option<Event> {
    let tl::enums::Update::PeerSettings(x) = u else { return None };
    Some(Event::Contact(Reply::Bar { chat: super::live::peer_id(&x.peer), bar: bar(&x.settings) }))
}

/// Человек по его номеру: встречался в чатах, в списке контактов или среди участников.
async fn person(refs: &Refs, user: i64) -> anyhow::Result<PeerRef> {
    let met = refs.lock().ok().and_then(|r| r.get(&user).copied());
    match met {
        Some(peer) => Ok(peer),
        None => groups::met(user).await,
    }
}

async fn load(client: &Client, peer: PeerRef) -> anyhow::Result<tl::types::User> {
    let found = client.invoke(&tl::functions::users::GetUsers { id: vec![peer.into()] }).await?;
    found
        .into_iter()
        .find_map(|u| if let tl::enums::User::User(u) = u { Some(u) } else { None })
        .context(tr("человек не найден", "person not found"))
}

/// Имя, фамилия и телефон, чтобы переслать контакт.
pub(super) async fn details(client: &Client, user: i64) -> anyhow::Result<(String, String, String)> {
    let u = load(client, groups::met(user).await?).await?;
    let phone = u.phone.filter(|p| !p.is_empty()).context(tr("номер этого человека скрыт: контакт не отправить", "this person's number is hidden: the contact cannot be sent"))?;
    Ok((u.first_name.unwrap_or_default(), u.last_name.unwrap_or_default(), phone))
}

pub(super) async fn run(client: Client, tx: Tx, refs: Refs, request: Request) -> bool {
    // Имя в списке чатов приходит вместе с ним: после правки список перечитываем.
    let changes = matches!(request, Request::Save(_) | Request::Delete { .. });
    let quiet = matches!(request, Request::Bar { .. } | Request::Hide { .. } | Request::Common { .. } | Request::Look { .. });
    match handle(&client, &refs, request).await {
        Ok(Some(reply)) => {
            let _ = tx.send(Event::Contact(reply)).await;
            changes
        }
        Ok(None) => false,
        Err(_) if quiet => false,
        Err(e) => {
            let _ = tx.send(Event::Contact(Reply::Refused(explain(&e.to_string())))).await;
            false
        }
    }
}

fn explain(error: &str) -> String {
    if error.contains("CONTACT_NAME_EMPTY") {
        tr("Напишите имя", "Enter a name").into()
    } else if error.contains("PHONE") && error.contains("INVALID") {
        tr("Такого номера не бывает", "This phone number is not valid").into()
    } else {
        groups::explain(error)
    }
}

async fn handle(client: &Client, refs: &Refs, request: Request) -> anyhow::Result<Option<Reply>> {
    Ok(Some(match request {
        Request::Bar { chat } => {
            let peer = person(refs, chat).await?;
            let tl::enums::messages::PeerSettings::Settings(s) = client.invoke(&tl::functions::messages::GetPeerSettings { peer: peer.into() }).await?;
            Reply::Bar { chat, bar: bar(&s.settings) }
        }
        Request::Look { user } => {
            let u = load(client, person(refs, user).await?).await?;
            Reply::Look(Card { user, first: u.first_name.unwrap_or_default(), last: u.last_name.unwrap_or_default(), phone: u.phone.unwrap_or_default(), share: false })
        }
        Request::Save(card) => save(client, refs, card).await?,
        Request::Delete { user } => {
            client.invoke(&tl::functions::contacts::DeleteContacts { id: vec![person(refs, user).await?.into()] }).await?;
            Reply::Deleted { user }
        }
        Request::Spam { chat, block } => {
            let peer = person(refs, chat).await?;
            client.invoke(&tl::functions::messages::ReportSpam { peer: peer.into() }).await?;
            let blocked = block && peer.id.kind() == PeerKind::User;
            if blocked {
                client.invoke(&tl::functions::contacts::Block { my_stories_from: false, id: peer.into() }).await?;
            }
            Reply::Reported { chat, blocked }
        }
        Request::Hide { chat } => {
            client.invoke(&tl::functions::messages::HidePeerSettingsBar { peer: person(refs, chat).await?.into() }).await?;
            return Ok(None);
        }
        Request::Common { user } => {
            let request = tl::functions::messages::GetCommonChats { user_id: person(refs, user).await?.into(), max_id: 0, limit: 100 };
            let chats = match client.invoke(&request).await? {
                tl::enums::messages::Chats::Chats(c) => c.chats,
                tl::enums::messages::Chats::Slice(c) => c.chats,
            };
            let list = chats.iter().filter_map(|c| find::room(refs, &peer_of(c)?, &chats)).collect();
            Reply::Common { user, list }
        }
    }))
}

fn peer_of(chat: &tl::enums::Chat) -> Option<tl::enums::Peer> {
    Some(match chat {
        tl::enums::Chat::Chat(c) => tl::types::PeerChat { chat_id: c.id }.into(),
        tl::enums::Chat::Channel(c) => tl::types::PeerChannel { channel_id: c.id }.into(),
        _ => return None,
    })
}

async fn save(client: &Client, refs: &Refs, card: Card) -> anyhow::Result<Reply> {
    let (first, last) = (card.first.trim().to_string(), card.last.trim().to_string());
    let name = [first.as_str(), last.as_str()].join(" ").trim().to_string();
    if card.user != 0 {
        client
            .invoke(&tl::functions::contacts::AddContact {
                add_phone_privacy_exception: card.share,
                id: person(refs, card.user).await?.into(),
                first_name: first,
                last_name: last,
                phone: card.phone,
                note: None,
            })
            .await?;
        return Ok(Reply::Saved { user: card.user, name });
    }
    let entry = tl::types::InputPhoneContact { client_id: 0, phone: card.phone, first_name: first, last_name: last, note: None };
    let tl::enums::contacts::ImportedContacts::Contacts(found) = client.invoke(&tl::functions::contacts::ImportContacts { contacts: vec![entry.into()] }).await?;
    let user = found.imported.first().map(|tl::enums::ImportedContact::Contact(c)| c.user_id);
    found.users.into_iter().for_each(|u| drop(groups::remember(u)));
    let user = user.context(tr("Человека с этим номером нет в Telegram или он скрыл, что он здесь", "Nobody with this number is on Telegram, or they hide it"))?;
    Ok(Reply::Saved { user, name })
}

// ---- демо ----

pub(super) struct Demo {
    contacts: std::collections::HashSet<i64>,
    hidden: std::collections::HashSet<i64>,
    groups: Vec<crate::model::Chat>,
}

impl Demo {
    pub(super) fn new(chats: &[crate::model::Chat]) -> Self {
        let contacts = chats.iter().filter(|c| c.kind == crate::model::ChatKind::Contact).map(|c| c.id).collect();
        let groups = chats.iter().filter(|c| c.kind == crate::model::ChatKind::Group).cloned().collect();
        Self { contacts, hidden: Default::default(), groups }
    }

    /// CIEL_DEMO_STRANGER=1: первый чат — незнакомец.
    pub(super) fn handle(&mut self, request: Request) -> Option<Reply> {
        let stranger = std::env::var_os("CIEL_DEMO_STRANGER").is_some();
        Some(match request {
            Request::Bar { chat } => {
                let on = stranger && chat == 1 && !self.hidden.contains(&chat);
                Reply::Bar { chat, bar: Bar { add: on, block: on, spam: on } }
            }
            Request::Look { user } => Reply::Look(Card { user, first: "Анна".into(), last: "Петрова".into(), phone: "79000000000".into(), share: false }),
            Request::Save(card) if card.user == 0 && card.phone.ends_with('0') => Reply::Refused(tr("Человека с этим номером нет в Telegram или он скрыл, что он здесь", "Nobody with this number is on Telegram, or they hide it").into()),
            Request::Save(card) => {
                let user = if card.user == 0 { 777 } else { card.user };
                self.contacts.insert(user);
                self.hidden.insert(user);
                Reply::Saved { user, name: format!("{} {}", card.first.trim(), card.last.trim()).trim().into() }
            }
            Request::Delete { user } => {
                self.contacts.remove(&user);
                Reply::Deleted { user }
            }
            Request::Spam { chat, block } => {
                self.hidden.insert(chat);
                Reply::Reported { chat, blocked: block }
            }
            Request::Hide { chat } => {
                self.hidden.insert(chat);
                return None;
            }
            Request::Common { user } => {
                let list = self.groups.iter().map(|chat| crate::find::Found { chat: chat.clone(), outside: false, readonly: false }).collect();
                Reply::Common { user, list }
            }
        })
    }
}
