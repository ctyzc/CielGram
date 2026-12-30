//! Папки с чатами: создать, изменить, удалить, переставить.

use std::collections::HashMap;

use grammers_client::{Client, tl};
use grammers_session::types::PeerRef;

use super::{Refs, Tx, load_folders, pins::filter_peer};
use crate::{
    folders::{Reply, Request, explain},
    lang::tr,
    model::{Event, Folder},
};

pub(super) async fn run(client: Client, tx: Tx, refs: Refs, request: Request) {
    let refs = refs.lock().map(|r| r.clone()).unwrap_or_default();
    let changes = !matches!(request, Request::Load | Request::Tags(_));
    let result = handle(&client, &tx, &refs, request).await;
    // И после отказа на экране должно быть то, что у сервера.
    if changes {
        if let Ok(list) = load_folders(&client).await {
            let _ = tx.send(Event::Folders(list)).await;
        }
    }
    let reply = match result {
        Ok(()) if changes => Reply::Saved,
        Ok(()) => return,
        Err(e) => Reply::Failed(explain(&e.to_string())),
    };
    let _ = tx.send(Event::FolderBook(reply)).await;
}

async fn filters(client: &Client) -> anyhow::Result<tl::types::messages::DialogFilters> {
    let tl::enums::messages::DialogFilters::Filters(all) = client.invoke(&tl::functions::messages::GetDialogFilters {}).await?;
    Ok(all)
}

fn id_of(f: &tl::enums::DialogFilter) -> i32 {
    match f {
        tl::enums::DialogFilter::Filter(x) => x.id,
        tl::enums::DialogFilter::Chatlist(x) => x.id,
        tl::enums::DialogFilter::Default => 0,
    }
}

/// Список с сервера, приведённый к нужному: прежние записи сохраняются, новые берутся из `known`.
fn peers(now: Vec<tl::enums::InputPeer>, want: &[i64], me: i64, known: &impl Fn(i64) -> Option<tl::enums::InputPeer>) -> Vec<tl::enums::InputPeer> {
    let mut out: Vec<tl::enums::InputPeer> = Vec::new();
    let mut have = Vec::new();
    for p in now {
        if let Some(id) = filter_peer(&p, me).filter(|id| want.contains(id) && !have.contains(id)) {
            have.push(id);
            out.push(p);
        }
    }
    out.extend(want.iter().filter(|id| !have.contains(id)).filter_map(|id| known(*id)));
    out
}

fn title(text: &str) -> tl::enums::TextWithEntities {
    tl::types::TextWithEntities { text: text.trim().to_string(), entities: Vec::new() }.into()
}

fn same_title(now: &tl::enums::TextWithEntities, text: &str) -> bool {
    let tl::enums::TextWithEntities::Entities(now) = now;
    now.text == text.trim()
}

/// Правит запись сервера: значок, цвет и всё, чего в `f` нет, остаётся.
fn apply(raw: &mut tl::enums::DialogFilter, f: &Folder, me: i64, known: &impl Fn(i64) -> Option<tl::enums::InputPeer>) {
    match raw {
        tl::enums::DialogFilter::Filter(x) => {
            if !same_title(&x.title, &f.title) {
                x.title = title(&f.title);
            }
            (x.contacts, x.non_contacts, x.groups, x.broadcasts, x.bots) = (f.contacts, f.non_contacts, f.groups, f.broadcasts, f.bots);
            (x.exclude_muted, x.exclude_read, x.exclude_archived) = (f.exclude_muted, f.exclude_read, f.exclude_archived);
            x.pinned_peers.retain(|p| filter_peer(p, me).is_some_and(|id| f.include.contains(&id)));
            let pinned: Vec<i64> = x.pinned_peers.iter().filter_map(|p| filter_peer(p, me)).collect();
            let rest: Vec<i64> = f.include.iter().copied().filter(|id| !pinned.contains(id)).collect();
            x.include_peers = peers(std::mem::take(&mut x.include_peers), &rest, me, known);
            x.exclude_peers = peers(std::mem::take(&mut x.exclude_peers), &f.exclude, me, known);
        }
        tl::enums::DialogFilter::Chatlist(x) => {
            if !same_title(&x.title, &f.title) {
                x.title = title(&f.title);
            }
            x.pinned_peers.retain(|p| filter_peer(p, me).is_some_and(|id| f.include.contains(&id)));
            let pinned: Vec<i64> = x.pinned_peers.iter().filter_map(|p| filter_peer(p, me)).collect();
            let rest: Vec<i64> = f.include.iter().copied().filter(|id| !pinned.contains(id)).collect();
            x.include_peers = peers(std::mem::take(&mut x.include_peers), &rest, me, known);
        }
        tl::enums::DialogFilter::Default => {}
    }
}

