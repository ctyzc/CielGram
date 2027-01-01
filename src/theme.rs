//! Тема ciel: цвета, скругления, шрифты, размеры и длительности анимаций — в одном месте.
//! Значения сняты с Telegram для macOS. Настройки «Кастомизации» действуют поверх них.

// Часть значений ещё не занята: окна переезжают на них по очереди.
#![allow(dead_code)]

use std::{
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
    time::Duration,
};

use gpui_kit::{Hsla, Rems, Rgba, hsla, rems, rgb};

use crate::extras::{Look, Tone};

pub fn c(hex: u32) -> Hsla {
    // Стекло Liquid Glass: сквозь такие цвета виден фон окна.
    if !night()
        && let Some((tone, alpha)) = crate::themes::see_through(hex)
    {
        return Hsla::from(Rgba::from(rgb(tone))).opacity(alpha);
    }
    Hsla::from(Rgba::from(rgb(shade(hex))))
}

/// Какой цвет на самом деле рисуется вместо `hex` при выбранной теме и акценте.
pub fn shade(hex: u32) -> u32 {
    let custom = !night();
    if let Some(color) = custom.then(|| crate::themes::color(hex)).flatten() {
        return color;
    }
    if let Some(color) = tint(hex) {
        return color;
    }
    if light() { bright(hex) } else { toned(hex, crate::extras::tone()) }
}

/// Цветной акцент красит и то, что в графите белое: счётчики, выбранный раздел, переключатели.
fn tint(hex: u32) -> Option<u32> {
    if !matches!(hex, ACCENT | ACCENT_CELL | ON_ACCENT | SWITCH_ON) || crate::themes::on() {
        return None;
    }
    let strong = strong()?;
    Some(if hex == ON_ACCENT { crate::themes::ink(strong) } else { strong })
}

/// Насыщенный цвет выбранного акцента; `None` — графит и белый.
fn strong() -> Option<u32> {
    match crate::settings::accent() {
        i @ 1..=5 => Some(STRONG[usize::from(i) - 1]),
        CUSTOM_ACCENT => Some(crate::extras::accent_color()),
        SYSTEM_ACCENT => Some(system_accent()),
        _ => None,
    }
}

/// Насыщенные цвета для `ACCENTS[1..=5]`.
const STRONG: [u32; 5] = [0x4d82bc, 0x4f9148, 0x8a70c4, 0xb8722f, 0xbd5a7b];
/// Номера акцента сверх `ACCENTS`: свой цвет и цвет из настроек Windows.
pub const CUSTOM_ACCENT: u8 = 100;
pub const SYSTEM_ACCENT: u8 = 101;
/// Цвета на выбор в «своём».
pub const HUES: [u32; 18] = [
    0x5288c1, 0x3390ec, 0x74bce0, 0x2ea6a6, 0x4f9148, 0x7a9a3c, 0x9a8452, 0xc9a227, 0xd17c3a, 0xa05a4c, 0xd0443e, 0xc4486b, 0xa46485, 0xa05cc0, 0x907abd, 0x6c63d2, 0x6e7c96, 0x555b66,
];

/// Цвет акцента Windows; 0 — ещё не спрашивали.
static WINDOWS_ACCENT: AtomicU32 = AtomicU32::new(0);

pub fn system_accent() -> u32 {
    match WINDOWS_ACCENT.load(Ordering::Relaxed) {
        0 => read_system_accent(),
        color => color,
    }
}

/// Спрашивает Windows заново. Не узнали — обычный голубой.
pub fn read_system_accent() -> u32 {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, name) = (wide(r"Software\Microsoft\Windows\DWM"), wide("AccentColor"));
    let (mut value, mut size) = (0u32, 4u32);
    // SAFETY: строки оканчиваются нулём, а под значение отведено `size` байт.
    let done = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&raw mut value).cast(), &mut size) };
    // Хранится как ABGR.
    let color = if done == 0 { (value.swap_bytes() >> 8).max(1) } else { STRONG[0] };
    WINDOWS_ACCENT.store(color, Ordering::Relaxed);
    color
}

