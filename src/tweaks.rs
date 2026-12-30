//! Настройки вида и поведения по образцу AyuGram. Лежат внутри `cielgram.json`, поле `tweaks`.

/// Кто переводит сообщения.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Translator {
    #[default]
    Telegram,
    Google,
    Yandex,
}

/// Какой номер показывать в профиле.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerId {
    Hide,
    /// Как в самом Telegram: у каналов и групп без знака.
    Telegram,
    /// Как у ботов: группы с минусом, каналы с `-100`.
    Bot,
}

/// Кнопка внизу канала.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelButton {
    Hide,
    Mute,
    /// Обсуждение, а у канала без него — звук.
    Discuss,
}

/// Виден ли пункт меню.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shown {
    #[default]
    Hidden,
    Always,
    /// Только с зажатым Ctrl или Shift.
    Extended,
}

impl Shown {
    pub fn visible(self, extended: bool) -> bool {
        self == Self::Always || (self == Self::Extended && extended)
    }
}

/// Необязательные пункты меню сообщения.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct MessageMenu {
    pub reactions: Shown,
    /// Кто прочитал и когда.
    pub views: Shown,
    pub hide: Shown,
    pub sender: Shown,
    pub details: Shown,
    pub repeat: Shown,
    pub filter: Shown,
}

impl Default for MessageMenu {
    fn default() -> Self {
        Self {
            reactions: Shown::Always,
            views: Shown::Always,
            hide: Shown::Hidden,
            sender: Shown::Extended,
            details: Shown::Extended,
            repeat: Shown::Hidden,
            filter: Shown::Always,
        }
    }
}

/// Пункты меню над списком чатов.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct QuickMenu {
    pub profile: bool,
    pub group: bool,
    pub channel: bool,
    pub contacts: bool,
    pub calls: bool,
    pub saved: bool,
    pub read_local: bool,
    pub read_server: bool,
    pub ghost: bool,
    pub streamer: bool,
}

impl Default for QuickMenu {
    fn default() -> Self {
        Self { profile: true, group: true, channel: true, contacts: true, calls: true, saved: true, read_local: false, read_server: true, ghost: true, streamer: false }
    }
}

/// Кнопки поля ввода и окошки по наведению.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct FieldButtons {
    pub attach: bool,
    pub commands: bool,
    pub emoji: bool,
    pub voice: bool,
    pub attach_hover: bool,
    pub emoji_hover: bool,
}

impl Default for FieldButtons {
    fn default() -> Self {
        Self { attach: true, commands: true, emoji: true, voice: true, attach_hover: false, emoji_hover: false }
    }
}

/// Что попадает на снимок сообщений.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Shot {
    pub background: bool,
    pub date: bool,
    pub reactions: bool,
    pub colorful_replies: bool,
    pub spoilers: bool,
}

