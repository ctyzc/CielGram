//! История звонков на стороне Telegram.

use grammers_client::{Client, tl};
use grammers_session::types::{PeerAuth, PeerId, PeerRef};

use super::{Refs, Tx, groups};
use crate::{
    call_log::{Kind, Record, Reply, Request},
    lang::tr,
    model::Event,
};

const PAGE: i32 = 100;

pub(super) async fn run(client: Client, tx: Tx, refs: Refs, request: Request) {
    let reply = handle(&client, &refs, request).await.unwrap_or_else(|e| Reply::Failed(groups::explain(&e.to_string())));
    let _ = tx.send(Event::CallLog(reply)).await;
}

async fn handle(client: &Client, refs: &Refs, request: Request) -> anyhow::Result<Reply> {
    Ok(match request {
        Request::Load { before } => {
            let (list, next) = load(client, refs, before).await?;
            Reply::Page { before, list, next }
        }
        Request::Forget { ids } => {
            client.invoke(&tl::functions::messages::DeleteMessages { revoke: false, id: ids.clone() }).await?;
            Reply::Forgotten { ids }
        }
    })
}

async fn load(client: &Client, refs: &Refs, before: i32) -> anyhow::Result<(Vec<Record>, i32)> {
    use tl::enums::messages::Messages as M;
    let request = tl::functions::messages::Search {
        peer: tl::enums::InputPeer::Empty,
        q: String::new(),
        from_id: None,
        saved_peer_id: None,
        saved_reaction: None,
        top_msg_id: None,
        filter: tl::types::InputMessagesFilterPhoneCalls { missed: false }.into(),
        min_date: 0,
        max_date: 0,
        offset_id: before,
        add_offset: 0,
        limit: PAGE,
        max_id: 0,
        min_id: 0,
        hash: 0,
    };
    let (messages, users, whole) = match client.invoke(&request).await? {
        M::Messages(x) => (x.messages, x.users, true),
        M::Slice(x) => (x.messages, x.users, false),
        M::ChannelMessages(x) => (x.messages, x.users, false),
        M::NotModified(_) => (Vec::new(), Vec::new(), true),
    };
    let next = if whole { 0 } else { messages.last().map_or(0, |m| m.id()) };
    if let Ok(mut refs) = refs.lock() {
        // Без ключа доступа человеку из истории не перезвонить; более свежий ключ не трогаем.
        for u in &users {
            if let tl::enums::User::User(u) = u
                && let (Some(id), Some(hash), false) = (PeerId::user(u.id), u.access_hash, u.min)
            {
                refs.entry(u.id).or_insert(PeerRef { id, auth: PeerAuth::from_hash(hash) });
            }
        }
    }
    let names: std::collections::HashMap<i64, String> = users.into_iter().filter_map(groups::remember).map(|(p, _)| (p.id, p.name)).collect();
    let list = messages.iter().filter_map(|m| record(m, &names)).collect();
    Ok((list, next))
}

fn record(m: &tl::enums::Message, names: &std::collections::HashMap<i64, String>) -> Option<Record> {
    let tl::enums::Message::Service(m) = m else { return None };
    let (tl::enums::MessageAction::PhoneCall(call), tl::enums::Peer::User(peer)) = (&m.action, &m.peer_id) else { return None };
    let missed = matches!(call.reason, Some(tl::enums::PhoneCallDiscardReason::Missed | tl::enums::PhoneCallDiscardReason::Busy)) && call.duration.is_none();
    let kind = match (m.out, missed) {
        (true, _) => Kind::Out,
        (false, true) => Kind::Missed,
        (false, false) => Kind::In,
    };
    let name = names.get(&peer.user_id).cloned().unwrap_or_else(|| tr("Удалённый аккаунт", "Deleted account").into());
    Some(Record { id: m.id, user: peer.user_id, name, kind, video: call.video, date: i64::from(m.date), seconds: call.duration.unwrap_or(0) })
}

pub(super) fn demo(request: Request, chats: &[crate::model::Chat]) -> Reply {
    match request {
        Request::Load { before } => {
            let people: Vec<_> = chats.iter().filter(|c| c.kind == crate::model::ChatKind::Contact).collect();
            let kinds = [Kind::Missed, Kind::Missed, Kind::Out, Kind::In, Kind::Out, Kind::Missed];
            let list = (0..24i32)
                .filter_map(|i| {
                    let who = people.get(i as usize / 2 % people.len().max(1))?;
                    let kind = kinds[i as usize % kinds.len()];
                    let seconds = if kind == Kind::Missed { 0 } else { 40 + i * 37 };
                    Some(Record { id: 9000 - i, user: who.id, name: who.name.clone(), kind, video: i % 5 == 3, date: crate::schedule::now() - 7000 * i64::from(i), seconds })
                })
                .collect();
            Reply::Page { before, list, next: 0 }
        }
        Request::Forget { ids } => Reply::Forgotten { ids },
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, record, tl};

    #[test]
    fn only_an_unanswered_incoming_call_is_missed() {
        let kind = |out, reason, duration| {
            let action = tl::types::MessageActionPhoneCall { video: false, call_id: 1, reason, duration }.into();
            let m = tl::types::MessageService {
                out, mentioned: false, media_unread: false, reactions_are_possible: false, silent: false, post: false, legacy: false,
                id: 7, from_id: None, peer_id: tl::types::PeerUser { user_id: 1 }.into(), saved_peer_id: None, reply_to: None, date: 1, action, reactions: None, ttl_period: None,
            };
            record(&m.into(), &Default::default()).unwrap().kind
        };
        let missed = || Some(tl::enums::PhoneCallDiscardReason::Missed);
        assert_eq!(kind(false, missed(), None), Kind::Missed);
        assert_eq!(kind(true, missed(), None), Kind::Out);
        assert_eq!(kind(false, Some(tl::enums::PhoneCallDiscardReason::Hangup), Some(5)), Kind::In);
    }
}
