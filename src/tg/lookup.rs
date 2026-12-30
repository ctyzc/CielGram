//! Закреплённые, прочитавшие и ссылки на стороне Telegram.

use anyhow::Context as _;
use grammers_client::{Client, tl};
use grammers_session::types::PeerRef;

use super::{Tx, faces, forum, groups, migrated, reactions};
use crate::{
    lang::tr,
    lookup::{Person, Reply, Request, merge},
    model::Event,
};

pub(super) async fn run(client: &Client, tx: &Tx, peer: Option<PeerRef>, request: Request) -> anyhow::Result<()> {
    let peer = peer.context(tr("чат не найден", "chat not found"))?;
    let reply = match request {
        Request::Pins { chat, topic } => Reply::Pins { chat, msgs: forum::pins(client, tx, peer, chat, topic).await? },
        Request::UnpinAll { chat, topic } => {
            // За один запрос снимаются не все: `offset` больше нуля — остались ещё.
            for _ in 0..50 {
                let done = client.invoke(&tl::functions::messages::UnpinAllMessages { peer: peer.into(), top_msg_id: topic, saved_peer_id: None }).await?;
                let tl::enums::messages::AffectedHistory::History(done) = done;
                if done.offset <= 0 {
                    break;
                }
            }
            Reply::Unpinned { chat }
        }
        Request::Who { chat, id, read } => {
            let (peer, real) = migrated::route(client, chat, peer, id).await?;
            let (reacted, read) = tokio::join!(reacted(client, peer, real), async {
                if read { readers(client, peer, real).await } else { Ok(Vec::new()) }
            });
            // Отказ одного (большая группа, старое сообщение) второму не мешает.
            Reply::Who { chat, id, list: merge(reacted.unwrap_or_default(), read.unwrap_or_default()) }
        }
    };
    let _ = tx.send(Event::Lookup(reply)).await;
    Ok(())
}

async fn reacted(client: &Client, peer: PeerRef, id: i32) -> anyhow::Result<Vec<Person>> {
    let request = tl::functions::messages::GetMessageReactionsList { peer: peer.into(), id, reaction: None, offset: None, limit: 50 };
    let tl::enums::messages::MessageReactionsList::List(found) = client.invoke(&request).await?;
    let mut names = std::collections::HashMap::new();
    for user in found.users {
        if let Some((p, _)) = groups::remember(user) {
            names.insert(p.id, p.name);
        }
    }
    for chat in &found.chats {
        if let tl::enums::Chat::Channel(c) = chat {
            names.insert(faces::peer_id(&tl::types::PeerChannel { channel_id: c.id }.into()).bot_api_dialog_id_unchecked(), c.title.clone());
        }
    }
    let people = found.reactions.into_iter().filter_map(|tl::enums::MessagePeerReaction::Reaction(r)| {
        let id = faces::peer_id(&r.peer_id).bot_api_dialog_id_unchecked();
        Some(Person { id, name: names.get(&id)?.clone(), reaction: reactions::name(&r.reaction)? })
    });
    Ok(people.collect())
}

async fn readers(client: &Client, peer: PeerRef, id: i32) -> anyhow::Result<Vec<Person>> {
    let found = client.invoke(&tl::functions::messages::GetMessageReadParticipants { peer: peer.into(), msg_id: id }).await?;
    let mut ids = Vec::new();
    for tl::enums::ReadParticipantDate::Date(r) in found {
        // Незнакомых без ключа доступа Telegram назвать не даст.
        if let Ok(known) = groups::met(r.user_id).await {
            ids.push(known.into());
        }
    }
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let users = client.invoke(&tl::functions::users::GetUsers { id: ids }).await?;
    Ok(users.into_iter().filter_map(groups::remember).map(|(p, _)| Person { id: p.id, name: p.name, reaction: String::new() }).collect())
}

/// Ответ демо: закреплены три последних сообщения переписки.
pub(super) fn demo(request: Request) -> Reply {
    match request {
        Request::Pins { chat, .. } => {
            let text = ["Встречаемся в субботу в 18:00 у входа", "Список того, что взять с собой", "Правила группы"];
            let msgs = text.iter().zip(1..).map(|(t, i)| crate::model::Msg { text: t.to_string(), sender: "Анна".into(), date: crate::schedule::now() - 86_400 * i64::from(i), ..super::demo_msg(chat, i) }).collect();
            Reply::Pins { chat, msgs }
        }
        Request::UnpinAll { chat, .. } => Reply::Unpinned { chat },
        Request::Who { chat, id, .. } => {
            let person = |id, name: &str, reaction: &str| Person { id, name: name.into(), reaction: reaction.into() };
            Reply::Who { chat, id, list: vec![person(101, "Анна Петрова", "👍"), person(102, "Марко Йованович", "🔥"), person(103, "Борис", "")] }
        }
    }
}