/// Как Windows показывает свои окна; спрашивается, когда вид выбран «как в системе».
static SYSTEM_LIGHT: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Просмотр фото, видео и историй остаётся тёмным и в светлой теме.
    static NIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Запоминает вид системы; `true` — он сменился.
pub fn system_is(light: bool) -> bool {
    SYSTEM_LIGHT.swap(light, Ordering::Relaxed) != light
}

pub fn light() -> bool {
    if !NIGHT.get()
        && let Some(light) = crate::themes::light()
    {
        return light;
    }
    !NIGHT.get()
        && match crate::extras::look() {
            Look::Dark => false,
            Look::Light => true,
            Look::System => SYSTEM_LIGHT.load(Ordering::Relaxed),
        }
}

pub fn night() -> bool {
    NIGHT.get()
}

/// Строит то, что лежит на чёрном: цвета внутри берутся из тёмной палитры.
pub fn at_night<T>(build: impl FnOnce() -> T) -> T {
    let was = NIGHT.replace(true);
    let out = build();
    NIGHT.set(was);
    out
}

/// Подсветка поверх обычного фона: светлая на тёмном, тёмная на светлом.
pub fn glow(alpha: f32) -> Hsla {
    hsla(0., 0., if light() { 0. } else { 1. }, alpha)
}

/// Затемнение под окнами: светлую тему оно не должно превращать в ночь.
pub fn scrim() -> f32 {
    if light() { 0.32 } else { SCRIM }
}

/// Чем писать на заливке цвета `hex`: белым или почти чёрным.
pub fn over(hex: u32) -> u32 {
    if c(hex).l > 0.62 { OUT_FG } else { 0xffffff }
}

/// Светлая палитра. Как и в `toned`, цвет узнаётся по значению в графите;
/// чего здесь нет (фото, аватарки, цветные кнопки), то остаётся как есть.
fn bright(hex: u32) -> u32 {
    const DAY: [(u32, u32); 40] = [
        (BACKDROP, 0xffffff),
        (PANEL, 0xf5f5f7),
        (COMPOSE, 0xf2f2f4),
        (BORDER, 0xdedee2),
        (SEPARATOR, 0xe4e4e8),
        (SEARCH_BG, 0xe9e9ec),
        (FG, 0x141416),
        (SUB, 0x6d6d73),
        (DIALOG_OVER, 0xe9e9ec),
        (DIALOG_ACTIVE, 0xdadadf),
        (IN_BG, 0xededf0),
        (OUT_GRAPHITE, 0xd9e2ec),
        (OUT_QUOTE, 0xc8d4e1),
        (ACCENT, 0x2f2f33),
        (ACCENT_CELL, 0x3d3d42),
        (ON_ACCENT, 0xffffff),
        (SHORTCUT, 0x8a8a90),
        (CALL_GREEN, 0x2c8a3c),
        (SWITCH_ON, 0x4a4a50),
        (SWITCH_OFF, 0xd3d3d8),
        (MENU_BG, 0xfafafb),
        (MENU_OVER, 0xe6e6ea),
        (MENU_EDGE, 0xd6d6db),
        (MENU_LINE, 0xe2e2e6),
        (IN_DATE, 0x85858b),
        (BADGE_MUTED, 0xb4b4ba),
        (DIALOG_BG, 0xf7f7f9),
        (DIALOG_CANCEL, 0xe2e2e6),
        (DIALOG_NEUTRAL, 0x77777d),
        (RED, 0xd23b3b),
        (RING_SEEN, 0xc3c3c9),
        (BOT_BUTTON, 0xdfdfe4),
        (ACTIVE_FG, 0x141416),
        (ACTIVE_SUB, 0x6d6d73),
        (DIALOG_TEXT, 0x6d6d73),
        (OUT_TEXT, 0x141416),
        (OUT_SUB, 0x6d6d73),
        (MENU_TEXT, 0x141416),
        (MENU_HINT, 0x8a8a90),
        (0xf5f6f9, 0xe3e5ea), // белый акцент: на белом фоне его не было бы видно
    ];
    DAY.iter().find(|(graphite, _)| *graphite == hex).map_or(hex, |(_, day)| *day)
}

