//! Настройки по образцу Telegram Desktop, которые живут на этом компьютере: запуск, загрузки,
//! поле ввода, движение. Лежат внутри `cielgram.json`, поле `options`.

use std::path::{Path, PathBuf};

use crate::extras;

/// Где лежит переписка: от этого зависит автозагрузка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Private,
    Group,
    Channel,
}

/// Что скачивается само в чатах одного вида.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Auto {
    pub private: bool,
    pub groups: bool,
    pub channels: bool,
}

impl Default for Auto {
    fn default() -> Self {
        Self { private: true, groups: true, channels: true }
    }
}

impl Auto {
    pub fn on(self, place: Place) -> bool {
        match place {
            Place::Private => self.private,
            Place::Group => self.groups,
            Place::Channel => self.channels,
        }
    }

    /// «Везде», «Нигде» или где именно.
    pub fn summary(self) -> String {
        use crate::lang::tr;
        let named = [
            (self.private, tr("личные", "private")),
            (self.groups, tr("группы", "groups")),
            (self.channels, tr("каналы", "channels")),
        ];
        match named.iter().filter(|n| n.0).count() {
            3 => tr("Везде", "Everywhere").into(),
            0 => tr("Нигде", "Nowhere").into(),
            _ => named.iter().filter(|n| n.0).map(|n| n.1).collect::<Vec<_>>().join(", "),
        }
    }
}

/// Размер кэша на выбор, МБ; 0 — сколько угодно.
pub const CACHE_MB: [u32; 5] = [256, 512, 2048, 5120, 0];
/// Сколько дней хранить; 0 — всегда.
pub const CACHE_DAYS: [u16; 5] = [2, 7, 30, 90, 0];
/// До какого размера GIF скачиваются сами, МБ.
pub const GIF_MB: [u32; 4] = [2, 4, 10, 30];

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Options {
    /// Запуск вместе с Windows — сразу в трей.
    pub start_hidden: bool,
    pub tray_icon: bool,
    /// Имя чата и число непрочитанных в заголовке окна на панели задач.
    pub title_chat: bool,
    pub title_count: bool,

    /// Куда сохранять; пусто — «Загрузки».
    pub folder: String,
    pub ask_folder: bool,
    pub photos: Auto,
    pub gifs: Auto,
    pub gif_mb: u32,
    pub cache_mb: u32,
    pub cache_days: u16,

    /// Отправка по Ctrl+Enter, а Enter переносит строку.
    pub ctrl_enter: bool,
    /// `:)` сразу становится эмодзи.
    pub smileys: bool,
    /// Подсказки эмодзи после двоеточия.
    pub emoji_hints: bool,
    /// Стикеры к набранному эмодзи.
    pub sticker_hints: bool,
    pub big_emoji: bool,
    /// Эмодзи для двойного щелчка; пусто — 👍.
    pub reaction: String,

    pub animations: bool,
    pub play_stickers: bool,
    pub play_emoji: bool,
    pub play_gifs: bool,

    /// Минут без дела до блокировки; 0 — только вручную.
    pub lock_after: u16,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            start_hidden: true,
            tray_icon: true,
            title_chat: false,
            title_count: false,
            folder: String::new(),
            ask_folder: false,
            photos: Auto::default(),
            gifs: Auto::default(),
            gif_mb: 4,
            cache_mb: 512,
            cache_days: 2,
            ctrl_enter: false,
            smileys: true,
            emoji_hints: true,
            sticker_hints: true,
            big_emoji: true,
            reaction: String::new(),
            animations: true,
            play_stickers: true,
            play_emoji: true,
            play_gifs: true,
            lock_after: 60,
        }
    }
}

/// Обычные «Загрузки» человека.
fn usual_downloads() -> PathBuf {
    std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Downloads")).unwrap_or_else(|| PathBuf::from("."))
}

/// Папка для сохранения. Выбранная, но пропавшая (вынули диск) — снова «Загрузки».
pub fn downloads() -> PathBuf {
    let chosen = PathBuf::from(extras::option(|o| o.folder.clone()));
    if chosen.is_absolute() && chosen.is_dir() { chosen } else { usual_downloads() }
}