impl Default for Shot {
    fn default() -> Self {
        Self { background: true, date: false, reactions: false, colorful_replies: true, spoilers: false }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Tweaks {
    pub translator: Translator,
    /// Не спрашивать перед ссылкой, чей адрес отличается от подписи.
    pub open_links_at_once: bool,
    /// Убирать из имён и текстов нагромождения знаков и переключатели направления.
    pub no_zalgo: bool,
    /// Подменять адрес на зеркало, у которого работает предпросмотр.
    pub better_previews: bool,
    pub ask_sticker: bool,
    pub ask_gif: bool,
    pub ask_voice: bool,
    /// `None` — выбор не сделан: действует прежний переключатель «ID в профиле».
    pub peer_id: Option<PeerId>,
    pub web_android: bool,
    pub web_tall: bool,
    pub web_wide: bool,

    /// Номер значка программы, см. `appicon`.
    pub app_icon: u8,
    pub hide_badge: bool,
    /// Скругление аватарок 0–23: 23 — круг. `None` — прежний выбор формы.
    pub avatar_radius: Option<u8>,
    /// Группам с темами — то же скругление, что и остальным.
    pub same_radius: bool,
    pub material_switch: bool,
    /// Моноширинный шрифт кода; пусто — Consolas.
    pub mono_font: String,
    pub hide_folder_counters: bool,
    pub hide_all_chats: bool,
    pub tray_ghost: bool,
    pub tray_streamer: bool,
    pub quick: QuickMenu,

    pub no_reactions_channels: bool,
    pub no_reactions_groups: bool,
    pub no_reactions_private: bool,
    pub channel_button: ChannelButton,
    pub admin_shortcuts: bool,
    pub message_shot: bool,
    pub shot: Shot,
    /// Значки вместо слов «удалено» и «изменено».
    pub mark_icons: bool,
    pub deleted_mark: String,
    pub edited_mark: String,
    pub show_forwards: bool,
    pub hide_share: bool,
    pub plain_replies: bool,
    /// Ширина сообщений в сотых: 100–400.
    pub wide: u16,
    pub menu: MessageMenu,
    pub field: FieldButtons,

    /// Хранить удалённое и правки в переписках с ботами.
    pub keep_bots: bool,
}

impl Default for Tweaks {
    fn default() -> Self {
        Self {
            translator: Translator::Telegram,
            open_links_at_once: false,
            no_zalgo: true,
            better_previews: false,
            ask_sticker: false,
            ask_gif: false,
            ask_voice: false,
            peer_id: None,
            web_android: false,
            web_tall: false,
            web_wide: false,
            app_icon: 0,
            hide_badge: false,
            avatar_radius: None,
            same_radius: false,
            material_switch: false,
            mono_font: String::new(),
            hide_folder_counters: false,
            hide_all_chats: false,
            tray_ghost: true,
            tray_streamer: false,
            quick: QuickMenu::default(),
            no_reactions_channels: false,
            no_reactions_groups: false,
            no_reactions_private: false,
            channel_button: ChannelButton::Discuss,
            admin_shortcuts: true,
            message_shot: true,
            shot: Shot::default(),
            mark_icons: false,
            deleted_mark: String::new(),
            edited_mark: String::new(),
            show_forwards: false,
            hide_share: false,
            plain_replies: false,
            wide: 100,
            menu: MessageMenu::default(),
            field: FieldButtons::default(),
            keep_bots: false,
        }
    }
}

pub const MAX_AVATAR: u8 = 23;
pub const MAX_BUBBLE: u8 = 22;
pub const MAX_WIDE: u16 = 400;

/// Скругление аватарки: 23 — круг, доли считаются от картинки 46 точек, как в AyuGram.
pub fn avatar_radius(points: u8, size: f32) -> f32 {
    size * f32::from(points.min(MAX_AVATAR)) / f32::from(2 * MAX_AVATAR)
}

/// Замены адресов, у которых в Telegram нет предпросмотра.
const MIRRORS: [(&str, &str, bool); 7] = [
    ("twitter.com", "fixupx.com", false),
    ("x.com", "fixupx.com", false),
    ("tiktok.com", "kktiktok.com", true),
    ("reddit.com", "vxreddit.com", false),
    ("instagram.com", "kkclip.com", false),
    ("pixiv.net", "phixiv.net", false),
    ("vm.tiktok.com", "vm.kktiktok.com", false),
];

/// Меняет в тексте адреса известных сайтов на зеркала. Остальное не трогает.
pub fn better_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("http") {
        let (before, tail) = rest.split_at(at);
        out.push_str(before);
        // Посреди слова это не адрес.
        let glued = out.chars().next_back().is_some_and(char::is_alphanumeric);
        let scheme = ["https://", "http://"].into_iter().find(|s| tail.starts_with(s)).filter(|_| !glued);
        let Some(scheme) = scheme else {
            out.push_str("http");
            rest = &tail[4..];
            continue;
        };
        out.push_str(scheme);
        let tail = &tail[scheme.len()..];
        let end = tail.find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-')).unwrap_or(tail.len());
        let (host, after) = tail.split_at(end);
        // Без пути это ссылка на сам сайт, а не на пост: зеркалу показывать нечего.
        let post = after.strip_prefix('/').is_some_and(|p| p.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '@' || c == '_'));
        out.push_str(&if post { mirror(host) } else { host.to_string() });
        rest = after;
    }
    out.push_str(rest);
    out
}

fn mirror(host: &str) -> String {
    let low = host.to_ascii_lowercase();
    let bare = low.strip_prefix("www.").unwrap_or(&low);
    for (from, to, deep) in MIRRORS {
        if bare == from {
            return to.to_string();
        }
        // `vt.tiktok.com` → `vt.kktiktok.com`.
        if deep && let Some(sub) = bare.strip_suffix(from).filter(|s| s.ends_with('.')) {
            return format!("{sub}{to}");
        }
    }
    host.to_string()
}