/// Нейтральные цвета палитры в выбранном оттенке; остальные цвета не меняются.
/// Цвет узнаётся по значению в графите, поэтому значения в первом столбце не повторяются.
fn toned(hex: u32, tone: Tone) -> u32 {
    // Графит, чёрный, тёмно-синий.
    const NEUTRAL: [(u32, u32, u32); 16] = [
        (BACKDROP, 0x000000, 0x0e1621),
        (PANEL, 0x0b0b0b, 0x17212b),
        (COMPOSE, 0x101010, 0x1b2734),
        (SEARCH_BG, 0x131313, 0x242f3d),
        (DIALOG_OVER, 0x181818, 0x202b36),
        (IN_BG, 0x181818, 0x202b36),
        (DIALOG_BG, 0x181818, 0x202b36),
        (BORDER, 0x202020, 0x253242),
        (OUT_GRAPHITE, 0x222222, 0x2b5278),
        (DIALOG_ACTIVE, 0x2a2a2a, 0x2f4a66),
        (SEPARATOR, 0x1a1a1a, 0x1f2a36),
        (MENU_BG, 0x141414, 0x1e2935),
        (MENU_OVER, 0x262626, 0x2c3e52),
        (MENU_EDGE, 0x2a2a2a, 0x2d3d4f),
        (MENU_LINE, 0x282828, 0x2b3a4b),
        (SWITCH_OFF, 0x242424, 0x2a3746),
    ];
    let Some(&(_, black, navy)) = NEUTRAL.iter().find(|(graphite, ..)| *graphite == hex) else { return hex };
    match tone {
        Tone::Graphite => hex,
        Tone::Black => black,
        Tone::Navy => navy,
    }
}

// Палитра Telegram для macOS, снятая с экрана: нейтральный графит, белый акцент.
pub const BACKDROP: u32 = 0x111111; // фон чата и правой панели
pub const PANEL: u32 = 0x191919; // боковая колонка и карточки настроек
pub const COMPOSE: u32 = 0x181818; // плавающие капсулы шапки, поле ввода, круглые кнопки
pub const BORDER: u32 = 0x262626; // кромка капсул и панелей
pub const SEPARATOR: u32 = 0x212121; // черта между строками
pub const SEARCH_BG: u32 = 0x1a1a1a;
pub const FG: u32 = 0xe4e4e4;
pub const SUB: u32 = 0xadadad;
pub const DIALOG_OVER: u32 = 0x222222; // наведение на строку
pub const DIALOG_ACTIVE: u32 = 0x393939; // выбранный чат и выбранный вариант
// Почти те же, что `SUB` и `FG`, но темы красят их по-своему, поэтому значения разные.
pub const DIALOG_TEXT: u32 = 0xadadae;
pub const ACTIVE_FG: u32 = 0xe4e4e6; // имя в выбранной строке
pub const ACTIVE_SUB: u32 = 0xadadaf; // остальной её текст
pub const OUT_TEXT: u32 = 0xe4e4e7; // текст своего сообщения
pub const OUT_SUB: u32 = 0xadadb0; // время в нём
pub const READ_TICK: u32 = 0x5eb5f6; // галочки прочитанного, когда их красит тема
pub const LINK_IN: u32 = 0x7ab3fe; // ссылки, когда их красит тема
pub const LINK_OUT: u32 = 0x7ab3fd;
pub const IN_BG: u32 = 0x222223; // входящий пузырь; на шаг от DIALOG_OVER, чтобы различать в палитрах
/// Свой пузырь на графитовом акценте и цитата внутри него.
pub const OUT_GRAPHITE: u32 = 0x3e3e3e;
pub const OUT_QUOTE: u32 = 0x4f4f4f;
/// Светлый акцент: значок непрочитанного, выбранный раздел настроек, главная кнопка.
/// Текст на нём — `ON_ACCENT`.
pub const ACCENT: u32 = 0xe3e3e3;
/// Выбранная ячейка своего профиля в настройках.
pub const ACCENT_CELL: u32 = 0xcacaca;
pub const SHORTCUT: u32 = 0x878787; // сочетания клавиш в меню
pub const CALL_GREEN: u32 = 0x388740; // стрелка звонка
pub const SWITCH_ON: u32 = 0x7e7e7e;
pub const SWITCH_OFF: u32 = 0x303030;
pub const SWITCH_KNOB: u32 = 0xffffff;
pub const MENU_BG: u32 = 0x252525;
pub const MENU_OVER: u32 = 0x353535;
/// Цвета своих сообщений и включённых кнопок: фон, мелкий текст на нём, основной текст.
/// Первый — графит, как в macOS; остальные светлые, с тёмным текстом.
pub const ACCENTS: [(u32, u32, u32); 7] = [
    (OUT_GRAPHITE, OUT_SUB, OUT_TEXT), // графит
    (0xcfe3ff, 0x54657d, OUT_FG), // голубой
    (0xd3f2d0, 0x56704f, OUT_FG), // зелёный
    (0xe6dcff, 0x665c80, OUT_FG), // сиреневый
    (0xffe4c7, 0x7d654a, OUT_FG), // персиковый
    (0xffdbe8, 0x80596a, OUT_FG), // розовый
    (0xf5f6f9, 0x6e6f72, OUT_FG), // белый
];

