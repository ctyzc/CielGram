//! Папки с чатами: что можно попросить у Telegram. Сама папка — `model::Folder`.

use crate::{lang::tr, model::Folder};

/// Длиннее название Telegram не примет.
pub const TITLE: usize = 12;

#[derive(Clone, Debug)]
pub enum Request {
    /// Готовые папки от Telegram и включены ли метки папок в списке.
    Load,
    /// `id` 0 — новая.
    Save(Folder),
    Delete(i32),
    /// Новый порядок папок.
    Order(Vec<i32>),
    /// Названия папок у чатов в общем списке (Premium).
    Tags(bool),
}

#[derive(Clone, Debug)]
pub enum Reply {
    Suggested(Vec<(Folder, String)>),
    Tags(bool),
    Saved,
    Failed(String),
}

/// Почему такую папку не сохранить; `None` — можно.
pub fn problem(f: &Folder) -> Option<&'static str> {
    if f.title.trim().is_empty() {
        return Some(tr("Назовите папку", "Name the folder"));
    }
    if f.title.trim().chars().count() > TITLE {
        return Some(tr("Название не длиннее 12 знаков", "The name can be up to 12 characters long"));
    }
    if f.include.is_empty() && !by_kind(f) {
        return Some(tr("Добавьте в папку хотя бы один чат или вид чатов", "Add at least one chat or chat type"));
    }
    None
}

/// Есть ли правило по виду чатов.
pub fn by_kind(f: &Folder) -> bool {
    f.contacts || f.non_contacts || f.groups || f.broadcasts || f.bots
}

/// «Контакты, группы, 3 чата» для списка папок.
pub fn summary(f: &Folder) -> String {
    let mut parts: Vec<String> = [
        (f.contacts, tr("контакты", "contacts")),
        (f.non_contacts, tr("не контакты", "non-contacts")),
        (f.groups, tr("группы", "groups")),
        (f.broadcasts, tr("каналы", "channels")),
        (f.bots, tr("боты", "bots")),
    ]
    .into_iter()
    .filter(|p| p.0)
    .map(|p| p.1.to_string())
    .collect();
    if !f.include.is_empty() {
        let n = f.include.len();
        parts.push(tf!("чатов: {n}", "chats: {n}"));
    }
    parts.join(", ")
}

/// Переставляет строку списка на шаг.
pub fn moved(ids: &[i32], id: i32, up: bool) -> Option<Vec<i32>> {
    let at = ids.iter().position(|x| *x == id)?;
    let to = if up { at.checked_sub(1)? } else { Some(at + 1).filter(|t| *t < ids.len())? };
    let mut out = ids.to_vec();
    out.swap(at, to);
    Some(out)
}

pub fn explain(error: &str) -> String {
    let known = [
        ("DIALOG_FILTERS_TOO_MUCH", tr("папок уже слишком много", "there are too many folders already")),
        ("FILTER_INCLUDE_EMPTY", tr("в папке должен быть хотя бы один чат", "a folder needs at least one chat")),
        ("FILTER_INCLUDE_TOO_MUCH", tr("в папке слишком много чатов", "too many chats in the folder")),
        ("FILTER_TITLE_EMPTY", tr("назовите папку", "name the folder")),
    ];
    known.iter().find(|(code, _)| error.contains(code)).map_or_else(|| crate::account::explain(error), |(_, text)| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_needs_a_name_and_chats() {
        let mut f = Folder::default();
        assert!(problem(&f).is_some());
        f.title = "Учёба".into();
        assert!(problem(&f).is_some());
        f.groups = true;
        assert!(problem(&f).is_none());
        f.title = "Очень длинное название".into();
        assert!(problem(&f).is_some());
        f.include = vec![1, 2];
        assert_eq!(summary(&f), "группы, чатов: 2");
    }

    #[test]
    fn rows_move_by_one_step() {
        assert_eq!(moved(&[1, 2, 3], 2, true), Some(vec![2, 1, 3]));
        assert_eq!(moved(&[1, 2, 3], 2, false), Some(vec![1, 3, 2]));
        assert_eq!(moved(&[1, 2, 3], 1, true), None);
        assert_eq!(moved(&[1, 2, 3], 3, false), None);
        assert_eq!(moved(&[1], 9, true), None);
    }
}