/// Свободное имя в папке: ничего не перезаписываем.
pub fn free_path(dir: &Path, name: &str) -> PathBuf {
    let name = Path::new(name);
    let stem = name.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = name.extension().and_then(|s| s.to_str()).unwrap_or("bin");
    let mut path = dir.join(name);
    let mut n = 1;
    while path.exists() {
        path = dir.join(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    path
}

pub fn quick_reaction() -> String {
    let own = extras::option(|o| o.reaction.clone());
    if own.is_empty() { "👍".into() } else { own }
}

/// Смайлики, которые становятся эмодзи. Длинные раньше коротких.
const SMILEYS: [(&str, &str); 26] = [
    (">:(", "😠"),
    (":'(", "😢"),
    (":-)", "🙂"),
    (":-(", "🙁"),
    (":-D", "😀"),
    (":-P", "😛"),
    (":-O", "😮"),
    (":-*", "😘"),
    (";-)", "😉"),
    ("8-)", "😎"),
    ("O:)", "😇"),
    ("</3", "💔"),
    (":-/", "😕"),
    (":-|", "😐"),
    (":)", "🙂"),
    (":(", "🙁"),
    (":D", "😀"),
    (":P", "😛"),
    (":p", "😛"),
    (":O", "😮"),
    (":*", "😘"),
    (";)", "😉"),
    ("xD", "😆"),
    ("XD", "😆"),
    ("<3", "❤️"),
    (":|", "😐"),
];

/// Только что набранный пробел или перенос после смайлика: какой кусок на что заменить.
/// Смайлик должен стоять отдельным словом, иначе портились бы ссылки и код.
pub fn smiley_before(text: &str, cursor: usize) -> Option<(std::ops::Range<usize>, &'static str)> {
    let head = text.get(..cursor)?;
    let end = head.len() - head.chars().next_back().filter(|c| *c == ' ' || *c == '\n')?.len_utf8();
    let head = &head[..end];
    // Внутри строчки кода ничего не меняем.
    if head.matches('`').count() % 2 == 1 {
        return None;
    }
    let (smile, emoji) = SMILEYS.iter().find(|(s, _)| head.ends_with(s))?;
    let start = end - smile.len();
    let alone = head[..start].chars().next_back().is_none_or(char::is_whitespace);
    alone.then_some((start..end, *emoji))
}

/// Заголовок окна для панели задач. `chat` — открытый чат.
pub fn title(chat: Option<&str>, unread: usize) -> String {
    let (with_chat, with_count) = extras::option(|o| (o.title_chat, o.title_count));
    compose_title(chat.filter(|_| with_chat), if with_count { unread } else { 0 })
}

fn compose_title(chat: Option<&str>, unread: usize) -> String {
    let mut out = String::new();
    if unread > 0 {
        out = format!("({unread}) ");
    }
    if let Some(chat) = chat.filter(|c| !c.is_empty()) {
        out.push_str(&chat.chars().filter(|c| !c.is_control()).take(60).collect::<String>());
        out.push_str(" – ");
    }
    out.push_str("CielGram");
    out
}

/// Сколько места занимает кэш вложений, по видам.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub photos: u64,
    pub videos: u64,
    pub stickers: u64,
    pub voices: u64,
    pub other: u64,
}

impl Usage {
    pub fn total(self) -> u64 {
        self.photos + self.videos + self.stickers + self.voices + self.other
    }

    fn slot(&mut self, name: &str) -> &mut u64 {
        let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
        match ext {
            "jpg" | "jpeg" | "png" | "bmp" | "gif" => &mut self.photos,
            "mp4" | "mov" | "mkv" | "avi" | "part" | "head" => &mut self.videos,
            "webp" | "tgs" | "webm" => &mut self.stickers,
            "ogg" | "mp3" | "m4a" | "flac" | "wav" => &mut self.voices,
            _ => &mut self.other,
        }
    }
}

fn files(dir: &Path) -> impl Iterator<Item = (PathBuf, u64)> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|f| {
        let meta = f.metadata().ok()?;
        meta.is_file().then(|| (f.path(), meta.len()))
    })
}

pub fn usage(dir: &Path) -> Usage {
    let mut out = Usage::default();
    for (path, len) in files(dir) {
        *out.slot(&path.file_name().unwrap_or_default().to_string_lossy()) += len;
    }
    out
}

/// Стирает кэш вложений. То, что занято прямо сейчас, Windows удалить не даст, и это правильно.
pub fn clear_cache(dir: &Path) {
    for (path, _) in files(dir) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_files_load() {
        assert_eq!(serde_json::from_str::<Options>("{}").unwrap(), Options::default());
        let o: Options = serde_json::from_str(r#"{"photos":{"groups":false}}"#).unwrap();
        assert!(o.photos.on(Place::Private) && !o.photos.on(Place::Group) && o.photos.on(Place::Channel));
    }

    #[test]
    fn a_smiley_changes_only_as_a_separate_word() {
        let change = |text: &str| smiley_before(text, text.len()).map(|(r, e)| (r.start, r.end, e));
        assert_eq!(change("привет :) "), Some((13, 15, "🙂")));
        assert_eq!(change(":-) "), Some((0, 3, "🙂")));
        assert_eq!(change("<3\n"), Some((0, 2, "❤️")));
        for same in ["привет :)", "http://a:D ", "f(x:) ", "`:) ", "", " ", "раз:( "] {
            assert_eq!(change(same), None, "{same}");
        }
        assert_eq!(smiley_before("ё", 1), None);
    }

    #[test]
    fn titles() {
        assert_eq!(compose_title(None, 0), "CielGram");
        assert_eq!(compose_title(Some("Анна"), 3), "(3) Анна – CielGram");
        assert_eq!(compose_title(Some(""), 0), "CielGram");
    }

    #[test]
    fn saved_files_never_overwrite() {
        let dir = std::env::temp_dir().join(format!("ciel-test-free-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "1").unwrap();
        std::fs::write(dir.join("a (1).txt"), "1").unwrap();
        assert_eq!(free_path(&dir, "a.txt"), dir.join("a (2).txt"));
        assert_eq!(free_path(&dir, "b.txt"), dir.join("b.txt"));
        std::fs::write(dir.join("1_2.webp"), "12345").unwrap();
        let used = usage(&dir);
        assert_eq!((used.stickers, used.other, used.total()), (5, 2, 7));
        clear_cache(&dir);
        assert_eq!(usage(&dir).total(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
