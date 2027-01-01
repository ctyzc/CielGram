//! Свои контакты: добавить, переименовать, удалить, и что Telegram предлагает о незнакомце.

/// Что предложить над перепиской с человеком.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bar {
    pub add: bool,
    pub block: bool,
    pub spam: bool,
}

impl Bar {
    pub fn is_empty(self) -> bool {
        self == Self::default()
    }
}

/// Имя и телефон из окна «Новый контакт».
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    /// 0 — ещё не известно, кто это: ищем по телефону.
    pub user: i64,
    pub first: String,
    pub last: String,
    pub phone: String,
    /// Показать этому человеку мой номер.
    pub share: bool,
}

#[derive(Clone, Debug)]
pub enum Request {
    Bar { chat: i64 },
    /// Имя и телефон, как они записаны сейчас.
    Look { user: i64 },
    Save(Card),
    Delete { user: i64 },
    /// Пожаловаться на спам и по желанию заблокировать.
    Spam { chat: i64, block: bool },
    /// Больше не предлагать.
    Hide { chat: i64 },
    /// Группы, где есть и он, и я.
    Common { user: i64 },
}

#[derive(Clone, Debug)]
pub enum Reply {
    Bar { chat: i64, bar: Bar },
    Look(Card),
    Saved { user: i64, name: String },
    Deleted { user: i64 },
    Reported { chat: i64, blocked: bool },
    Common { user: i64, list: Vec<crate::find::Found> },
    /// Окно с именем остаётся открытым и показывает, почему не вышло.
    Refused(String),
}

/// Можно ли сохранить: имя есть, а новому человеку нужен и телефон.
pub fn ready(card: &Card) -> bool {
    !card.first.trim().is_empty() && (card.user != 0 || card.phone.chars().filter(char::is_ascii_digit).count() >= 7)
}

/// «Анна Мария Петрова» → имя «Анна Мария», фамилия «Петрова»: так удобнее править известное одной строкой.
pub fn split(name: &str) -> (String, String) {
    let name = name.trim();
    match name.rsplit_once(' ') {
        Some((first, last)) => (first.trim().into(), last.into()),
        None => (name.into(), String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_contact_needs_a_phone() {
        let card = |user, first: &str, phone: &str| Card { user, first: first.into(), phone: phone.into(), ..Card::default() };
        assert!(ready(&card(5, "Анна", "")));
        assert!(!ready(&card(5, "  ", "")));
        assert!(!ready(&card(0, "Анна", "")));
        assert!(!ready(&card(0, "Анна", "+381")));
        assert!(ready(&card(0, "Анна", "+381 60 123-45-67")));
    }

    #[test]
    fn a_name_is_split_at_the_last_space() {
        assert_eq!(split(" Анна Мария Петрова "), ("Анна Мария".into(), "Петрова".into()));
        assert_eq!(split("Анна"), ("Анна".into(), String::new()));
    }
}