/// Свой пузырь: фон, мелкий текст на нём и основной текст.
fn accent() -> (u32, u32, u32) {
    if crate::themes::on() && !night() {
        return ACCENTS[0];
    }
    match crate::settings::accent() {
        CUSTOM_ACCENT => painted(crate::extras::accent_color()),
        SYSTEM_ACCENT => painted(system_accent()),
        i => ACCENTS.get(usize::from(i)).copied().unwrap_or(ACCENTS[0]),
    }
}
/// Пузырь своего цвета: текст белый или тёмный, что читается.
fn painted(color: u32) -> (u32, u32, u32) {
    let ink = crate::themes::ink(color);
    (color, crate::themes::mix(color, ink, 0.78), ink)
}
pub fn out_bg() -> u32 {
    accent().0
}
pub fn out_date() -> u32 {
    accent().1
}
pub fn out_fg() -> u32 {
    accent().2
}
/// Обычный графитовый акцент, без цвета; тема из файла считается таким же.
pub fn plain() -> bool {
    out_fg() == OUT_TEXT
}
/// Тёмный ли пузырь своих сообщений: от этого зависит оттенок ссылок.
pub fn out_dark() -> bool {
    c(out_bg()).l < 0.62
}
/// Фон и текст главной кнопки; цвет акцента или темы подставляется сам.
pub fn on_colors() -> (u32, u32) {
    (ACCENT, ON_ACCENT)
}
/// Галочки прочитанного: голубые и на тёмном, и на светлом пузыре.
pub fn read_tick() -> u32 {
    if crate::themes::on() && !night() {
        READ_TICK
    } else if !out_dark() {
        0x1b86e0
    } else if plain() {
        0x5eb5f7
    } else {
        0xffffff
    }
}
/// Цветной ли акцент: графит по умолчанию значки настроек не красит.
pub fn tinted() -> bool {
    !plain()
}
/// Цвет упоминаний, хэштегов и карточек ссылок.
pub fn link(outgoing: bool) -> u32 {
    if crate::themes::on() && !night() {
        return if outgoing { LINK_OUT } else { LINK_IN };
    }
    if outgoing {
        match (out_dark(), plain()) {
            (false, _) => 0x1d5fbf,
            (true, true) => 0x7ab3ff,
            (true, false) => 0xffffff,
        }
    } else if light() {
        0x1d5fbf
    } else {
        0x7ab3ff
    }
}
/// Тёмный текст на светлом: значки непрочитанного и светлые акценты.
pub const OUT_FG: u32 = 0x0d0e11;
/// Надпись на светлом акценте; в светлой теме акцент тёмный, а она белая.
pub const ON_ACCENT: u32 = 0x0d0e12;
pub const RING_SEEN: u32 = 0x4a4a4a; // кольцо просмотренной истории
pub const BOT_BUTTON: u32 = 0x333333; // кнопка бота под сообщением
pub const IN_DATE: u32 = 0x858585;
pub const BADGE_MUTED: u32 = 0x505050;
pub const RED: u32 = 0xe56362; // опасное действие

