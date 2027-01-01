//! Темы Telegram Desktop: файлы `.tdesktop-palette` (список цветов) и `.tdesktop-theme`
//! (zip с тем же списком и фоном переписки). Цвета темы кладутся поверх цветов программы:
//! каждый наш цвет узнаётся по значению в графите, см. `theme::c`.

use std::{
    collections::HashMap,
    io::Read as _,
    path::{Path, PathBuf},
    sync::{
        OnceLock, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::theme as t;

pub mod glass;

/// Список цветов больше этого — не тема.
const MAX_PALETTE: u64 = 1 << 20;
/// Файл темы вместе с фоном.
pub const MAX_FILE: u64 = 30 << 20;
const KINDS: [&str; 2] = ["tdesktop-theme", "tdesktop-palette"];

/// Разобранная тема.
pub struct Theme {
    /// Наш цвет в графите → цвет темы.
    colors: HashMap<u32, u32>,
    pub light: bool,
    background: Option<Background>,
    /// Полупрозрачные цвета (цвет и плотность): есть только у Liquid Glass.
    glass: HashMap<u32, (u32, f32)>,
    paper: Option<glass::Paper>,
}

struct Background {
    bytes: Vec<u8>,
    tiled: bool,
}

/// Цвета карточки темы в настройках.
#[derive(Clone, Copy)]
pub struct Card {
    pub paper: u32,
    pub incoming: u32,
    pub outgoing: u32,
    pub accent: u32,
}

#[derive(Clone)]
pub struct Saved {
    /// Имя файла в папке тем.
    pub file: String,
    pub name: String,
    pub card: Card,
}

struct Active {
    file: String,
    theme: Theme,
    /// Файл картинки фона, если он есть в теме.
    background: Option<PathBuf>,
}

static ON: AtomicBool = AtomicBool::new(false);
static ACTIVE: RwLock<Option<Active>> = RwLock::new(None);
static LIST: RwLock<Vec<Saved>> = RwLock::new(Vec::new());
static DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn is_theme_file(name: &str) -> bool {
    Path::new(name).extension().and_then(|e| e.to_str()).is_some_and(|e| KINDS.iter().any(|k| e.eq_ignore_ascii_case(k)))
}

// ---- разбор ----

/// `#rrggbb` или `#rrggbbaa`.
fn hex(s: &str) -> Option<(u32, u8)> {
    let digits = s.strip_prefix('#')?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        6 => Some((n, 255)),
        8 => Some((n >> 8, (n & 255) as u8)),
        _ => None,
    }
}

/// Строки `имя: #цвет;` или `имя: другоеИмя;`. Комментарии `//` и `/* */`.
fn palette(text: &str) -> HashMap<String, (u32, u8)> {
    let mut clean = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('/') {
        clean.push_str(&rest[..at]);
        let tail = &rest[at..];
        if tail.starts_with("//") {
            rest = tail.find('\n').map_or("", |n| &tail[n..]);
        } else if tail.starts_with("/*") {
            rest = tail[2..].find("*/").map_or("", |n| &tail[n + 4..]);
        } else {
            clean.push('/');
            rest = &tail[1..];
        }
    }
    clean.push_str(rest);
    let mut out = HashMap::new();
    // Ссылка может вести только на уже объявленное имя, как в самом Telegram.
    for line in clean.split(';') {
        let Some((name, value)) = line.split_once(':') else { continue };
        let (name, value) = (name.trim(), value.trim());
        if let Some(color) = hex(value).or_else(|| out.get(value).copied()) {
            out.insert(name.to_string(), color);
        }
    }
    out
}

/// Цвет `over` с прозрачностью `alpha` поверх `under`.
pub fn mix(under: u32, over: u32, alpha: f32) -> u32 {
    let part = |shift: u32| {
        let (a, b) = (((under >> shift) & 255) as f32, ((over >> shift) & 255) as f32);
        ((a + (b - a) * alpha).round().clamp(0., 255.) as u32) << shift
    };
    part(16) | part(8) | part(0)
}

/// Яркость по WCAG, 0…1.
fn luminance(c: u32) -> f32 {
    let part = |shift: u32| {
        let v = ((c >> shift) & 255) as f32 / 255.;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
}

pub fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Белым или почти чёрным писать на `paper`.
pub fn ink(paper: u32) -> u32 {
    // На средних цветах (голубой, зелёный) белый читается лучше тёмного, как в Telegram.
    if luminance(paper) > 0.3 { t::OUT_FG } else { 0xffffff }
}

fn colors(named: &HashMap<String, (u32, u8)>) -> Option<(HashMap<u32, u32>, bool)> {
    let solid = |name: &str| named.get(name).map(|&(c, _)| c);
    let paper = solid("windowBg")?;
    let light = luminance(paper) > 0.35;
    let text = solid("windowFg").unwrap_or_else(|| ink(paper));
    // Первое из названных имён, что есть в теме; прозрачное смешивается с фоном `under`.
    let pick = |names: &[&str], under: u32| names.iter().find_map(|n| named.get(*n)).map(|&(c, a)| mix(under, c, f32::from(a) / 255.));
    let or = |names: &[&str], fallback: u32| pick(names, paper).unwrap_or(fallback);
    // Чужие темы бывают неполными или рассчитанными на другое расположение: то, что обязано
    // отличаться от фона, отличается хотя бы чуть-чуть, а текст остаётся читаемым.
    let apart = |color: u32, under: u32| if contrast(color, under) < 1.06 { mix(under, text, 0.08) } else { color };
    let readable = |color: u32, under: u32| if contrast(color, under) < 2.2 { ink(under) } else { color };

    let mut m = HashMap::new();
    let mut set = |key: u32, color: u32| {
        m.insert(key, color);
    };
    let sub = readable(or(&["windowSubTextFg"], mix(paper, text, 0.6)), paper);
    let fg = readable(text, paper);
    let over = or(&["windowBgOver"], mix(paper, text, 0.06));
    let panel = apart(or(&["dialogsBg"], paper), paper);
    let compose = apart(or(&["topBarBg", "historyComposeAreaBg"], paper), paper);
    let line = apart(or(&["menuSeparatorFg", "filterInputBorderFg", "shadowFg"], paper), paper);
    set(t::BACKDROP, paper);
    set(t::PANEL, panel);
    set(t::COMPOSE, compose);
    set(t::BORDER, line);
    set(t::SEPARATOR, line);
    set(t::SEARCH_BG, apart(or(&["filterInputInactiveBg", "windowBgOver"], over), panel));
    set(t::FG, fg);
    set(t::SUB, sub);

    let hovered = apart(or(&["dialogsBgOver", "windowBgOver"], over), panel);
    set(t::DIALOG_OVER, if contrast(fg, hovered) < 2.2 { mix(panel, fg, 0.08) } else { hovered });
    let active = apart(or(&["dialogsBgActive", "windowBgActive"], mix(paper, text, 0.16)), panel);
    set(t::DIALOG_ACTIVE, active);
    set(t::DIALOG_TEXT, readable(or(&["dialogsTextFg", "windowSubTextFg"], sub), panel));
    set(t::ACTIVE_FG, readable(or(&["dialogsNameFgActive", "windowFg"], fg), active));
    set(t::ACTIVE_SUB, readable(or(&["dialogsTextFgActive", "windowSubTextFg"], sub), active));

    let accent = apart(or(&["dialogsUnreadBg", "windowBgActive"], fg), panel);
    let on_accent = readable(or(&["dialogsUnreadFg", "windowFgActive"], ink(accent)), accent);
    set(t::ACCENT, accent);
    set(t::ACCENT_CELL, accent);
    set(t::ON_ACCENT, on_accent);
    let switch = or(&["windowBgActive"], accent);
    // Ручка переключателя всегда белая: под ней нужен цвет темнее.
    set(t::SWITCH_ON, if contrast(switch, 0xffffff) < 1.8 { mix(switch, 0, 0.35) } else { switch });
    set(t::SWITCH_OFF, apart(or(&["sliderBgInactive", "checkboxFg"], mix(paper, text, 0.15)), panel));

    let incoming = apart(or(&["msgInBg"], over), paper);
    set(t::IN_BG, incoming);
    set(t::IN_DATE, readable(or(&["msgInDateFg"], sub), incoming));
    let outgoing = apart(or(&["msgOutBg"], incoming), paper);
    let out_text = readable(or(&["historyTextOutFg", "windowFg"], fg), outgoing);
    set(t::OUT_GRAPHITE, outgoing);
    set(t::OUT_TEXT, out_text);
    set(t::OUT_SUB, readable(or(&["msgOutDateFg"], sub), outgoing));
    set(t::OUT_QUOTE, mix(outgoing, out_text, 0.14));
    set(t::READ_TICK, readable(or(&["historyOutIconFg"], out_text), outgoing));
    set(t::LINK_IN, readable(or(&["historyLinkInFg", "windowActiveTextFg"], fg), incoming));
    set(t::LINK_OUT, readable(or(&["historyLinkOutFg", "historyLinkInFg", "windowActiveTextFg"], out_text), outgoing));

    let menu = or(&["menuBg"], paper);
    let menu_over = apart(or(&["menuBgOver", "windowBgOver"], over), menu);
    set(t::MENU_BG, menu);
    set(t::MENU_OVER, if contrast(fg, menu_over) < 3. { mix(menu, text, 0.1) } else { menu_over });
    let menu_line = apart(or(&["menuSeparatorFg"], line), menu);
    set(t::MENU_EDGE, menu_line);
    set(t::MENU_LINE, menu_line);
    set(t::MENU_TEXT, readable(fg, menu));
    set(t::MENU_HINT, readable(sub, menu));
    set(t::SHORTCUT, sub);

    set(t::BADGE_MUTED, apart(or(&["dialogsUnreadBgMuted"], mix(paper, text, 0.28)), panel));
    set(t::RING_SEEN, apart(or(&["dialogsUnreadBgMuted"], mix(paper, text, 0.28)), panel));
    let dialog = or(&["boxBg"], paper);
    set(t::DIALOG_BG, dialog);
    set(t::DIALOG_CANCEL, apart(or(&["boxSearchBg", "windowBgOver"], over), dialog));
    set(t::DIALOG_NEUTRAL, mix(dialog, text, 0.4));
    set(t::BOT_BUTTON, apart(or(&["msgInBg"], over), paper));
    set(t::RED, readable(or(&["attentionButtonFg"], t::RED), panel));
    set(t::CALL_GREEN, readable(or(&["callArrowFg"], t::CALL_GREEN), paper));
    Some((m, light))
}

// ---- zip ----

fn number(bytes: &[u8], at: usize, len: usize) -> Option<usize> {
    Some(bytes.get(at..at.checked_add(len)?)?.iter().rev().fold(0, |n, &b| (n << 8) | usize::from(b)))
}

/// Файлы zip-архива с именами из `wanted`: без сжатия и deflate, каждый не больше `most`.
fn unzip(zip: &[u8], wanted: &[&str], most: u64) -> Option<Vec<(String, Vec<u8>)>> {
    // Конец каталога ищется с конца: за ним может стоять комментарий.
    let end = (0..=zip.len().checked_sub(22)?).rev().find(|&i| zip[i..].starts_with(b"PK\x05\x06"))?;
    let (count, mut at) = (number(zip, end + 10, 2)?, number(zip, end + 16, 4)?);
    let mut out = Vec::new();
    for _ in 0..count.min(64) {
        if !zip.get(at..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let (method, packed) = (number(zip, at + 10, 2)?, number(zip, at + 20, 4)?);
        let (name_len, extra, comment) = (number(zip, at + 28, 2)?, number(zip, at + 30, 2)?, number(zip, at + 32, 2)?);
        let local = number(zip, at + 42, 4)?;
        let name = String::from_utf8_lossy(zip.get(at + 46..at + 46 + name_len)?).to_lowercase();
        at += 46 + name_len + extra + comment;
        if !wanted.contains(&name.as_str()) {
            continue;
        }
        let start = local + 30 + number(zip, local + 26, 2)? + number(zip, local + 28, 2)?;
        let data = zip.get(start..start.checked_add(packed)?)?;
        let mut bytes = Vec::new();
        match method {
            0 => bytes.extend_from_slice(data),
            8 => {
                flate2::read::DeflateDecoder::new(data).take(most + 1).read_to_end(&mut bytes).ok()?;
            }
            _ => return None,
        }
        if bytes.len() as u64 > most {
            return None;
        }
        out.push((name, bytes));
    }
    Some(out)
}

const PALETTES: [&str; 2] = ["colors.tdesktop-theme", "colors.tdesktop-palette"];
const BACKGROUNDS: [(&str, bool); 4] = [("background.jpg", false), ("background.png", false), ("tiled.jpg", true), ("tiled.png", true)];

/// Разбирает файл темы: сам список цветов или архив с ним.
pub fn parse(bytes: &[u8]) -> Option<Theme> {
    let mut background = None;
    let text = if bytes.starts_with(b"PK\x03\x04") {
        let wanted: Vec<&str> = PALETTES.into_iter().chain(BACKGROUNDS.map(|(name, _)| name)).collect();
        let mut files = unzip(bytes, &wanted, MAX_FILE)?;
        let colors = files.iter().position(|(name, _)| PALETTES.contains(&name.as_str()))?;
        let colors = files.swap_remove(colors).1;
        background = files.into_iter().find_map(|(name, bytes)| {
            let (_, tiled) = BACKGROUNDS.iter().find(|(n, _)| *n == name)?;
            Some(Background { bytes, tiled: *tiled })
        });
        colors
    } else {
        bytes.to_vec()
    };
    if text.len() as u64 > MAX_PALETTE {
        return None;
    }
    let (colors, light) = colors(&palette(&String::from_utf8_lossy(&text)))?;
    Some(Theme { colors, light, background, glass: HashMap::new(), paper: None })
}

impl Theme {
    fn card(&self) -> Card {
        let of = |key: u32| self.colors.get(&key).copied().unwrap_or(key);
        Card { paper: of(t::BACKDROP), incoming: of(t::IN_BG), outgoing: of(t::OUT_GRAPHITE), accent: of(t::ACCENT) }
    }
}

// ---- папка тем ----

fn read(path: &Path) -> Option<Vec<u8>> {
    let size = std::fs::metadata(path).ok()?.len();
    (size <= MAX_FILE).then(|| std::fs::read(path).ok())?
}

fn shown(file: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    stem.to_string()
}

fn rescan() {
    let Some(dir) = DIR.get() else { return };
    let mut found: Vec<Saved> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let file = entry.file_name().into_string().ok().filter(|f| is_theme_file(f))?;
            let theme = parse(&read(&entry.path())?)?;
            Some(Saved { name: shown(&file), card: theme.card(), file })
        })
        .collect();
    found.sort_by_key(|s| s.name.to_lowercase());
    if let Ok(mut list) = LIST.write() {
        *list = found;
    }
}

pub fn load(data: &Path, chosen: &str) {
    let _ = DIR.set(data.join("themes"));
    rescan();
    activate(chosen);
}

pub fn list() -> Vec<Saved> {
    LIST.read().map(|l| l.clone()).unwrap_or_default()
}

/// Копирует тему к себе и возвращает имя, под которым она лежит. Та же самая не плодит копий.
pub fn import(name: &str, bytes: &[u8]) -> Option<String> {
    parse(bytes)?;
    let dir = DIR.get()?;
    let name = Path::new(name).file_name()?.to_str()?;
    let (stem, kind) = name.rsplit_once('.')?;
    let kind = KINDS.iter().find(|k| kind.eq_ignore_ascii_case(k))?;
    let stem: String = stem.chars().map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).take(60).collect();
    let stem = stem.trim().trim_matches('.');
    let stem = if stem.is_empty() { "theme" } else { stem };
    std::fs::create_dir_all(dir).ok()?;
    let file = (1..100)
        .map(|n| if n == 1 { format!("{stem}.{kind}") } else { format!("{stem} {n}.{kind}") })
        .find(|file| {
            let path = dir.join(file);
            !path.exists() || read(&path).is_some_and(|old| old == bytes)
        })?;
    crate::atomic::write(&dir.join(&file), bytes).ok()?;
    rescan();
    Some(file)
}

