//! Секретные чаты: переписка, ключ от которой есть только у двух устройств.
//!
//! `crypt` — ключи и шифрование, `wire` — запись сообщений, `talk` — один чат со счётчиками и сроками.
//! Запросы к Telegram — `tg/secret.rs`, окно — `ui/secret.rs`.

use std::path::PathBuf;

use crate::{
    lang::tr,
    model::{Chat, Cmd, Voice},
};

pub use talk::Stage;

pub mod crypt;
pub mod talk;
pub mod wire;

/// Номера секретных чатов в общем списке: сюда не попадает ни один настоящий.
const BASE: i64 = -2_000_000_000_000;

pub fn chat_id(id: i32) -> i64 {
    BASE + i64::from(id)
}

pub fn is(chat: i64) -> bool {
    (BASE + i64::from(i32::MIN)..=BASE + i64::from(i32::MAX)).contains(&chat)
}

/// Что окно просит сделать с секретным чатом. Номер чата — из общего списка.
#[derive(Clone, Debug)]
pub enum Ask {
    Start { user: i64 },
    /// Согласиться на предложенный чат: он откроется на этом устройстве.
    Agree { chat: i64 },
    /// Закончить чат; `delete` — и убрать переписку.
    Close { chat: i64, delete: bool },
    Timer { chat: i64, seconds: i32 },
    Load { chat: i64 },
    Older { chat: i64, before: i32 },
    Around { chat: i64, id: i32 },
    Find { chat: i64, query: String },
    Text { chat: i64, text: String, reply: Option<i32>, plain: bool },
    Files { chat: i64, paths: Vec<PathBuf>, caption: String, reply: Option<i32> },
    Voice { chat: i64, voice: Voice, reply: Option<i32> },
    Delete { chat: i64, ids: Vec<i32> },
    Empty { chat: i64 },
    /// Сообщения до этого побывали на экране; `None` — все.
    Seen { chat: i64, up_to: Option<i32> },
    Opened { chat: i64, id: i32 },
    Fetch { chat: i64, id: i32, to: Option<PathBuf> },
    Typing { chat: i64 },
    Mute { chat: i64, on: bool },
    Pin { chat: i64, on: bool },
    /// Общие медиа для профиля.
    Counts { chat: i64 },
    Shared { chat: i64, tab: crate::shared::Tab, before: i32 },
}

/// Куда идёт команда окна.
pub enum Way {
    Secret(Ask),
    Usual(Cmd),
    /// Такого в секретных чатах нет. `true` — об этом просил человек, и ему стоит ответить.
    Nowhere(bool),
}

pub fn refusal() -> &'static str {
    tr("В секретных чатах этого нет", "Secret chats do not support this")
}

/// Окно шлёт одни и те же команды для любых чатов: здесь отделяются те, что для секретных.
pub fn divert(cmd: Cmd) -> Way {
    use Way::{Nowhere, Secret, Usual};
    let Some(chat) = cmd.chat().filter(|c| is(*c)) else {
        return if let Cmd::Secret(ask) = cmd { Secret(ask) } else { Usual(cmd) };
    };
    Secret(match cmd {
        Cmd::OpenChat(_) | Cmd::Unread { .. } => Ask::Load { chat },
        Cmd::LoadOlder { before_id, .. } => Ask::Older { chat, before: before_id },
        Cmd::Jump { id, .. } => Ask::Around { chat, id },
        Cmd::Search { query, .. } => Ask::Find { chat, query },
        Cmd::Send { text, reply_to, plain, .. } => Ask::Text { chat, text, reply: reply_to, plain },
        Cmd::SendFiles { paths, caption, reply_to, .. } => Ask::Files { chat, paths, caption, reply: reply_to },
        Cmd::SendVoice { voice, reply_to, .. } => Ask::Voice { chat, voice, reply: reply_to },
        Cmd::DeleteMany { ids, .. } => Ask::Delete { chat, ids },
        Cmd::ClearHistory { .. } => Ask::Empty { chat },
        Cmd::DeleteChat { .. } => Ask::Close { chat, delete: true },
        Cmd::ReadUpTo { max_id, .. } => Ask::Seen { chat, up_to: Some(max_id) },
        Cmd::ReadNow { max_id, .. } => Ask::Seen { chat, up_to: Some(max_id).filter(|id| *id > 0) },
        Cmd::MarkRead { .. } => Ask::Seen { chat, up_to: None },
        Cmd::ReadContents { id, .. } => Ask::Opened { chat, id },
        Cmd::Download { id, to, .. } => Ask::Fetch { chat, id, to },
        Cmd::Stream { id, .. } => Ask::Fetch { chat, id, to: None },
        Cmd::Typing { .. } => Ask::Typing { chat },
        Cmd::Mute { on, .. } => Ask::Mute { chat, on },
        Cmd::PinChat { on, .. } => Ask::Pin { chat, on },
        Cmd::Shared(crate::shared::Request::Counts { .. }) => Ask::Counts { chat },
        Cmd::Shared(crate::shared::Request::Page { tab, before, .. }) => Ask::Shared { chat, tab, before },
        cmd => {
            use crate::{inline::Request as Inline, schedule::Request as Later};
            return Nowhere(matches!(
                cmd,
                Cmd::Edit { .. }
                    | Cmd::React { .. }
                    | Cmd::Repeat { .. }
                    | Cmd::Forward { .. }
                    | Cmd::ForwardMany { .. }
                    | Cmd::Pin { .. }
                    | Cmd::KeepMedia { .. }
                    | Cmd::SendSticker { .. }
                    | Cmd::Translate { .. }
                    | Cmd::Card(_)
                    | Cmd::Inline(Inline::Send { .. })
                    | Cmd::Scheduled(Later::Text { .. } | Later::Files { .. })
            ));
        }
    })
}

