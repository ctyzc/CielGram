//! Чат в отдельном окне: кому из окон достаётся событие от Telegram.

use crate::model::{Cmd, Event};

/// Кусок переписки, который просит одно окно: другому окну с тем же чатом он не нужен.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Older,
    Newer,
    Around,
    Unread,
    Found,
}

/// Что просит команда.
pub fn asks(cmd: &Cmd) -> Option<(Page, i64)> {
    Some(match cmd {
        Cmd::LoadOlder { chat, .. } | Cmd::TopicOlder { chat, .. } => (Page::Older, *chat),
        Cmd::Newer { chat, .. } | Cmd::TopicNewer { chat, .. } => (Page::Newer, *chat),
        Cmd::Jump { chat, .. } => (Page::Around, *chat),
        Cmd::Unread { chat, .. } => (Page::Unread, *chat),
        Cmd::Search { chat, .. } | Cmd::SearchFrom { chat, .. } => (Page::Found, *chat),
        _ => return None,
    })
}

/// Кому событие.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    All,
    /// Только главному: вход, звонки, открытие чатов, разделы настроек.
    Main,
    /// Тому окну, в котором сейчас работают: вопросы, ошибки, ответы ботов.
    Front,
    /// Тому, кто просил.
    Asked(Page, i64),
}

pub fn to(ev: &Event) -> To {
    match ev {
        Event::History { chat, older: true, .. } | Event::TopicHistory { chat, older: true, .. } => To::Asked(Page::Older, *chat),
        Event::Newer { chat, .. } | Event::TopicNewer { chat, .. } => To::Asked(Page::Newer, *chat),
        Event::Around { chat, .. } => To::Asked(Page::Around, *chat),
        Event::UnreadAt { chat, .. } => To::Asked(Page::Unread, *chat),
        Event::SearchResults { chat, .. } => To::Asked(Page::Found, *chat),
        Event::Error(_) | Event::Done(_) | Event::SendFailed { .. } | Event::VoiceFailed { .. } | Event::Bot(_) | Event::Inline(_) | Event::Lookup(_) | Event::Todo(crate::todo::Reply::Unmarked { .. }) => To::Front,
        Event::Phase(_)
        | Event::SignedOut
        | Event::Open { .. }
        | Event::SecretOpen(_)
        | Event::Invite(_)
        | Event::ThemeFile { .. }
        | Event::Call(_)
        | Event::Talk(_)
        | Event::CallLog(_)
        | Event::SearchedAll { .. }
        | Event::Found { .. }
        | Event::Stories(_)
        | Event::Export(_)
        | Event::Me(_)
        | Event::Account(_)
        | Event::Alerts(_)
        | Event::Safety(_)
        | Event::FolderBook(_)
        | Event::Replies(_) => To::Main,
        _ => To::All,
    }
}

/// Кто из отдельных окон ждёт ответа. Главное окно не записывается: чего здесь нет, то его.
#[derive(Default, Debug)]
pub struct Asked(Vec<(Page, i64, u64)>);

impl Asked {
    pub fn note(&mut self, page: Page, chat: i64, window: u64) {
        self.0.push((page, chat, window));
    }

    pub fn answer(&mut self, page: Page, chat: i64) -> Option<u64> {
        let at = self.0.iter().position(|(p, c, _)| (*p, *c) == (page, chat))?;
        Some(self.0.remove(at).2)
    }

    /// Окно закрыли.
    pub fn forget(&mut self, window: u64) {
        self.0.retain(|(_, _, w)| *w != window);
    }

    /// Запрос не удался, а какой — неизвестно: ответа уже не ждём.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_goes_only_to_the_window_that_asked() {
        let mut asked = Asked::default();
        let (page, chat) = asks(&Cmd::LoadOlder { chat: 5, before_id: 10 }).unwrap();
        asked.note(page, chat, 1);
        let reply = Event::History { chat: 5, msgs: Vec::new(), older: true };
        let To::Asked(page, chat) = to(&reply) else { panic!("{reply:?}") };
        assert_eq!(asked.answer(page, chat), Some(1));
        // Второй такой ответ просило уже главное окно.
        assert_eq!(asked.answer(page, chat), None);
        assert_eq!(to(&Event::History { chat: 5, msgs: Vec::new(), older: false }), To::All);
    }

    #[test]
    fn a_closed_window_waits_for_nothing() {
        let mut asked = Asked::default();
        asked.note(Page::Around, 5, 1);
        asked.note(Page::Around, 5, 2);
        asked.forget(1);
        assert_eq!(asked.answer(Page::Around, 5), Some(2));
    }
}