pub fn remove(file: &str) {
    if current() == file {
        activate("");
    }
    if let Some(dir) = DIR.get().filter(|_| is_theme_file(file) && Path::new(file).file_name().is_some_and(|n| n == file)) {
        let _ = std::fs::remove_file(dir.join(file));
        rescan();
    }
}

/// Узор `tiled.*` разложен по целому экрану: растягивать его нельзя.
fn lay_out(tile: &[u8]) -> Option<Vec<u8>> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(tile)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 << 20);
    reader.limits(limits);
    let tile = reader.decode().ok()?.to_rgba8();
    let (w, h) = tile.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let wall = image::RgbaImage::from_fn(2560, 1600, |x, y| *tile.get_pixel(x % w, y % h));
    let mut out = std::io::Cursor::new(Vec::new());
    wall.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// Картинка фона темы файлом: её показывает список сообщений.
fn write_background(file: &str, background: &Background) -> Option<PathBuf> {
    let dir = DIR.get()?.join("backgrounds");
    std::fs::create_dir_all(&dir).ok()?;
    let (bytes, kind) = if background.tiled {
        (lay_out(&background.bytes)?, "png")
    } else {
        (background.bytes.clone(), if background.bytes.starts_with(b"\x89PNG") { "png" } else { "jpg" })
    };
    // Имя меняется вместе с содержимым: показанная картинка запоминается по пути.
    let mark = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    let path = dir.join(format!("{} {mark:016x}.{kind}", shown(file)));
    if !path.exists() {
        crate::atomic::write(&path, &bytes).ok()?;
    }
    Some(path)
}

