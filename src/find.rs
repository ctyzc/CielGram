//! Поиск по всему Telegram и открытые ссылки `t.me`: чистые правила.

use crate::model::Chat;

/// Найденное в Telegram, чего может не быть в списке чатов.
#[derive(Clone, Debug)]
pub struct Found {
    pub chat: Chat,
    /// Канал или группа, где меня нет: вместо поля ввода кнопка «Вступить».
    pub outside: bool,
    /// Писать туда мне нельзя.
    pub readonly: bool,
}

/// С какой длины запрос уходит в Telegram: короче он почти всегда ничего не находит.
pub const MIN_QUERY: usize = 3;

/// Запрос из строки поиска: без пробелов по краям и без `@`. `None` — искать в Telegram нечего.
pub fn query(typed: &str) -> Option<String> {
    let q = typed.trim().trim_start_matches('@').to_lowercase();
    (q.chars().count() >= MIN_QUERY).then_some(q)
}

/// Имя и номер сообщения из открытой ссылки `t.me/<имя>` или `t.me/<имя>/<номер>`.
/// Приглашения, наборы стикеров, прокси и ссылки с параметрами сюда не относятся.
pub fn public_link(url: &str) -> Option<(String, Option<i32>)> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
    let rest = rest.strip_prefix("t.me/").or_else(|| rest.strip_prefix("telegram.me/"))?;
    let rest = rest.strip_suffix("?single").unwrap_or(rest).trim_end_matches('/');
    let mut parts = rest.split('/');
    let name = parts.next()?;
    let reserved = ["joinchat", "addstickers", "addemoji", "addlist", "addtheme", "share", "proxy", "socks", "setlanguage", "login", "invoice", "boost", "giftcode", "contact"];
    let good = name.len() >= 4
        && name.len() <= 32
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !reserved.iter().any(|r| name.eq_ignore_ascii_case(r));
    if !good {
        return None;
    }
    let msg = match parts.next() {
        None => None,
        Some(n) => Some(n.parse().ok().filter(|n| *n > 0)?),
    };
    // `t.me/<имя>/<тема>/<номер>`: тему найдём по самому сообщению.
    let msg = match parts.next() {
        None => msg,
        Some(n) => Some(n.parse().ok().filter(|n| *n > 0)?),
    };
    parts.next().is_none().then(|| (name.to_string(), msg))
}

/// Чат и сообщение из ссылки участника `t.me/c/<чат>/<номер>` или `t.me/c/<чат>/<тема>/<номер>`.
pub fn member_link(url: &str) -> Option<(i64, i32)> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
    let rest = rest.strip_prefix("t.me/c/").or_else(|| rest.strip_prefix("telegram.me/c/"))?;
    let rest = rest.strip_suffix("?single").unwrap_or(rest).trim_end_matches('/');
    let numbers: Vec<i64> = rest.split('/').map(|n| n.parse().ok().filter(|n| *n > 0)).collect::<Option<_>>()?;
    let (chat, msg) = match numbers[..] {
        [chat, msg] | [chat, _, msg] => (chat, msg),
        _ => return None,
    };
    Some((-1_000_000_000_000 - chat, msg.try_into().ok()?))
}

/// Ссылка, по которой сначала спрашивают согласия.
#[derive(Clone, Debug, PartialEq)]
pub enum Invite {
    /// Приглашение в группу или канал: хеш из `t.me/+…` и `t.me/joinchat/…`.
    Chat(String),
    /// Набор стикеров или эмодзи из `t.me/addstickers/…`.
    Stickers(String),
}

pub fn invite_link(url: &str) -> Option<Invite> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
    let rest = rest.strip_prefix("t.me/").or_else(|| rest.strip_prefix("telegram.me/"))?;
    let rest = rest.trim_end_matches('/');
    let token = |s: &str| !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if let Some(name) = rest.strip_prefix("addstickers/").or_else(|| rest.strip_prefix("addemoji/")) {
        return token(name).then(|| Invite::Stickers(name.to_string()));
    }
    let hash = rest.strip_prefix('+').or_else(|| rest.strip_prefix("joinchat/"))?;
    // `t.me/+381…` из одних цифр — это номер телефона, а не приглашение.
    (token(hash) && !hash.chars().all(|c| c.is_ascii_digit())).then(|| Invite::Chat(hash.to_string()))
}

/// Что спросить по такой ссылке.
#[derive(Clone, Debug)]
pub struct Preview {
    pub link: Invite,
    pub title: String,
    /// Участников или стикеров.
    pub count: i32,
    /// Для приглашения: это канал.
    pub channel: bool,
}

#[cfg(test)]
mod tests {
    use super::{Invite, invite_link, member_link, public_link, query};

    #[test]
    fn invites() {
        assert_eq!(invite_link("https://t.me/+AbC_d-1"), Some(Invite::Chat("AbC_d-1".into())));
        assert_eq!(invite_link("t.me/joinchat/XyZ/"), Some(Invite::Chat("XyZ".into())));
        assert_eq!(invite_link("https://t.me/addstickers/cats_by_bot"), Some(Invite::Stickers("cats_by_bot".into())));
        for other in ["https://t.me/+381601234567", "https://t.me/durov", "https://t.me/+", "https://t.me/addstickers/a/b", "https://x.example/+abc"] {
            assert_eq!(invite_link(other), None, "{other}");
        }
    }

    #[test]
    fn links() {
        assert_eq!(public_link("https://t.me/durov"), Some(("durov".into(), None)));
        assert_eq!(public_link("t.me/durov/142?single"), Some(("durov".into(), Some(142))));
        assert_eq!(public_link("https://t.me/ciel_group/100/142"), Some(("ciel_group".into(), Some(142))), "сообщение в теме");
        assert_eq!(public_link("https://t.me/ciel_group/100/abc"), None);
        assert_eq!(member_link("https://t.me/c/123/4"), Some((-1_000_000_000_123, 4)));
        assert_eq!(member_link("t.me/c/123/100/142?single"), Some((-1_000_000_000_123, 142)));
        for other in ["https://t.me/c/123", "https://t.me/c/abc/4", "https://t.me/c/1/2/3/4", "https://t.me/durov/4"] {
            assert_eq!(member_link(other), None, "{other}");
        }
        for other in [
            "https://t.me/+AbCdEf", "https://t.me/joinchat/AbCd", "https://t.me/addstickers/set", "https://t.me/proxy?server=a",
            "https://t.me/c/123/4", "https://t.me/durov/abc", "https://t.me/bot_name?start=1", "https://evil.example/t.me/durov",
        ] {
            assert_eq!(public_link(other), None, "{other}");
        }
    }

    #[test]
    fn queries() {
        assert_eq!(query("  @Durov "), Some("durov".into()));
        assert_eq!(query("аня"), Some("аня".into()));
        assert_eq!(query("ab"), None);
    }
}
