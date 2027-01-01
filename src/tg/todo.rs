//! Списки задач: разбор, отметки, дописывание, создание и правка.

use anyhow::Context as _;
use grammers_client::{Client, message::InputMessage, tl};

use super::{Refs, Tx, manner, peer_chat};
use crate::{
    lang::tr,
    model::Event,
    todo::{Item, Reply, Request, Todo},
};

pub(super) fn of(media: &tl::types::MessageMediaToDo) -> Todo {
    let tl::enums::TodoList::List(list) = &media.todo;
    let done = |id: i32| {
        media.completions.iter().flatten().find_map(|tl::enums::TodoCompletion::Completion(c)| (c.id == id).then(|| peer_chat(&c.completed_by)))
    };
    let items = list
        .list
        .iter()
        .map(|tl::enums::TodoItem::Item(i)| {
            let tl::enums::TextWithEntities::Entities(text) = &i.title;
            Item { id: i.id, text: text.text.clone(), by: done(i.id).unwrap_or(0) }
        })
        .collect();
    let tl::enums::TextWithEntities::Entities(title) = &list.title;
    Todo { title: title.text.clone(), items, append: list.others_can_append, complete: list.others_can_complete }
}

fn plain(text: &str) -> tl::enums::TextWithEntities {
    tl::types::TextWithEntities { text: text.into(), entities: Vec::new() }.into()
}

fn raw(items: &[Item]) -> Vec<tl::enums::TodoItem> {
    items.iter().map(|i| tl::types::TodoItem { id: i.id, title: plain(&i.text) }.into()).collect()
}

fn input(t: &Todo) -> tl::enums::InputMedia {
    let todo = tl::types::TodoList { others_can_append: t.append, others_can_complete: t.complete, title: plain(&t.title), list: raw(&t.items) };
    tl::types::InputMediaTodo { todo: todo.into() }.into()
}

fn explain(e: &anyhow::Error) -> String {
    let text = e.to_string();
    let known = [
        ("PREMIUM_ACCOUNT_REQUIRED", tr("Telegram разрешает это только с подпиской Premium", "Telegram allows this only with a Premium subscription")),
        ("TODO_NOT_MODIFIED", tr("список уже такой", "the list is already like this")),
        ("CHAT_WRITE_FORBIDDEN", tr("в этот чат нельзя писать", "you cannot write in this chat")),
        ("MESSAGE_ID_INVALID", tr("сообщение не найдено", "message not found")),
        ("FLOOD_WAIT", tr("Telegram просит подождать: слишком много запросов", "Telegram asks to wait: too many requests")),
    ];
    known.iter().find(|(code, _)| text.contains(code)).map_or(text.clone(), |(_, words)| (*words).to_string())
}

pub(super) async fn run(client: &Client, tx: &Tx, refs: &Refs, request: Request) {
    let reply = match request {
        Request::Rights => {
            // Не узнали — пункта в меню просто нет.
            let Ok(premium) = super::reactions::premium(client).await else { return };
            Reply::Rights(premium)
        }
        Request::Mark { chat, id, item, done } => {
            let (completed, incompleted) = if done { (vec![item], Vec::new()) } else { (Vec::new(), vec![item]) };
            match change(client, tx, refs, chat, id, |peer, msg_id| tl::functions::messages::ToggleTodoCompleted { peer, msg_id, completed, incompleted }).await {
                Ok(()) => return,
                Err(e) => Reply::Unmarked { chat, id, item, done, error: explain(&e) },
            }
        }
        Request::Append { chat, id, items } => {
            let sent = change(client, tx, refs, chat, id, |peer, msg_id| tl::functions::messages::AppendTodoList { peer, msg_id, list: raw(&items) }).await;
            Reply::Saved { chat, error: sent.err().map(|e| explain(&e)) }
        }
        Request::Edit { chat, id, todo } => {
            let sent = change(client, tx, refs, chat, id, |peer, id| tl::functions::messages::EditMessage {
                no_webpage: false,
                invert_media: false,
                peer,
                id,
                message: None,
                media: Some(input(&todo)),
                reply_markup: None,
                entities: None,
                schedule_date: None,
                schedule_repeat_period: None,
                quick_reply_shortcut_id: None,
                rich_message: None,
            })
            .await;
            Reply::Saved { chat, error: sent.err().map(|e| explain(&e)) }
        }
        Request::Create { chat, reply_to, todo } => {
            let sent = async {
                let peer = refs.lock().ok().and_then(|r| r.get(&chat).copied()).context(tr("чат не найден", "chat not found"))?;
                let way = manner::Way::now(client).await?;
                let m = client.send_message(peer, way.apply(InputMessage::new().media(input(&todo)).reply_to(reply_to))).await?;
                manner::finish(client, tx, chat, &m, way).await;
                anyhow::Ok(())
            };
            Reply::Saved { chat, error: sent.await.err().map(|e| explain(&e)) }
        }
    };
    let _ = tx.send(Event::Todo(reply)).await;
}

