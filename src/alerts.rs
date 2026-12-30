//! Уведомления: настройки этого компьютера (`alerts.json`) и то, о чём просят Telegram.
//! Настройки, общие с телефоном, хранит сам Telegram, их разбирает `notify.rs`.

use std::{
    path::{Path, PathBuf},
    sync::{OnceLock, RwLock},
};

use crate::notify::{Scope, Tone};

/// Угол экрана, где появляются окошки.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

impl Corner {
    pub fn left(self) -> bool {
        matches!(self, Self::TopLeft | Self::BottomLeft)
    }

    pub fn top(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopRight)
    }
}

/// Что видно в окошке.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Detail {
    #[default]
    NameAndText,
    Name,
    Nothing,
}

pub const MAX_COUNT: u8 = 5;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Alerts {
    /// Уведомления неоткрытых аккаунтов.
    pub other_accounts: bool,
    pub sound: bool,
    /// Громкость, от 0 до 100.
    pub volume: u8,
    pub detail: Detail,
    pub corner: Corner,
    /// Сколько окошек помещается на экране разом.
    pub count: u8,
    /// Номер экрана; 0 — основной.
    pub display: u8,
    /// Показывать поверх игр и презентаций на весь экран.
    pub over_fullscreen: bool,
    /// О закреплённых сообщениях.
    pub pinned: bool,
    /// Считать на значке сообщения, а не чаты.
    pub count_messages: bool,
    /// Считать на значке и чаты без звука.
    pub count_muted: bool,
    /// Считать чаты без звука и у папок.
    pub folders_muted: bool,
}

impl Default for Alerts {
    fn default() -> Self {
        Self {
            other_accounts: true,
            sound: true,
            volume: 100,
            detail: Detail::NameAndText,
            corner: Corner::BottomRight,
            count: 3,
            display: 0,
            over_fullscreen: false,
            pinned: true,
            count_messages: true,
            count_muted: false,
            folders_muted: true,
        }
    }
}

impl Alerts {
    /// Название, автор и текст, какими их покажет окошко.
    pub fn words(&self, title: String, sender: Option<String>, text: String) -> (String, Option<String>, String) {
        let new = || crate::lang::tr("Новое сообщение", "New message").to_string();
        match self.detail {
            Detail::NameAndText => (title, sender, text),
            Detail::Name => (title, sender, new()),
            Detail::Nothing => ("CielGram".into(), None, new()),
        }
    }
}

static CURRENT: RwLock<Option<Alerts>> = RwLock::new(None);
static FILE: OnceLock<PathBuf> = OnceLock::new();

pub fn load(dir: &Path) {
    let file = dir.join("alerts.json");
    let read = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if let Ok(mut current) = CURRENT.write() {
        *current = read;
    }
    let _ = FILE.set(file);
}

pub fn get() -> Alerts {
    CURRENT.read().ok().and_then(|c| c.clone()).unwrap_or_default()
}

pub fn change(edit: impl FnOnce(&mut Alerts)) {
    let mut now = get();
    edit(&mut now);
    now.volume = now.volume.min(100);
    now.count = now.count.clamp(1, MAX_COUNT);
    if let Some(file) = FILE.get() {
        if let Ok(bytes) = serde_json::to_vec_pretty(&now) {
            if let Some(parent) = file.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = crate::atomic::write(file, bytes);
        }
    }
    if let Ok(mut current) = CURRENT.write() {
        *current = Some(now);
    }
}

/// Чья настройка меняется.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Whose {
    Scope(Scope),
    Chat(i64),
    Topic(i64, i32),
}

/// Одна перемена. `None` — «как в общей настройке».
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// До какого времени без звука: 0 — со звуком.
    Until(Option<i32>),
    /// Показывать ли текст.
    Previews(Option<bool>),
    Tone(Option<Tone>),
    /// Убрать всё своё.
    Reset,
}

/// О чьих реакциях сообщать.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum From {
    Nobody,
    #[default]
    Contacts,
    Everybody,
}