/// Включает тему из папки; пустое имя или негодный файл — обычные цвета.
pub fn activate(file: &str) -> bool {
    let next = match glass::variant(file) {
        Some(variant) => Some(Active { file: file.to_string(), theme: variant.theme(), background: None }),
        None => DIR.get().filter(|_| !file.is_empty()).and_then(|dir| {
            let theme = parse(&read(&dir.join(file))?)?;
            let background = theme.background.as_ref().and_then(|b| write_background(file, b));
            Some(Active { file: file.to_string(), theme, background })
        }),
    };
    let on = next.is_some();
    if let Ok(mut active) = ACTIVE.write() {
        *active = next;
    }
    ON.store(on, Ordering::Relaxed);
    on
}

/// Имя включённой темы; пусто — ни одной.
pub fn current() -> String {
    ACTIVE.read().ok().and_then(|a| a.as_ref().map(|a| a.file.clone())).unwrap_or_default()
}

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Чем включённая тема заменяет цвет `graphite`.
pub fn color(graphite: u32) -> Option<u32> {
    if !on() {
        return None;
    }
    ACTIVE.read().ok()?.as_ref()?.theme.colors.get(&graphite).copied()
}

/// Светлая ли включённая тема; `None` — темы нет.
pub fn light() -> Option<bool> {
    if !on() {
        return None;
    }
    ACTIVE.read().ok()?.as_ref().map(|a| a.theme.light)
}

