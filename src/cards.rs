//! Контакт, место и кубик: то, что в переписке лежит карточкой, а не файлом.

use crate::lang::tr;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Card {
    /// `user` 0 — у этого номера нет Telegram.
    Contact { name: String, phone: String, user: i64 },
    /// `until` — до какого времени место обновляется само; 0 — это просто точка.
    Place { place: Place, until: i64 },
    /// Кубик, мяч, автомат: что выпало, решает сервер.
    Dice { emoji: String, value: i32 },
    Todo(crate::todo::Todo),
}

/// Точка на карте; у заведения есть название, адрес и номер в справочнике.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Place {
    pub lat: f64,
    pub lon: f64,
    pub title: String,
    pub address: String,
    pub provider: String,
    pub venue: String,
    pub venue_type: String,
}

#[derive(Clone, Debug)]
pub enum Request {
    Contact { chat: i64, reply_to: Option<i32>, user: i64 },
    Place { chat: i64, reply_to: Option<i32>, place: Place },
    Dice { chat: i64, reply_to: Option<i32>, emoji: &'static str },
    /// Заведения рядом с точкой; пустой `query` — просто ближайшие.
    Nearby { lat: f64, lon: f64, query: String },
}

#[derive(Clone, Debug)]
pub enum Reply {
    Nearby { query: String, list: Vec<Place> },
}

impl Card {
    /// Одной строкой: список чатов, ответ, уведомление.
    pub fn line(&self) -> String {
        match self {
            Self::Contact { name, .. } if name.is_empty() => tr("Контакт", "Contact").into(),
            Self::Contact { name, .. } => tf!("Контакт: {name}", "Contact: {name}"),
            Self::Place { until, .. } if *until > 0 => tr("Трансляция геопозиции", "Live location").into(),
            Self::Place { place, .. } if !place.title.is_empty() => tf!("Место: {}", "Place: {}", place.title),
            Self::Place { .. } => tr("Геопозиция", "Location").into(),
            Self::Dice { emoji, .. } => emoji.clone(),
            Self::Todo(t) => format!("☑️ {}", t.title),
        }
    }
}

impl Place {
    pub fn point(lat: f64, lon: f64) -> Self {
        Self { lat, lon, ..Self::default() }
    }

    /// Где это на карте в браузере.
    pub fn url(&self) -> String {
        format!("https://maps.google.com/maps?q={:.6},{:.6}&z=16", self.lat, self.lon)
    }

    pub fn coordinates(&self) -> String {
        format!("{:.5}, {:.5}", self.lat, self.lon)
    }
}

/// То, что Telegram превращает в случайный результат.
pub const DICE: [&str; 6] = ["🎲", "🎯", "🏀", "⚽", "🎳", "🎰"];

/// Сообщение из одного такого эмодзи — это бросок, как во всех приложениях Telegram.
pub fn dice(text: &str) -> Option<&'static str> {
    let bare = text.trim().trim_end_matches('\u{fe0f}');
    DICE.into_iter().find(|d| *d == bare)
}

/// Три барабана автомата: значение сервера — это три цифры по основанию 4, левая младшая.
pub fn slots(value: i32) -> Option<[&'static str; 3]> {
    let v = usize::try_from(value).ok()?.checked_sub(1).filter(|v| *v < 64)?;
    let face = |shift: usize| ["BAR", "🍇", "🍋", "7"][(v >> shift) & 3];
    Some([face(0), face(2), face(4)])
}

fn point(lat: &str, lon: &str) -> Option<(f64, f64)> {
    let (lat, lon) = (lat.trim().parse::<f64>().ok()?, lon.trim().parse::<f64>().ok()?);
    (lat.is_finite() && lon.is_finite() && lat.abs() <= 90. && lon.abs() <= 180.).then_some((lat, lon))
}

/// Начало строки, похожее на число.
fn number(s: &str) -> &str {
    let end = s.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))).unwrap_or(s.len());
    s[..end].trim_end_matches(['.', '-', '+'])
}

/// Два числа через запятую в начале `s`.
fn pair(s: &str) -> Option<(f64, f64)> {
    let first = number(s);
    let rest = s[first.len()..].trim_start_matches(' ');
    let rest = rest.strip_prefix(',').or_else(|| rest.strip_prefix('/')).unwrap_or(rest).trim_start();
    point(first, number(rest))
}