// Скругления, в логических пикселях. Кнопки, поля ввода и нижняя панель — полная «таблетка».
pub const R_WINDOW: f32 = 22.0;
pub const R_PANEL: f32 = 20.0; // боковая колонка и окна поверх
pub const R_CARD: f32 = 20.0; // карточка настроек
pub const R_BUBBLE: f32 = 16.0;
pub const R_BOX: f32 = 16.0; // прочие блоки, у которых своего значения нет
pub const R_MENU: f32 = 13.0;
pub const R_SELECTED: f32 = 13.0; // выбранный чат
// Меню: то, чего нет в общих значениях выше.
pub const MENU_EDGE: u32 = 0x3c3c3c; // кромка панели
pub const MENU_LINE: u32 = 0x383838; // разделитель
pub const MENU_TEXT: u32 = 0xe4e4e5;
pub const MENU_HINT: u32 = 0x878788; // сочетания клавиш и стрелка подменю
pub const R_MENU_ROW: f32 = 7.0;
pub const MENU_ROW: f32 = 28.0; // шаг строк
pub const R_BUTTON: f32 = 17.0;
pub const R_ROW: f32 = 8.0; // подсветка короткой строки и маленькой кнопки
pub const R_MARK: f32 = 5.0; // квадратик галочки
pub const R_TILE: f32 = 7.0; // плитка значка в настройках

// Ширина окон поверх программы: вопрос, окно с формой или списком, широкий список.
pub const DIALOG_SMALL: f32 = 281.0; // подтверждение
pub const DIALOG: f32 = 400.0;
pub const DIALOG_WIDE: f32 = 440.0;
pub const DIALOG_FORWARD: f32 = 361.0;
pub const R_DIALOG: f32 = 26.0; // подтверждение
pub const R_FORWARD: f32 = 22.0;
pub const PROFILE_COLUMN: f32 = 673.0; // профиль шире настроек
pub const DIALOG_BG: u32 = 0x222224;
pub const DIALOG_CANCEL: u32 = 0x343438;
pub const DIALOG_NEUTRAL: u32 = 0x55555a; // действие без потерь
pub const DIALOG_DANGER: u32 = 0xc24447;
pub const SCRIM: f32 = 0.7; // затемнение под окнами
pub const CONFIRM_IN: std::time::Duration = std::time::Duration::from_millis(140);
pub const SWITCH_MOVE: std::time::Duration = std::time::Duration::from_millis(250);
pub const PAGE_IN: std::time::Duration = std::time::Duration::from_millis(320); // подстраница въезжает справа

// Размеры деталей.
pub const COLUMN: f32 = 600.0; // колонка карточек в правой панели
pub const SETTING_ROW: f32 = 41.0; // строка карточки и раздела настроек
pub const ROW_INSET: f32 = 14.0; // отступ внутри строки карточки и у её черты
pub const CHAT_ROW: f32 = 70.0;
pub const CHAT_AVATAR: f32 = 50.0;
pub const CAPSULE: f32 = 39.0; // высота капсул шапки, поля ввода и круглых кнопок
pub const TAB_BAR: f32 = 47.0;
pub const HEADER: f32 = CAPSULE + 12.0; // шапка чата с полями: под неё уходит лента
pub const TOPIC_TABS: f32 = 47.0; // полоса вкладок тем под шапкой, с полем снизу