/// Полупрозрачный цвет вместо `graphite`, если включено стекло.
pub fn see_through(graphite: u32) -> Option<(u32, f32)> {
    if !on() {
        return None;
    }
    ACTIVE.read().ok()?.as_ref()?.theme.glass.get(&graphite).copied()
}

/// Фон окна под стеклом; `None` — стекла нет.
pub fn paper() -> Option<glass::Paper> {
    if !on() {
        return None;
    }
    ACTIVE.read().ok()?.as_ref()?.theme.paper
}

pub fn background() -> Option<PathBuf> {
    if !on() {
        return None;
    }
    ACTIVE.read().ok()?.as_ref()?.background.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "// Autor: someone\nwindowBg: #111111; // white\nwindowFg: #dddddd;\n/* block; */\nboxBg: windowBg;\nshadowFg: #00000018;\nmsgOutBg: #ffffff;\nhistoryTextOutFg: #ffffff;\nbroken: nothing;\n";

    #[test]
    fn reads_colours_references_and_alpha() {
        let p = palette(SAMPLE);
        assert_eq!(p["windowBg"], (0x111111, 255));
        assert_eq!(p["boxBg"], p["windowBg"]);
        assert_eq!(p["shadowFg"], (0, 0x18));
        assert!(!p.contains_key("broken"));
        assert_eq!(mix(0, 0xffffff, 0.5), 0x808080);
    }

    #[test]
    fn a_theme_stays_readable() {
        let theme = parse(SAMPLE.as_bytes()).unwrap();
        assert!(!theme.light);
        let of = |key| theme.colors[&key];
        assert_eq!(of(t::BACKDROP), 0x111111);
        // Белый текст на белом пузыре заменён.
        assert!(contrast(of(t::OUT_TEXT), of(t::OUT_GRAPHITE)) > 4.5);
        // Панели не сливаются с фоном, даже когда тема их не различает.
        assert_ne!(of(t::PANEL), of(t::BACKDROP));
        assert!(parse(b"nothing here").is_none());
    }

    /// Архив из одного файла без сжатия и одного со сжатием.
    fn zip(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
        use std::io::Write as _;
        let (mut out, mut list) = (Vec::new(), Vec::new());
        for (name, data, deflate) in files {
            let packed = if *deflate {
                let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                e.write_all(data).unwrap();
                e.finish().unwrap()
            } else {
                data.to_vec()
            };
            let at = out.len() as u32;
            let method: u16 = if *deflate { 8 } else { 0 };
            out.extend_from_slice(b"PK\x03\x04");
            out.extend_from_slice(&[20, 0, 0, 0]);
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&[0; 8]);
            out.extend_from_slice(&(packed.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&[0; 2]);
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&packed);
            list.extend_from_slice(b"PK\x01\x02");
            list.extend_from_slice(&[20, 0, 20, 0, 0, 0]);
            list.extend_from_slice(&method.to_le_bytes());
            list.extend_from_slice(&[0; 8]);
            list.extend_from_slice(&(packed.len() as u32).to_le_bytes());
            list.extend_from_slice(&(data.len() as u32).to_le_bytes());
            list.extend_from_slice(&(name.len() as u16).to_le_bytes());
            list.extend_from_slice(&[0; 12]);
            list.extend_from_slice(&at.to_le_bytes());
            list.extend_from_slice(name.as_bytes());
        }
        let (at, len, n) = (out.len() as u32, list.len() as u32, files.len() as u16);
        out.extend_from_slice(&list);
        out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&at.to_le_bytes());
        out.extend_from_slice(&[0; 2]);
        out
    }

    #[test]
    fn a_tdesktop_theme_is_a_zip_with_colours_and_a_background() {
        let file = zip(&[("colors.tdesktop-theme", SAMPLE.as_bytes(), true), ("tiled.png", b"picture", false)]);
        let theme = parse(&file).unwrap();
        let background = theme.background.unwrap();
        assert!(background.tiled && background.bytes == b"picture");
        assert!(unzip(&file, &["tiled.png"], 3).is_none(), "слишком большой файл не читается");
        assert!(parse(&file[..40]).is_none());
    }
}