fn blank(id: i32) -> tl::enums::DialogFilter {
    tl::types::DialogFilter {
        contacts: false,
        non_contacts: false,
        groups: false,
        broadcasts: false,
        bots: false,
        exclude_muted: false,
        exclude_read: false,
        exclude_archived: false,
        title_noanimate: false,
        id,
        title: title(""),
        emoticon: None,
        color: None,
        pinned_peers: Vec::new(),
        include_peers: Vec::new(),
        exclude_peers: Vec::new(),
    }
    .into()
}

/// Порядок для сервера: «Все чаты» остаются на своём месте.
fn whole_order(now: &[i32], order: &[i32]) -> Vec<i32> {
    let mut out: Vec<i32> = order.iter().copied().filter(|id| *id != 0 && now.contains(id)).collect();
    out.extend(now.iter().filter(|id| **id != 0 && !order.contains(id)));
    if let Some(at) = now.iter().position(|id| *id == 0) {
        out.insert(at.min(out.len()), 0);
    }
    out
}

async fn handle(client: &Client, tx: &Tx, refs: &HashMap<i64, PeerRef>, request: Request) -> anyhow::Result<()> {
    use tl::functions::messages as m;
    match request {
        Request::Load => {
            let _ = tx.send(Event::FolderBook(Reply::Tags(filters(client).await?.tags_enabled))).await;
            let list = client.invoke(&m::GetSuggestedDialogFilters {}).await?;
            let list = list
                .into_iter()
                .filter_map(|tl::enums::DialogFilterSuggested::Suggested(s)| {
                    let tl::enums::DialogFilter::Filter(x) = s.filter else { return None };
                    let tl::enums::TextWithEntities::Entities(name) = x.title;
                    let f = Folder {
                        title: name.text,
                        contacts: x.contacts,
                        non_contacts: x.non_contacts,
                        groups: x.groups,
                        broadcasts: x.broadcasts,
                        bots: x.bots,
                        exclude_read: x.exclude_read,
                        exclude_muted: x.exclude_muted,
                        exclude_archived: x.exclude_archived,
                        ..Default::default()
                    };
                    Some((f, s.description))
                })
                .collect();
            let _ = tx.send(Event::FolderBook(Reply::Suggested(list))).await;
        }
        Request::Save(f) => {
            let all = filters(client).await?.filters;
            let me = client.get_me().await?.id().bot_api_dialog_id_unchecked();
            let known = |id: i64| refs.get(&id).map(|p| tl::enums::InputPeer::from(*p));
            let (id, mut raw) = if f.id == 0 {
                let id = (2..=255).find(|id| all.iter().all(|x| id_of(x) != *id)).ok_or_else(|| anyhow::anyhow!("DIALOG_FILTERS_TOO_MUCH"))?;
                (id, blank(id))
            } else {
                let raw = all.into_iter().find(|x| id_of(x) == f.id).ok_or_else(|| anyhow::anyhow!(tr("папка не найдена", "folder not found")))?;
                (f.id, raw)
            };
            apply(&mut raw, &f, me, &known);
            client.invoke(&m::UpdateDialogFilter { id, filter: Some(raw) }).await?;
        }
        Request::Delete(id) => {
            let all = filters(client).await?.filters;
            // Папку по чужой ссылке не удаляют, а покидают; чаты при этом остаются.
            let shared = all.iter().any(|f| matches!(f, tl::enums::DialogFilter::Chatlist(x) if x.id == id && !x.has_my_invites));
            if shared {
                let chatlist = tl::types::InputChatlistDialogFilter { filter_id: id }.into();
                client.invoke(&tl::functions::chatlists::LeaveChatlist { chatlist, peers: Vec::new() }).await?;
            } else {
                client.invoke(&m::UpdateDialogFilter { id, filter: None }).await?;
            }
        }
        Request::Order(order) => {
            let now: Vec<i32> = filters(client).await?.filters.iter().map(id_of).collect();
            client.invoke(&m::UpdateDialogFiltersOrder { order: whole_order(&now, &order) }).await?;
        }
        Request::Tags(enabled) => {
            client.invoke(&m::ToggleDialogFilterTags { enabled }).await?;
            let _ = tx.send(Event::FolderBook(Reply::Tags(enabled))).await;
        }
    }
    Ok(())
}

