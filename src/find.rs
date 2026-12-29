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

/// Чат и сообщение из ссылки закрытого чата: `t.me/c/<номер>/<сообщение>` или `t.me/c/<номер>/<тема>/<сообщение>`.
pub fn private_link(url: &str) -> Option<(i64, i32)> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
    let rest = rest.strip_prefix("t.me/c/").or_else(|| rest.strip_prefix("telegram.me/c/"))?;
    let rest = rest.split('?').next()?.trim_end_matches('/');
    let numbers = rest.split('/').map(|n| n.parse::<i64>().ok().filter(|n| *n > 0)).collect::<Option<Vec<_>>>()?;
    let (channel, msg) = match numbers[..] {
        [channel, msg] | [channel, _, msg] => (channel, msg),
        _ => return None,
    };
    Some((-1_000_000_000_000i64.checked_add(channel)?, i32::try_from(msg).ok()?))
}

/// Адрес страницы: Telegram присылает и ссылки без `https://` («example.com/a»). `None` — это не страница.
pub fn page(url: &str) -> Option<String> {
    if crate::bots::web_link(url) {
        return Some(url.to_string());
    }
    let host = url.split(['/', '?', '#']).next()?;
    let (name, port) = host.split_once(':').unwrap_or((host, "0"));
    let good = name.contains('.')
        && !name.starts_with('.')
        && !name.ends_with('.')
        && name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '.')
        && port.parse::<u16>().is_ok();
    good.then(|| format!("https://{url}"))
}

/// Внутренняя ссылка `tg://…` в виде обычной `https://t.me/…`. `None` — такие мы не открываем.
pub fn web(url: &str) -> Option<String> {
    let (what, query) = url.strip_prefix("tg://")?.split_once('?')?;
    let word = |s: &&str| !s.is_empty() && s.len() <= 512 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let get = |key: &str| query.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| *k == key).map(|(_, v)| v).filter(word);
    Some(match what.trim_end_matches('/') {
        "resolve" => {
            let name = get("domain")?;
            let base = format!("https://t.me/{name}");
            public_link(&base)?;
            if let Some(app) = get("appname") {
                let start = get("startapp").map(|s| format!("?startapp={s}")).unwrap_or_default();
                format!("{base}/{app}{start}")
            } else if let Some(post) = get("post") {
                format!("{base}/{post}")
            } else if let Some(start) = get("start") {
                format!("{base}?start={start}")
            } else if let Some(start) = get("startapp") {
                format!("{base}?startapp={start}")
            } else {
                base
            }
        }
        "join" => format!("https://t.me/+{}", get("invite")?),
        "addstickers" => format!("https://t.me/addstickers/{}", get("set")?),
        "addemoji" => format!("https://t.me/addemoji/{}", get("set")?),
        _ => return None,
    })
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
    use super::{Invite, invite_link, page, private_link, public_link, query};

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
        for other in [
            "https://t.me/+AbCdEf", "https://t.me/joinchat/AbCd", "https://t.me/addstickers/set", "https://t.me/proxy?server=a",
            "https://t.me/c/123/4", "https://t.me/durov/abc", "https://t.me/bot_name?start=1", "https://evil.example/t.me/durov",
        ] {
            assert_eq!(public_link(other), None, "{other}");
        }
    }

    #[test]
    fn private_links() {
        assert_eq!(private_link("https://t.me/c/123/4"), Some((-1_000_000_000_123, 4)));
        assert_eq!(private_link("t.me/c/123/7/45?single"), Some((-1_000_000_000_123, 45)));
        for other in ["https://t.me/c/123", "https://t.me/c/a/4", "https://t.me/durov/4", "https://t.me/c/1/2/3/4"] {
            assert_eq!(private_link(other), None, "{other}");
        }
    }

    #[test]
    fn pages() {
        assert_eq!(page("example.com/a?b=1"), Some("https://example.com/a?b=1".into()));
        assert_eq!(page("t.me/durov"), Some("https://t.me/durov".into()));
        assert_eq!(page("пример.рф:8080"), Some("https://пример.рф:8080".into()));
        assert_eq!(page("http://a.b"), Some("http://a.b".into()));
        for other in ["javascript:alert(1.2)", "file:///c:/x.exe", "a@b.com", "mailto:a@b.com", "просто", "C:\\x.exe"] {
            assert_eq!(page(other), None, "{other}");
        }
    }

    #[test]
    fn inner_links_become_web_ones() {
        let web = |s: &str| super::web(s);
        assert_eq!(web("tg://resolve?domain=durov&post=12"), Some("https://t.me/durov/12".into()));
        assert_eq!(web("tg://resolve?domain=ciel_bot&start=a-1"), Some("https://t.me/ciel_bot?start=a-1".into()));
        assert_eq!(web("tg://join?invite=AbC"), Some("https://t.me/+AbC".into()));
        for other in ["tg://resolve?domain=x", "tg://resolve?domain=a/../b", "tg://login?token=1", "https://t.me/durov"] {
            assert_eq!(web(other), None, "{other}");
        }
    }

    #[test]
    fn queries() {
        assert_eq!(query("  @Durov "), Some("durov".into()));
        assert_eq!(query("аня"), Some("аня".into()));
        assert_eq!(query("ab"), None);
    }
}