/// Координаты («55.75, 37.61») или ссылка на карту Google, Яндекса, Apple и OpenStreetMap.
pub fn parse_place(text: &str) -> Option<(f64, f64)> {
    let text = text.trim().replace("%2C", ",").replace("%2c", ",");
    let lower = text.to_lowercase();
    if let Some(rest) = lower.strip_prefix("geo:") {
        return pair(rest);
    }
    if !lower.contains("://") && !lower.contains('/') {
        // Весь текст должен быть координатами: «12, 5 минут» — это не место.
        let clean = !text.is_empty() && text.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | ',' | ' '));
        return pair(&text).filter(|_| clean && text.contains('.'));
    }
    let after = |key: &str| {
        let at = lower.find(&format!("?{key}=")).or_else(|| lower.find(&format!("&{key}=")))?;
        Some(&lower[at + key.len() + 2..])
    };
    // У Яндекса сначала долгота.
    if lower.contains("yandex.") {
        return ["pt", "ll"].into_iter().find_map(|key| pair(after(key)?)).and_then(|(lon, lat)| point(&lat.to_string(), &lon.to_string()));
    }
    if let (Some(lat), Some(lon)) = (after("mlat"), after("mlon")) {
        return point(number(lat), number(lon));
    }
    if let Some(at) = lower.find("#map=") {
        let (_, rest) = lower[at + 5..].split_once('/')?;
        return pair(rest);
    }
    // У ссылки на место точная точка лежит в «!3d…!4d…», а после «@» — середина экрана.
    if let Some((lat, lon)) = lower.rfind("!3d").and_then(|at| lower[at + 3..].split_once("!4d")) {
        return point(number(lat), number(lon));
    }
    ["q", "query", "ll", "coordinate"].into_iter().find_map(|key| pair(after(key)?)).or_else(|| pair(&lower[lower.find('@')? + 1..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_read_from_text_and_links() {
        let near = |text: &str, want: Option<(f64, f64)>| assert_eq!(parse_place(text), want, "{text}");
        near("55.7520, 37.6175", Some((55.752, 37.6175)));
        near("-33.86 151.2", Some((-33.86, 151.2)));
        near("https://www.google.com/maps/@44.8125,20.4612,15z", Some((44.8125, 20.4612)));
        near("https://www.google.com/maps/place/X/@44.0,20.0,15z/data=!3d44.8167!4d20.4567", Some((44.8167, 20.4567)));
        near("https://maps.google.com/?q=44.8125%2C20.4612", Some((44.8125, 20.4612)));
        near("https://yandex.ru/maps/?ll=37.6175%2C55.7520&z=12", Some((55.752, 37.6175)));
        near("https://www.openstreetmap.org/?mlat=44.8125&mlon=20.4612", Some((44.8125, 20.4612)));
        near("https://www.openstreetmap.org/#map=16/44.8125/20.4612", Some((44.8125, 20.4612)));
        near("https://maps.apple.com/?ll=44.8125,20.4612", Some((44.8125, 20.4612)));
        near("geo:44.8,20.4", Some((44.8, 20.4)));
        for bad in ["", "привет", "12, 5 минут", "95.0, 10.0", "10.0, 190.0", "10.0", "https://example.com/a", "3, 4"] {
            near(bad, None);
        }
    }

    #[test]
    fn only_a_lone_emoji_is_a_throw() {
        assert_eq!(dice(" 🎲 "), Some("🎲"));
        assert_eq!(dice("⚽\u{fe0f}"), Some("⚽"));
        assert_eq!(dice("🎲🎲"), None);
        assert_eq!(dice("🙂"), None);
    }

    #[test]
    fn the_slot_machine_reads_like_in_telegram() {
        assert_eq!(slots(1), Some(["BAR", "BAR", "BAR"]));
        assert_eq!(slots(64), Some(["7", "7", "7"]));
        assert_eq!(slots(22), Some(["🍇", "🍇", "🍇"]));
        assert_eq!(slots(0), None);
        assert_eq!(slots(65), None);
    }

    #[test]
    fn a_card_has_a_line() {
        let place = Card::Place { place: Place { title: "Кафе".into(), ..Place::point(1., 2.) }, until: 0 };
        assert!(place.line().contains("Кафе"));
        assert_eq!(Card::Dice { emoji: "🎯".into(), value: 3 }.line(), "🎯");
    }
}