/// Демо: папки в памяти.
pub(super) fn demo(list: &mut Vec<Folder>, request: Request) -> Vec<Event> {
    match request {
        Request::Load => vec![
            Event::FolderBook(Reply::Tags(false)),
            Event::FolderBook(Reply::Suggested(vec![(Folder { title: "Непрочитан.".into(), contacts: true, non_contacts: true, groups: true, broadcasts: true, bots: true, exclude_read: true, ..Default::default() }, "Все чаты с новыми сообщениями".into())])),
        ],
        Request::Tags(on) => vec![Event::FolderBook(Reply::Tags(on))],
        change => {
            match change {
                Request::Save(mut f) if f.id == 0 => {
                    f.id = (2..).find(|id| list.iter().all(|x| x.id != *id)).unwrap_or(2);
                    list.push(f);
                }
                Request::Save(f) => {
                    if let Some(slot) = list.iter_mut().find(|x| x.id == f.id) {
                        *slot = f;
                    }
                }
                Request::Delete(id) => list.retain(|f| f.id != id),
                Request::Order(order) => list.sort_by_key(|f| order.iter().position(|id| *id == f.id)),
                _ => {}
            }
            vec![Event::Folders(list.clone()), Event::FolderBook(Reply::Saved)]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(id: i64) -> tl::enums::InputPeer {
        tl::types::InputPeerUser { user_id: id, access_hash: 7 }.into()
    }

    #[test]
    fn editing_keeps_what_the_program_does_not_show() {
        let mut raw = blank(4);
        let tl::enums::DialogFilter::Filter(x) = &mut raw else { unreachable!() };
        (x.emoticon, x.color, x.title) = (Some("🎓".into()), Some(3), title("Школа"));
        (x.pinned_peers, x.include_peers, x.exclude_peers) = (vec![user(1)], vec![user(2), user(3)], vec![user(9)]);
        let f = Folder { id: 4, title: "Учёба".into(), include: vec![1, 3, 5], exclude: vec![], groups: true, ..Default::default() };
        apply(&mut raw, &f, 100, &|id| Some(user(id)));
        let tl::enums::DialogFilter::Filter(x) = raw else { unreachable!() };
        assert_eq!((x.emoticon.as_deref(), x.color, x.groups), (Some("🎓"), Some(3), true));
        assert!(same_title(&x.title, "Учёба"));
        assert_eq!((x.pinned_peers, x.include_peers, x.exclude_peers), (vec![user(1)], vec![user(3), user(5)], vec![]));
    }

    #[test]
    fn all_chats_keep_their_place() {
        assert_eq!(whole_order(&[0, 2, 3, 4], &[4, 2, 3]), [0, 4, 2, 3]);
        assert_eq!(whole_order(&[2, 0, 3], &[3, 2]), [3, 0, 2]);
        // Созданная на телефоне папка, о которой здесь ещё не знают, не теряется.
        assert_eq!(whole_order(&[0, 2, 3], &[3]), [0, 3, 2]);
    }
}