/// Размер шрифта: `at_default` пикселей при обычном размере из настроек (16),
/// при другом растёт и уменьшается вместе с ним.
pub fn text(at_default: f32) -> Rems {
    rems(at_default / 16.0)
}
pub const T_MENU: f32 = 13.0;
pub const T_NAME: f32 = 13.0; // имя в списке чатов, полужирный
pub const T_BODY: f32 = 13.0; // превью и текст сообщения
pub const T_TIME: f32 = 11.0;
pub const T_SETTING: f32 = 14.0; // строка настроек
pub const T_TITLE: f32 = 15.0; // заголовок экрана, полужирный
pub const T_SECTION: f32 = 11.0; // заголовок секции: заглавными, серый

// Длительности: по Telegram для macOS — быстро и мягко.
pub const SLIDE: Duration = Duration::from_millis(240); // смена экрана, профиль
pub const BOX: Duration = Duration::from_millis(200); // окна поверх
pub const WRAP: Duration = Duration::from_millis(220); // переезд строк, пилюля нижней панели
pub const FADE: Duration = Duration::from_millis(180); // смена боковой панели
pub const SHORT: Duration = Duration::from_millis(160); // переключатели, вкладки
pub const MENU: Duration = Duration::from_millis(220); // открытие меню, пружина без перелёта
pub const MENU_CLOSE: Duration = Duration::from_millis(160); // закрытие меню: только прозрачность
pub const REACTIONS: Duration = Duration::from_millis(350); // полоса реакций над меню
pub const FOLDER: Duration = Duration::from_millis(170); // смена папки и открытие поиска
pub const TAB: Duration = Duration::from_millis(150); // чаты ↔ настройки в левой колонке
pub const PANEL_SLIDE: Duration = Duration::from_millis(120); // панель эмодзи
pub const REPLY: Duration = Duration::from_millis(130); // поле ввода растёт под цитату
pub const SEND: Duration = Duration::from_millis(200); // поле ввода превращается в пузырь
pub const PHOTO_OPEN: Duration = Duration::from_millis(220);
pub const PHOTO_CLOSE: Duration = Duration::from_millis(180);

/// Пружина без перелёта (ω ≈ 31 за 220 мс): меню и «летящие» переходы.
pub fn ease_spring(t: f32) -> f32 {
    let settled = |t: f32| {
        let x = 6.8 * t;
        1.0 - (1.0 + x) * (-x).exp()
    };
    settled(t.clamp(0.0, 1.0)) / settled(1.0)
}

/// Плавное замедление к концу (anim::easeOutCubic в Telegram).
pub fn ease_out_cubic(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_changes_only_the_neutral_colours() {
        assert_eq!(toned(BACKDROP, Tone::Graphite), BACKDROP);
        assert_eq!(toned(BACKDROP, Tone::Black), 0);
        assert_eq!(toned(IN_BG, Tone::Navy), toned(DIALOG_OVER, Tone::Navy));
        assert_eq!((toned(RED, Tone::Navy), toned(FG, Tone::Black)), (RED, FG));
    }

    #[test]
    fn the_light_palette_reads_dark_on_light() {
        let light = |hex: u32| Hsla::from(Rgba::from(rgb(bright(hex)))).l;
        for paper in [BACKDROP, PANEL, COMPOSE, IN_BG, OUT_GRAPHITE, MENU_BG, DIALOG_BG, DIALOG_ACTIVE, DIALOG_CANCEL, BOT_BUTTON] {
            assert!(light(paper) - light(FG) > 0.7 && light(paper) - light(SUB) > 0.35, "{paper:06x}");
        }
        assert!(light(ON_ACCENT) - light(ACCENT) > 0.7 && light(ON_ACCENT) - light(ACCENT_CELL) > 0.7);
        // Фото, аватарки и цветные акценты тема не трогает.
        assert_eq!((bright(0xffffff), bright(OUT_FG), bright(0xcfe3ff)), (0xffffff, OUT_FG, 0xcfe3ff));
    }

    #[test]
    fn easing_runs_from_zero_to_one() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.5);
        assert_eq!(ease_spring(0.0), 0.0);
        assert_eq!(ease_spring(1.0), 1.0);
        assert!(ease_spring(0.5) > 0.8 && ease_spring(0.9) < 1.0);
    }
}
