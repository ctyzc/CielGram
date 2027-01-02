//! Свои возможности cielgram: всё включается в разделе настроек «cielgram» и по умолчанию
//! выключено. Лежит отдельным файлом `cielgram.json` рядом с остальными настройками.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{OnceLock, RwLock};

use crate::tweaks::{self, PeerId, Tweaks};

/// Что делает двойной щелчок по сообщению.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DoubleClick {
    #[default]
    Nothing,
    Reply,
    Like,
    Translate,
    Copy,
    Edit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AvatarShape {
    #[default]
    Circle,
    Rounded,
    Square,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IconSet {
    #[default]
    Regular,
    Thin,
    Bold,
}

/// Оттенок окна и панелей; цвета см. `theme::c`.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    #[default]
    Graphite,
    Black,
    Navy,
}

/// Тёмное окно, светлое или какое выбрано в Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    #[default]
    Dark,
    Light,
    System,
}

/// Что лежит под перепиской.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wallpaper {
    #[default]
    Plain,
    Blue,
    Green,
    Violet,
    Sunset,
    /// Своя картинка, путь в `Extras::picture`.
    Picture,
}

/// Плотность списка чатов.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    Compact,
    #[default]
    Normal,
    Roomy,
}

impl Density {
    /// Высота строки в rem, аватарка в пикселях и строк превью.
    pub fn row(self) -> (f32, f32, usize) {
        match self {
            Self::Compact => (3.5, 40.0, 1),
            Self::Normal => (crate::theme::CHAT_ROW / 16.0, crate::theme::CHAT_AVATAR, 2),
            Self::Roomy => (5.5, 58.0, 2),
        }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Extras {
    /// Подсказки в поле ввода: расчёты, валюты, единицы.
    pub hints: bool,
    /// В какую валюту переводить, если она не названа.
    pub currency: String,
    /// Кнопка перевода перед отправкой.
    pub translate_button: bool,
    /// Язык, на который переводится набранное.
    pub translate_to: String,
    pub double_click: DoubleClick,
    /// ID в профиле.
    pub show_id: bool,
    /// Секунды во времени сообщений.
    pub seconds: bool,
    /// «Был(а) 5 минут назад» под именем собеседника.
    pub last_seen: bool,
    pub avatar_shape: AvatarShape,
    pub bubble_radius: u8,
    pub icons: IconSet,
    /// Пружинные анимации; читают их сами анимации через `springs()`.
    pub springs: bool,
    pub look: Look,
    pub tone: Tone,
    pub wallpaper: Wallpaper,
    pub picture: String,
    /// Включённая тема из файла (имя в папке тем); пусто — своя.
    pub theme: String,
    /// Свой цвет акцента, `0xrrggbb`.
    pub accent_color: u32,
    pub density: Density,
    /// Liquid Glass: стеклянные панели и лента под полем ввода, как в macOS.
    pub glass: bool,
    /// «Хвостик»: острый угол пузыря со стороны отправителя.
    pub tail: bool,
    pub tweaks: Tweaks,
    pub options: crate::options::Options,
}

impl Default for Extras {
    fn default() -> Self {
        Self {
            hints: false,
            currency: "RSD".into(),
            translate_button: false,
            translate_to: "en".into(),
            double_click: DoubleClick::Nothing,
            show_id: false,
            seconds: false,
            last_seen: false,
            avatar_shape: AvatarShape::Circle,
            bubble_radius: 17,
            icons: IconSet::Regular,
            springs: false,
            glass: true,
            look: Look::Dark,
            tone: Tone::Graphite,
            wallpaper: Wallpaper::Plain,
            picture: String::new(),
            theme: String::new(),
            accent_color: crate::theme::HUES[0],
            density: Density::Normal,
            tail: true,
            tweaks: Tweaks::default(),
            options: Default::default(),
        }
    }
}

/// Оттенок отдельно: его спрашивает каждый цвет при каждой отрисовке.
static TONE: AtomicU8 = AtomicU8::new(0);
static LOOK: AtomicU8 = AtomicU8::new(0);
static GLASS: AtomicBool = AtomicBool::new(true);
static CURRENT: RwLock<Option<Extras>> = RwLock::new(None);
static FILE: OnceLock<PathBuf> = OnceLock::new();

pub fn load(dir: &Path) {
    let file = dir.join("cielgram.json");
    let read = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Extras>(&b).ok());
    TONE.store(read.as_ref().map_or(0, |e| e.tone as u8), Ordering::Relaxed);
    LOOK.store(read.as_ref().map_or(0, |e| e.look as u8), Ordering::Relaxed);
    GLASS.store(read.as_ref().is_none_or(|e| e.glass), Ordering::Relaxed);
    if let Ok(mut current) = CURRENT.write() {
        *current = read;
    }
    let _ = FILE.set(file);
}

/// Включены ли стеклянные панели; спрашивает каждая панель при каждой отрисовке.
pub fn glass() -> bool {
    // Тема Ciel без стекла не бывает; сам выключатель при этом не трогается.
    GLASS.load(Ordering::Relaxed) || crate::themes::paper().is_some()
}

pub fn get() -> Extras {
    CURRENT.read().ok().and_then(|c| c.clone()).unwrap_or_default()
}

/// Одно значение без копии всей структуры: спрашивается при каждой отрисовке.
fn read<T: Default>(f: impl FnOnce(&Extras) -> T) -> Option<T> {
    CURRENT.read().ok().and_then(|c| c.as_ref().map(f))
}

pub fn seconds() -> bool {
    read(|e| e.seconds).unwrap_or(false)
}

/// Одна из настроек `tweaks`, без копии всего остального.
pub fn tweak<T>(f: impl Fn(&Tweaks) -> T) -> T {
    match CURRENT.read() {
        Ok(current) => match current.as_ref() {
            Some(e) => f(&e.tweaks),
            None => f(&Tweaks::default()),
        },
        Err(_) => f(&Tweaks::default()),
    }
}

/// То же для `options`.
pub fn option<T>(f: impl Fn(&crate::options::Options) -> T) -> T {
    match CURRENT.read() {
        Ok(current) => match current.as_ref() {
            Some(e) => f(&e.options),
            None => f(&Default::default()),
        },
        Err(_) => f(&Default::default()),
    }
}

/// Скругление аватарок 0–23. Пока ползунок не трогали, действует прежний выбор формы.
pub fn avatar_points() -> u8 {
    let of = |e: &Extras| {
        e.tweaks.avatar_radius.unwrap_or(match e.avatar_shape {
            AvatarShape::Circle => tweaks::MAX_AVATAR,
            AvatarShape::Rounded => 14,
            AvatarShape::Square => 5,
        })
    };
    read(of).unwrap_or(tweaks::MAX_AVATAR)
}

/// Группы с темами: у их аватарок своя форма.
static FORUMS: RwLock<Option<std::collections::HashSet<i64>>> = RwLock::new(None);

pub fn set_forums(ids: std::collections::HashSet<i64>) {
    if let Ok(mut forums) = FORUMS.write() {
        *forums = Some(ids);
    }
}

/// Скругление аватарки чата: у групп с темами квадрат, если не просили одинаковые.
pub fn chat_radius(id: i64, size: f32) -> f32 {
    let usual = avatar_radius(size);
    let forum = FORUMS.read().is_ok_and(|f| f.as_ref().is_some_and(|f| f.contains(&id)));
    if forum && !tweak(|t| t.same_radius) { usual.min(size * 0.3) } else { usual }
}

pub fn avatar_radius(size: f32) -> f32 {
    tweaks::avatar_radius(avatar_points(), size)
}

pub fn peer_id() -> PeerId {
    let of = |e: &Extras| e.tweaks.peer_id.unwrap_or(if e.show_id { PeerId::Bot } else { PeerId::Hide });
    read(|e| Some(of(e))).flatten().unwrap_or(PeerId::Hide)
}

pub fn bubble_radius() -> f32 {
    f32::from(read(|e| Some(e.bubble_radius)).flatten().unwrap_or(17).min(tweaks::MAX_BUBBLE))
}

/// Во сколько раз сообщения шире обычного.
pub fn wide() -> f32 {
    f32::from(tweak(|t| t.wide).clamp(100, tweaks::MAX_WIDE)) / 100.0
}

pub fn demo_light() {
    LOOK.store(Look::Light as u8, Ordering::Relaxed);
}

pub fn look() -> Look {
    match LOOK.load(Ordering::Relaxed) {
        1 => Look::Light,
        2 => Look::System,
        _ => Look::Dark,
    }
}

pub fn tone() -> Tone {
    match TONE.load(Ordering::Relaxed) {
        1 => Tone::Black,
        2 => Tone::Navy,
        _ => Tone::Graphite,
    }
}

pub fn accent_color() -> u32 {
    read(|e| e.accent_color).unwrap_or(crate::theme::HUES[0]) & 0xff_ffff
}

pub fn density() -> Density {
    read(|e| e.density).unwrap_or_default()
}

/// Скругление угла «хвостика»: без него угол такой же, как остальные.
pub fn tail() -> f32 {
    if read(|e| e.tail).unwrap_or(true) { bubble_radius().min(6.0) } else { bubble_radius() }
}

pub fn icons() -> IconSet {
    read(|e| e.icons).unwrap_or_default()
}

/// Пружинить ли анимации: читает ui/motion.rs.
pub fn springs() -> bool {
    read(|e| e.springs).unwrap_or(false)
}

/// Меняет настройку и сразу пишет файл.
pub fn change(edit: impl FnOnce(&mut Extras)) {
    let mut now = get();
    edit(&mut now);
    if let Some(file) = FILE.get() {
        if let Ok(bytes) = serde_json::to_vec_pretty(&now) {
            if let Some(parent) = file.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = crate::atomic::write(file, bytes);
        }
    }
    TONE.store(now.tone as u8, Ordering::Relaxed);
    LOOK.store(now.look as u8, Ordering::Relaxed);
    GLASS.store(now.glass, Ordering::Relaxed);
    if let Ok(mut current) = CURRENT.write() {
        *current = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::{DoubleClick, Extras};

    #[test]
    fn everything_is_off_until_chosen_and_old_files_still_load() {
        let e: Extras = serde_json::from_str("{}").unwrap();
        assert_eq!(e, Extras::default());
        assert!(!e.hints && !e.translate_button && !e.show_id && !e.seconds && !e.last_seen);
        assert_eq!(e.double_click, DoubleClick::Nothing);
        let e: Extras = serde_json::from_str(r#"{"double_click":"like","unknown":1}"#).unwrap();
        assert_eq!(e.double_click, DoubleClick::Like);
    }
}