fn is_mark(c: char) -> bool {
    matches!(c as u32, 0x300..=0x36F | 0x483..=0x489 | 0x591..=0x5BD | 0x610..=0x61A | 0x64B..=0x65F | 0xE31 | 0xE34..=0xE3A | 0xE47..=0xE4E | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

fn is_turn(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}')
}

/// Убирает нагромождения знаков над буквами и невидимые переключатели направления.
/// Длина в байтах не меняется, поэтому оформление остаётся на своих местах.
/// `None` — чистить нечего.
pub fn clean(text: &str) -> Option<String> {
    if text.is_ascii() || !text.chars().any(|c| is_mark(c) || is_turn(c)) {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let mut changed = false;
    // Невидимые знаки той же длины: трёх- и двухбайтные.
    let blank = |out: &mut String, bytes: usize| {
        let mut left = bytes;
        while left >= 3 && left != 4 {
            out.push('\u{2060}');
            left -= 3;
        }
        while left >= 2 {
            out.push('\u{34F}');
            left -= 2;
        }
    };
    let mut run = String::new();
    let mut marks = 0;
    let flush = |out: &mut String, run: &mut String, marks: &mut usize, changed: &mut bool| {
        // Одна-две черты над буквой бывают в обычных языках, три и больше — нет.
        if *marks >= 3 {
            blank(out, run.len());
            *changed = true;
        } else {
            out.push_str(run);
        }
        run.clear();
        *marks = 0;
    };
    for c in text.chars() {
        if is_mark(c) {
            run.push(c);
            marks += 1;
            continue;
        }
        flush(&mut out, &mut run, &mut marks, &mut changed);
        if is_turn(c) {
            blank(&mut out, c.len_utf8());
            changed = true;
        } else {
            out.push(c);
        }
    }
    flush(&mut out, &mut run, &mut marks, &mut changed);
    changed.then_some(out)
}

/// Номер чата в выбранном виде; `None` — не показывать. `chat` — в виде ботов.
pub fn shown_id(kind: PeerId, chat: i64) -> Option<String> {
    match kind {
        PeerId::Hide => None,
        PeerId::Bot => Some(chat.to_string()),
        PeerId::Telegram => Some(
            match chat {
                c if c <= -1_000_000_000_000 => -c - 1_000_000_000_000,
                c => c.abs(),
            }
            .to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_files_load_and_every_field_has_a_default() {
        assert_eq!(serde_json::from_str::<Tweaks>("{}").unwrap(), Tweaks::default());
        let t: Tweaks = serde_json::from_str(r#"{"menu":{"hide":"always"},"wide":150}"#).unwrap();
        assert_eq!((t.menu.hide, t.menu.sender, t.wide), (Shown::Always, Shown::Extended, 150));
    }

    #[test]
    fn extended_items_need_a_held_key() {
        assert!(Shown::Always.visible(false) && !Shown::Extended.visible(false) && Shown::Extended.visible(true) && !Shown::Hidden.visible(true));
    }

    #[test]
    fn only_posts_of_known_sites_change() {
        let same = ["https://example.com/a", "http", "xhttps://x.com/a", "https://x.com", "https://x.com/", "https://notx.com/a", "https://x.com.evil.org/a"];
        for text in same {
            assert_eq!(better_links(text), text);
        }
        assert_eq!(better_links("вот https://x.com/a/status/1 и https://www.reddit.com/r/b"), "вот https://fixupx.com/a/status/1 и https://vxreddit.com/r/b");
        assert_eq!(better_links("https://vt.tiktok.com/Z1/"), "https://vt.kktiktok.com/Z1/");
        assert_eq!(better_links("https://www.tiktok.com/@a/video/1"), "https://kktiktok.com/@a/video/1");
    }

    #[test]
    fn piled_up_marks_go_and_the_length_stays() {
        for plain in ["обычный текст", "café", "e\u{301}", "й ё", "สวัสดี"] {
            assert_eq!(clean(plain), None, "{plain}");
        }
        for bad in ["z\u{301}\u{302}\u{303}\u{304}a", "a\u{202E}b", "x\u{20D0}\u{20D1}\u{20D2}\u{301}y", "\u{61C}q", "a\u{301}\u{302}\u{20D0}b"] {
            let good = clean(bad).unwrap();
            assert_eq!(good.len(), bad.len(), "{bad:?}");
            assert!(!good.chars().any(is_turn));
            assert_eq!(good.chars().filter(|c| c.is_ascii_alphabetic()).count(), bad.chars().filter(|c| c.is_ascii_alphabetic()).count());
        }
    }

    #[test]
    fn ids_in_both_shapes() {
        assert_eq!(shown_id(PeerId::Bot, -1_001_234), Some("-1001234".into()));
        assert_eq!(shown_id(PeerId::Telegram, -1_000_000_001_234), Some("1234".into()));
        assert_eq!(shown_id(PeerId::Telegram, -55), Some("55".into()));
        assert_eq!(shown_id(PeerId::Telegram, 77), Some("77".into()));
        assert_eq!(shown_id(PeerId::Hide, 77), None);
    }

    #[test]
    fn the_widest_radius_is_a_circle() {
        assert_eq!(avatar_radius(23, 46.), 23.);
        assert_eq!(avatar_radius(23, 30.), 15.);
        assert_eq!(avatar_radius(0, 30.), 0.);
    }
}
