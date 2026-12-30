//! Счётчики на папках и на значке в трее: чистые правила.

use std::collections::HashSet;

use crate::model::{Chat, Folder};

/// Чат просит внимания: есть непрочитанное со звуком или меня упомянули.
fn loud(c: &Chat, mentions: &HashSet<i64>) -> bool {
    !c.archived && (mentions.contains(&c.id) || (!c.muted && (c.unread > 0 || c.unread_mark)))
}

/// Что считать на значке программы.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Count {
    /// Сообщения, а не чаты.
    pub messages: bool,
    /// И чаты без звука.
    pub muted: bool,
}

/// Число на значке программы. Чат без звука с упоминанием и чат, помеченный непрочитанным,
/// считаются за одно. `topics` — сколько непрочитанного в темах форума со звуком, если известно:
/// в форуме решает звук темы, а не группы.
pub fn total(chats: &[Chat], mentions: &HashSet<i64>, count: Count, topics: impl Fn(&Chat) -> Option<i32>) -> usize {
    chats
        .iter()
        .filter(|c| !c.archived)
        .map(|c| {
            let unread = if count.muted { c.unread } else { topics(c).unwrap_or(if c.muted { 0 } else { c.unread }) };
            let marked = mentions.contains(&c.id) || (c.unread_mark && (count.muted || !c.muted));
            match unread.max(0) as usize {
                0 => usize::from(marked),
                n if count.messages => n,
                _ => 1,
            }
        })
        .sum()
}

/// Число у названия папки (`None` — «Все чаты») и признак, что всё это без звука. Ноль не пишется.
/// `muted` — показывать ли число, когда непрочитанное только в чатах без звука.
pub fn folder(chats: &[Chat], folder: Option<&Folder>, mentions: &HashSet<i64>, muted: bool) -> Option<(usize, bool)> {
    let inside = || chats.iter().filter(|c| folder.map_or(!c.archived, |f| f.contains(c)));
    let count = inside().filter(|c| loud(c, mentions)).count();
    if count > 0 {
        return Some((count, false));
    }
    let quiet = inside().filter(|c| muted && (c.unread > 0 || c.unread_mark)).count();
    (quiet > 0).then_some((quiet, true))
}

/// Число на строке архива: в скольких чатах там есть непрочитанное.
pub fn archive(chats: &[Chat]) -> usize {
    chats.iter().filter(|c| c.archived && (c.unread > 0 || c.unread_mark)).count()
}

#[cfg(test)]
mod tests {
    use super::{Count, folder, total};
    use crate::model::{Chat, ChatKind, Folder};
    use std::collections::HashSet;

    fn chat(id: i64, unread: i32, muted: bool) -> Chat {
        Chat { id, name: String::new(), last_text: String::new(), last_date: 0, unread, kind: ChatKind::Group, last_out: false, read_outbox: 0, username: String::new(), pinned: false, muted, archived: false, unread_mark: false, app: false, forum: false, top: 0 }
    }

    #[test]
    fn counts() {
        let chats = [chat(1, 5, false), chat(2, 1, true), chat(3, 0, false)];
        let none = HashSet::new();
        let usual = Count { messages: true, muted: false };
        let no = |_: &Chat| None;
        assert_eq!(total(&chats, &none, usual, no), 5);
        // Упоминание слышно и в чате без звука.
        assert_eq!(total(&chats, &HashSet::from([2]), usual, no), 6);
        assert_eq!(total(&chats, &none, Count { muted: true, ..usual }, no), 6);
        assert_eq!(total(&chats, &none, Count { messages: false, muted: true }, no), 2);
        // В форуме считаются только темы со звуком.
        assert_eq!(total(&chats, &none, usual, |c| (c.id == 1).then_some(2)), 2);
        assert_eq!(total(&chats, &none, usual, |c| (c.id == 1).then_some(0)), 0);
        assert_eq!(folder(&chats, None, &none, true), Some((1, false)));
        assert_eq!(folder(&chats[1..], None, &none, true), Some((1, true)));
        assert_eq!(folder(&chats[1..], None, &none, false), None);
        assert_eq!(folder(&chats[2..], None, &none, true), None);
        let only = Folder { include: vec![3], ..Default::default() };
        assert_eq!(folder(&chats, Some(&only), &none, true), None);
    }
}