/// Секретный чат для окна: строка списка и то, чего нет у обычных.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub chat: Chat,
    pub user: i64,
    pub stage: Stage,
    /// Чат предложили мы.
    pub mine: bool,
    /// Из чего рисуется картинка ключа.
    pub picture: Vec<u8>,
    pub ttl: i32,
}

/// Сроки, которые предлагает Telegram; 0 — не удалять.
pub const TIMERS: [i32; 13] = [0, 1, 2, 3, 5, 10, 15, 30, 60, 3600, 86_400, 604_800, 2_592_000];

/// «30 секунд», «1 час».
pub fn timer_name(seconds: i32) -> String {
    let (n, one, few, many, en) = match seconds {
        s if s <= 0 => return tr("Выключено", "Off").to_string(),
        s if s < 60 => (s, "секунда", "секунды", "секунд", "second"),
        s if s < 3600 => (s / 60, "минута", "минуты", "минут", "minute"),
        s if s < 86_400 => (s / 3600, "час", "часа", "часов", "hour"),
        s if s < 604_800 => (s / 86_400, "день", "дня", "дней", "day"),
        s if s < 2_592_000 => (s / 604_800, "неделя", "недели", "недель", "week"),
        s => (s / 2_592_000, "месяц", "месяца", "месяцев", "month"),
    };
    let ru = match (n % 10, n % 100) {
        (1, x) if x != 11 => one,
        (2..=4, x) if !(12..=14).contains(&x) => few,
        _ => many,
    };
    let plural = if n == 1 { "" } else { "s" };
    if crate::settings::english() { format!("{n} {en}{plural}") } else { format!("{n} {ru}") }
}

/// Картинка ключа: 12 на 12 клеток, по два бита на цвет, как у всех клиентов Telegram.
pub fn cells(picture: &[u8]) -> Vec<u8> {
    let bit = |n: usize| picture.get(n / 8).map_or(0, |b| b >> (n % 8) & 1);
    (0..144).map(|i| bit(i * 2) | bit(i * 2 + 1) << 1).collect()
}

/// Те же байты буквами: по ним ключ сверяют вслух.
pub fn letters(picture: &[u8]) -> String {
    let hex: Vec<String> = picture.iter().take(32).map(|b| format!("{b:02X}")).collect();
    hex.chunks(8).map(|row| row.chunks(4).map(|c| c.join(" ")).collect::<Vec<_>>().join("  ")).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_do_not_meet_real_chats() {
        for id in [i32::MIN, -1, 0, 1, i32::MAX] {
            assert!(is(chat_id(id)));
        }
        for real in [777_000, -5, -1_000_000_000_001, -1_999_000_000_000 + 5_000_000_000, 6_000_000_000] {
            assert!(!is(real));
        }
    }

    #[test]
    fn commands_find_their_way() {
        let chat = chat_id(5);
        assert!(matches!(divert(Cmd::OpenChat(chat)), Way::Secret(Ask::Load { chat: c }) if c == chat));
        assert!(matches!(divert(Cmd::OpenChat(5)), Way::Usual(Cmd::OpenChat(5))));
        assert!(matches!(divert(Cmd::Info { chat }), Way::Nowhere(false)));
        assert!(matches!(divert(Cmd::Qr), Way::Usual(Cmd::Qr)));
        assert!(matches!(divert(Cmd::Secret(Ask::Start { user: 1 })), Way::Secret(_)));
        assert!(matches!(divert(Cmd::Forward { from: chat, to: 1, id: 1 }), Way::Nowhere(true)));
        assert!(matches!(divert(Cmd::Forward { from: 1, to: chat, id: 1 }), Way::Nowhere(true)));
    }

    #[test]
    fn timers_have_names() {
        let names: Vec<String> = [0, 1, 3, 15, 60, 3600, 604_800].into_iter().map(timer_name).collect();
        assert_eq!(names, ["Выключено", "1 секунда", "3 секунды", "15 секунд", "1 минута", "1 час", "1 неделя"]);
    }

    #[test]
    fn a_key_picture_has_every_cell() {
        let cells = cells(&[0b1110_0100; 36]);
        assert_eq!((cells.len(), &cells[..4]), (144, &[0u8, 1, 2, 3][..]));
        assert_eq!(letters(&[0xab; 36]).lines().count(), 4);
    }
}
