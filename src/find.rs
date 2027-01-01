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

/// Путь и параметры ссылки на Telegram без начала: `t.me/<…>`, `telegram.me`, `telegram.dog`, `<имя>.t.me`.
/// `None` — ссылка ведёт не туда.
pub fn telegram(url: &str) -> Option<String> {
    let scheme = |s: &str| url.get(..s.len()).filter(|p| p.eq_ignore_ascii_case(s)).map(|_| &url[s.len()..]);
    let rest = scheme("https://").or_else(|| scheme("http://")).unwrap_or(url);
    let rest = rest.split('#').next()?;
    let (host, tail) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let host = host.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    if matches!(host, "t.me" | "telegram.me" | "telegram.dog") {
        let tail = tail.trim_start_matches('/');
        // Люди пишут и `t.me/@имя`.
        return Some(tail.strip_prefix('@').or_else(|| tail.strip_prefix("%40")).unwrap_or(tail).to_string());
    }
    let name = host.strip_suffix(".t.me").filter(|n| good_name(n))?;
    Some(format!("{name}{tail}"))
}

/// Похоже на имя пользователя, группы или канала, а не на служебное слово ссылки.
pub fn good_name(name: &str) -> bool {
    let reserved = [
        "joinchat", "addstickers", "addemoji", "addlist", "addtheme", "addstyle", "share", "proxy", "socks", "setlanguage", "login", "invoice",
        "boost", "giftcode", "contact", "confirmphone", "nft", "auction", "call", "msg", "newbot",
    ];
    (3..=32).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !reserved.iter().any(|r| name.eq_ignore_ascii_case(r))
}

/// Имена параметров ссылки.
pub fn keys(query: &str) -> impl Iterator<Item = &str> {
    query.split('&').map(|p| p.split('=').next().unwrap_or_default())
}

/// Параметры, с которыми ссылка на бота просит не просто открыть переписку: добавить его в группу, начать игру.
pub const BOT_ASKS: [&str; 5] = ["startgroup", "startchannel", "startattach", "attach", "game"];

/// Имя и номер сообщения из открытой ссылки `t.me/<имя>` или `t.me/<имя>/<номер>`.
/// Приглашения, наборы стикеров и прокси сюда не относятся. История из `t.me/<имя>/s/<номер>`
/// и просмотр `t.me/s/<имя>` открывают сам чат.
pub fn public_link(url: &str) -> Option<(String, Option<i32>)> {
    let rest = telegram(url)?;
    let (path, query) = rest.split_once('?').unwrap_or((&rest, ""));
    if keys(query).any(|k| k == "start" || k == "startapp" || BOT_ASKS.contains(&k)) {
        return None;
    }
    let path = path.trim_end_matches('/');
    let parts: Vec<&str> = path.strip_prefix("s/").unwrap_or(path).split('/').collect();
    let (name, tail) = parts.split_first().filter(|(name, _)| good_name(name))?;
    let number = |n: &str| n.parse::<i32>().ok().filter(|n| *n > 0);
    let msg = match tail {
        [] => None,
        ["s", story] => {
            number(story)?;
            None
        }
        [msg] => Some(number(msg)?),
        // `t.me/<имя>/<тема>/<номер>`: тему найдём по самому сообщению.
        [topic, msg] => {
            number(topic)?;
            Some(number(msg)?)
        }
        _ => return None,
    };
    Some((name.to_string(), msg))
}

/// Номер телефона из `t.me/+381…`, вместе с плюсом.
pub fn phone_link(url: &str) -> Option<String> {
    let rest = telegram(url)?;
    let phone = rest.split('?').next()?.trim_end_matches('/');
    let digits = phone.strip_prefix('+')?;
    ((7..=15).contains(&digits.len()) && digits.chars().all(|c| c.is_ascii_digit())).then(|| phone.to_string())
}

/// Чат и сообщение из ссылки закрытого чата: `t.me/c/<номер>/<сообщение>` или `t.me/c/<номер>/<тема>/<сообщение>`.
pub fn private_link(url: &str) -> Option<(i64, i32)> {
    let rest = telegram(url)?;
    let rest = rest.strip_prefix("c/")?;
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
        "resolve" if get("phone").is_some() => format!("https://t.me/+{}", get("phone")?),
        "privatepost" => format!("https://t.me/c/{}/{}", get("channel")?, get("post")?),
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
        "addtheme" => format!("https://t.me/addtheme/{}", get("slug")?),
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
    /// Тема Telegram из `t.me/addtheme/…`.
    Theme(String),
}

pub fn invite_link(url: &str) -> Option<Invite> {
    let rest = telegram(url)?;
    let rest = rest.split('?').next()?.trim_end_matches('/');
    let token = |s: &str| !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if let Some(name) = rest.strip_prefix("addstickers/").or_else(|| rest.strip_prefix("addemoji/")) {
        return token(name).then(|| Invite::Stickers(name.to_string()));
    }
    if let Some(slug) = rest.strip_prefix("addtheme/") {
        return token(slug).then(|| Invite::Theme(slug.to_string()));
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
    use super::{Invite, invite_link, page, phone_link, private_link, public_link, query};

    #[test]
    fn invites() {
        assert_eq!(invite_link("https://t.me/+AbC_d-1"), Some(Invite::Chat("AbC_d-1".into())));
        assert_eq!(invite_link("t.me/joinchat/XyZ/"), Some(Invite::Chat("XyZ".into())));
        assert_eq!(invite_link("https://t.me/addtheme/DarkRiff"), Some(Invite::Theme("DarkRiff".into())));
        assert_eq!(invite_link("https://t.me/addstickers/cats_by_bot"), Some(Invite::Stickers("cats_by_bot".into())));
        assert_eq!(invite_link("https://telegram.dog/+AbC_d-1?utm=1"), Some(Invite::Chat("AbC_d-1".into())));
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
        for same in [
            "https://t.me/durov?boost", "https://www.t.me/durov/", "HTTPS://T.me/durov", "http://telegram.dog/durov", "https://durov.t.me",
            "https://t.me/@durov", "t.me/%40durov", "https://t.me/s/durov", "https://t.me/durov/s/15", "https://t.me/durov#top",
        ] {
            assert_eq!(public_link(same), Some(("durov".into(), None)), "{same}");
        }
        assert_eq!(public_link("https://t.me/durov/142?comment=7"), Some(("durov".into(), Some(142))));
        assert_eq!(public_link("https://durov.t.me/142"), Some(("durov".into(), Some(142))));
        for other in [
            "https://t.me/share/url?url=a", "https://t.me/ciel_bot?startgroup=1", "https://notat.me/durov", "https://t.me.evil.example/durov",
            "https://t.me/", "https://t.me", "https://t.me/+AbCdEf", "https://t.me/joinchat/AbCd", "https://t.me/addstickers/set", "https://t.me/proxy?server=a",
            "https://t.me/c/123/4", "https://t.me/durov/abc", "https://t.me/bot_name?start=1", "https://evil.example/t.me/durov",
        ] {
            assert_eq!(public_link(other), None, "{other}");
        }
    }

    #[test]
    fn phones() {
        assert_eq!(phone_link("https://t.me/+381601234567"), Some("+381601234567".into()));
        for other in ["https://t.me/+AbC_d-1", "https://t.me/+12", "https://t.me/381601234567", "https://x.example/+381601234567"] {
            assert_eq!(phone_link(other), None, "{other}");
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
        assert_eq!(web("tg://privatepost?channel=123&post=4"), Some("https://t.me/c/123/4".into()));
        assert_eq!(web("tg://resolve?phone=381601234567"), Some("https://t.me/+381601234567".into()));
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