/// Настройка реакций. Голоса в опросах здесь только хранятся, чтобы их не сбросить.
#[derive(Clone, Debug, PartialEq)]
pub struct Reactions {
    pub messages: From,
    pub stories: From,
    pub votes: From,
    pub tone: Tone,
    pub previews: bool,
}

/// Чат, у которого уведомления настроены отдельно.
#[derive(Clone, Debug, PartialEq)]
pub struct Exception {
    pub chat: i64,
    pub name: String,
    pub own: Own,
}

/// Своё у чата или темы; `None` — как в общей настройке.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Own {
    /// До какого времени без звука; 0 — со звуком.
    pub until: Option<i32>,
    pub previews: Option<bool>,
    pub tone: Option<Tone>,
}

/// Свой звук, загруженный в Telegram.
#[derive(Clone, Debug, PartialEq)]
pub struct Ringtone {
    pub id: i64,
    pub title: String,
}

#[derive(Clone, Debug)]
pub enum Request {
    Load,
    Exceptions(Scope),
    /// Что задано у чата или темы.
    Ask(Whose),
    Set(Whose, Change),
    /// Убрать все исключения этого вида.
    Forget(Scope, Vec<i64>),
    /// Вернуть все уведомления аккаунта к исходным.
    ResetAll,
    Reactions(Reactions),
    /// Сообщать, что контакт появился в Telegram.
    SignUp(bool),
    /// Принимать звонки на этом компьютере.
    Calls(bool),
    AddTone(PathBuf),
    RemoveTone(i64),
    /// Скачать звук, чтобы его проиграть.
    FetchTone(i64),
}

#[derive(Clone, Debug)]
pub enum Reply {
    /// Общие настройки поменялись: окно читает их из `tg::shared_alerts`.
    Changed,
    Exceptions(Scope, Vec<Exception>),
    Own(Whose, Own),
    Reactions(Reactions),
    SignUp(bool),
    Calls(bool),
    Tones(Vec<Ringtone>),
    /// Звук скачан.
    Tone(i64, PathBuf),
    Failed(String),
}

/// Отказы Telegram о звуках по-человечески.
pub fn explain(error: &str) -> String {
    use crate::lang::tr;
    let known = [
        ("RINGTONE_MIME_INVALID", tr("подходит только MP3 или OGG", "only MP3 or OGG will do")),
        ("RINGTONE_INVALID", tr("Telegram не принял этот файл как звук", "Telegram did not accept this file as a sound")),
        ("RINGTONE", tr("звук не подошёл: он должен быть коротким и лёгким", "this sound does not fit: it must be short and small")),
        ("FLOOD_WAIT", tr("Telegram просит подождать: слишком много запросов", "Telegram asks to wait: too many requests")),
    ];
    known.iter().find(|(code, _)| error.contains(code)).map_or_else(|| error.to_string(), |(_, text)| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_popup_shows_only_what_is_allowed() {
        let all = Alerts::default();
        let say = |a: &Alerts| a.words("Группа".into(), Some("Анна".into()), "секрет".into());
        assert_eq!(say(&all), ("Группа".into(), Some("Анна".into()), "секрет".into()));
        let name = say(&Alerts { detail: Detail::Name, ..all.clone() });
        assert!(name.0 == "Группа" && !name.2.contains("секрет"));
        let none = say(&Alerts { detail: Detail::Nothing, ..all });
        assert!(none.1.is_none() && !format!("{none:?}").contains("Группа"));
    }

    #[test]
    fn an_old_file_keeps_new_settings_at_their_defaults() {
        let read: Alerts = serde_json::from_str(r#"{"volume":40,"corner":"top_left"}"#).unwrap();
        assert_eq!(read, Alerts { volume: 40, corner: Corner::TopLeft, ..Default::default() });
        assert!(Corner::TopLeft.top() && Corner::TopLeft.left() && !Corner::default().top());
    }
}