/// Меняет список в сообщении и перечитывает его: ответ сервера мимо общего потока событий.
async fn change<R>(client: &Client, tx: &Tx, refs: &Refs, chat: i64, id: i32, request: impl FnOnce(tl::enums::InputPeer, i32) -> R) -> anyhow::Result<()>
where
    R: tl::RemoteCall<Return = tl::enums::Updates>,
{
    let peer = refs.lock().ok().and_then(|r| r.get(&chat).copied()).context(tr("чат не найден", "chat not found"))?;
    let (peer, id) = super::migrated::route(client, chat, peer, id).await?;
    client.invoke(&request(peer.into(), id)).await?;
    // Дело сделано: неудача перечитывания — не ошибка, правка придёт и сама.
    if let Ok(found) = client.get_messages_by_id(peer, &[id]).await
        && let Some(m) = found.into_iter().flatten().next()
    {
        let _ = tx.send(Event::Edited(super::to_msg(&m))).await;
    }
    Ok(())
}

// ---- демо ----

pub(super) fn sample(own: bool) -> Todo {
    let item = |id, text: &str, by| Item { id, text: text.into(), by };
    if own {
        let items = vec![item(1, "Билеты", 1), item(2, "Забронировать жильё", 0), item(3, "Собрать рюкзак и проверить документы", 0)];
        return Todo { title: "Поездка".into(), items, append: false, complete: false };
    }
    let items = vec![item(1, "Купить молоко", 2), item(2, "Полить цветы", 1), item(3, "Вынести мусор", 0)];
    Todo { title: "Дела на выходные".into(), items, append: true, complete: true }
}

/// Список, который изменила форма: в демо сервер — мы сами.
pub(super) fn demo(request: Request) -> (Option<(i64, Todo)>, Option<Reply>) {
    match request {
        Request::Rights => (None, Some(Reply::Rights(true))),
        Request::Mark { .. } => (None, None),
        Request::Create { chat, todo, .. } => (Some((chat, todo)), Some(Reply::Saved { chat, error: None })),
        Request::Append { chat, .. } | Request::Edit { chat, .. } => (None, Some(Reply::Saved { chat, error: None })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_from_telegram_knows_who_did_what() {
        let sent = Todo { append: true, ..sample(true) };
        let tl::enums::InputMedia::Todo(x) = input(&sent) else { panic!() };
        let by = |id, user_id| tl::types::TodoCompletion { id, completed_by: tl::types::PeerUser { user_id }.into(), date: 5 }.into();
        let got = of(&tl::types::MessageMediaToDo { todo: x.todo, completions: Some(vec![by(1, 1), by(3, 42)]) });
        assert_eq!(got.items.iter().map(|i| i.by).collect::<Vec<_>>(), [1, 0, 42]);
        assert_eq!((got.title, got.append, got.complete), (sent.title, true, false));
    }
}
