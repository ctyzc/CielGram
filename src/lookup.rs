//! Что спрашивают о сообщениях: все закреплённые, кто прочитал и поставил реакцию, ссылка.

use crate::model::Msg;

#[derive(Clone, Debug)]
pub enum Request {
    /// Закреплённые чата или темы форума.
    Pins { chat: i64, topic: Option<i32> },
    UnpinAll { chat: i64, topic: Option<i32> },
    /// `read` — своё сообщение: у чужого Telegram прочитавших не называет.
    Who { chat: i64, id: i32, read: bool },
}

/// Кто прочитал или поставил реакцию.
#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub id: i64,
    pub name: String,
    /// Пустая — только прочитал.
    pub reaction: String,
}

#[derive(Clone, Debug)]
pub enum Reply {
    /// От новых к старым.
    Pins { chat: i64, msgs: Vec<Msg> },
    Unpinned { chat: i64 },
    Who { chat: i64, id: i32, list: Vec<Person> },
}

/// Поставившие реакцию первыми, остальные прочитавшие за ними, каждый по разу на реакцию.
pub fn merge(reacted: Vec<Person>, read: Vec<Person>) -> Vec<Person> {
    let mut out: Vec<Person> = Vec::new();
    for p in reacted {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    for p in read {
        if out.iter().all(|x| x.id != p.id) {
            out.push(p);
        }
    }
    out
}

/// Сколько разных людей в списке.
pub fn count(list: &[Person]) -> usize {
    list.iter().map(|p| p.id).collect::<std::collections::HashSet<_>>().len()
}

/// Ссылка на сообщение: бывает только в каналах и супергруппах, у остальных чатов её нет.
pub fn link(chat: i64, username: &str, topic: i32, id: i32) -> Option<String> {
    const CHANNELS: i64 = -1_000_000_000_000;
    if id <= 0 || chat >= CHANNELS {
        return None;
    }
    let place = if username.is_empty() { format!("c/{}", CHANNELS - chat) } else { username.to_string() };
    Some(if topic > 1 && topic != id { format!("https://t.me/{place}/{topic}/{id}") } else { format!("https://t.me/{place}/{id}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_exist_only_in_channels_and_supergroups() {
        assert_eq!(link(-1_001_234_567_890, "", 0, 5).as_deref(), Some("https://t.me/c/1234567890/5"));
        assert_eq!(link(-1_001_234_567_890, "news", 0, 5).as_deref(), Some("https://t.me/news/5"));
        assert_eq!(link(-1_001_234_567_890, "news", 7, 9).as_deref(), Some("https://t.me/news/7/9"));
        assert_eq!(link(-1_001_234_567_890, "news", 1, 9).as_deref(), Some("https://t.me/news/9"));
        assert_eq!(link(42, "anna", 0, 5), None);
        assert_eq!(link(-500, "", 0, 5), None);
        // Сообщение старой группы: у него в новой номера нет.
        assert_eq!(link(-1_001_234_567_890, "news", 0, -5), None);
    }

    #[test]
    fn reactions_go_first_and_readers_are_not_repeated() {
        let p = |id, reaction: &str| Person { id, name: String::new(), reaction: reaction.into() };
        let list = merge(vec![p(1, "👍"), p(1, "🔥"), p(2, "👍")], vec![p(2, ""), p(3, "")]);
        assert_eq!(list, vec![p(1, "👍"), p(1, "🔥"), p(2, "👍"), p(3, "")]);
        assert_eq!(count(&list), 3);
    }
}
