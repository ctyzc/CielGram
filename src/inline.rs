//! Боты прямо в поле ввода («@gif котик»), поиск GIF и стикеры к набранному эмодзи.

use crate::model::Sticker;

#[derive(Clone, Debug)]
pub enum Request {
    /// Спросить бота. Непустой `offset` — следующая часть того же ответа.
    Ask { chat: i64, bot: String, query: String, offset: String },
    /// Отправить выбранное от своего имени, «через бота».
    Send { chat: i64, reply_to: Option<i32>, query_id: i64, id: String },
    Gifs { query: String, offset: String },
    Stickers { emoji: String },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    /// Номер ответа, из которого это взято: у каждой части он свой.
    pub query_id: i64,
    pub id: String,
    pub title: String,
    pub note: String,
    /// Картинка: приходит следом тем же путём, что и картинки стикеров.
    pub thumb: Option<i64>,
}

/// Ответ бота.
#[derive(Clone, Debug, Default)]
pub struct Found {
    /// Плиткой, а не строками.
    pub gallery: bool,
    pub items: Vec<Item>,
    /// С чего продолжить; пусто — это всё.
    pub next: String,
    /// Кнопка «открыть бота»: надпись и параметр запуска.
    pub switch: Option<(String, String)>,
}

#[derive(Clone, Debug)]
pub enum Reply {
    /// `None` — бот так не умеет или это не бот.
    Found { chat: i64, bot: String, query: String, offset: String, found: Option<Found> },
    Gifs { query: String, offset: String, list: Vec<Sticker>, next: String },
    Stickers { emoji: String, list: Vec<Sticker> },
}

/// «@бот запрос» с самого начала поля: имя бота и то, что после него.
pub fn asked(text: &str) -> Option<(&str, &str)> {
    let (bot, query) = text.strip_prefix('@')?.split_once(' ')?;
    let name = bot.len() >= 3 && bot.len() <= 32 && bot.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    // Запрос длиннее 256 знаков Telegram не примет, а перенос строки — это уже обычный текст.
    (name && !query.contains('\n') && query.chars().count() <= 256).then_some((bot, query.trim()))
}

/// Следующая часть дописывается к прежней, повторы отбрасываются.
pub fn extend(old: &mut Found, more: Found) {
    let known: std::collections::HashSet<String> = old.items.iter().map(|i| i.id.clone()).collect();
    old.items.extend(more.items.into_iter().filter(|i| !known.contains(&i.id)));
    old.next = more.next;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bot_is_asked_only_from_the_start_of_the_field() {
        assert_eq!(asked("@gif котик"), Some(("gif", "котик")));
        assert_eq!(asked("@gif "), Some(("gif", "")));
        assert_eq!(asked("@gif"), None);
        assert_eq!(asked("привет @gif котик"), None);
        assert_eq!(asked("@я тут"), None);
        assert_eq!(asked("@vid одна\nдве"), None);
    }

    #[test]
    fn the_next_page_is_added_without_repeats() {
        let item = |id: &str| Item { id: id.into(), ..Item::default() };
        let page = |ids: &[&str], next: &str| Found { items: ids.iter().map(|i| item(i)).collect(), next: next.into(), ..Found::default() };
        let mut found = page(&["a", "b"], "2");
        extend(&mut found, page(&["b", "c"], "3"));
        assert_eq!((found.items.len(), found.next.as_str()), (3, "3"));
    }
}
