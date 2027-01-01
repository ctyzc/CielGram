//! Списки задач: данные, правила и проверка формы. Про grammers и GPUI не знает.

use crate::lang::tr;

/// Ограничения Telegram.
pub const TITLE_MAX: usize = 32;
pub const ITEM_MAX: usize = 64;
pub const ITEMS_MAX: usize = 30;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Todo {
    pub title: String,
    pub items: Vec<Item>,
    /// Дописывать задачи могут и остальные.
    pub append: bool,
    /// Отмечать задачи могут и остальные.
    pub complete: bool,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: i32,
    pub text: String,
    /// Кто выполнил; 0 — ещё никто.
    pub by: i64,
}

/// Чем занята форма.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    New,
    /// Дописать задачи в список этого сообщения.
    Append(i32),
    Edit(i32),
}

#[derive(Clone, Debug)]
pub enum Request {
    /// Отмечать и создавать списки Telegram даёт не всем.
    Rights,
    Mark { chat: i64, id: i32, item: i32, done: bool },
    Append { chat: i64, id: i32, items: Vec<Item> },
    Edit { chat: i64, id: i32, todo: Todo },
    Create { chat: i64, reply_to: Option<i32>, todo: Todo },
}

#[derive(Clone, Debug)]
pub enum Reply {
    Rights(bool),
    /// Отметка не прошла: возвращаем, как было.
    Unmarked { chat: i64, id: i32, item: i32, done: bool, error: String },
    /// Форма отправлена или отклонена.
    Saved { chat: i64, error: Option<String> },
}

impl Todo {
    pub fn done(&self) -> usize {
        self.items.iter().filter(|i| i.by != 0).count()
    }

    /// Отметка одной задачи; `false` — такой задачи нет.
    pub fn mark(&mut self, item: i32, by: i64) -> bool {
        let found = self.items.iter_mut().find(|i| i.id == item);
        found.map(|i| i.by = by).is_some()
    }

    /// Сколько задач ещё поместится.
    pub fn room(&self) -> usize {
        ITEMS_MAX.saturating_sub(self.items.len())
    }

    /// Номер для следующей новой задачи.
    pub fn next_id(&self) -> i32 {
        self.items.iter().map(|i| i.id).max().unwrap_or(0) + 1
    }

    /// Убирает пустые строки, раздаёт номера новым задачам (у них 0) и проверяет правила Telegram.
    /// `next` — с какого номера нумеровать, `room` — сколько задач можно отправить.
    pub fn checked(mut self, titled: bool, next: i32, room: usize) -> Result<Self, &'static str> {
        self.title = self.title.trim().to_string();
        for i in &mut self.items {
            i.text = i.text.trim().to_string();
        }
        self.items.retain(|i| !i.text.is_empty());
        let mut next = next.max(self.next_id());
        for i in self.items.iter_mut().filter(|i| i.id == 0) {
            i.id = next;
            next += 1;
        }
        if titled && self.title.is_empty() {
            return Err(tr("Напишите название списка", "Write the title of the list"));
        }
        if self.title.chars().count() > TITLE_MAX {
            return Err(tr("Название не длиннее 32 знаков", "The title is at most 32 characters"));
        }
        if self.items.is_empty() {
            return Err(tr("Нужна хотя бы одна задача", "At least one task is needed"));
        }
        if self.items.iter().any(|i| i.text.chars().count() > ITEM_MAX) {
            return Err(tr("Задача не длиннее 64 знаков", "A task is at most 64 characters"));
        }
        if self.items.len() > room {
            return Err(tr("В списке не больше 30 задач", "A list has at most 30 tasks"));
        }
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn todo(items: &[(i32, &str)]) -> Todo {
        let items = items.iter().map(|(id, text)| Item { id: *id, text: (*text).into(), by: 0 }).collect();
        Todo { title: " Дом ".into(), items, ..Todo::default() }
    }

    #[test]
    fn empty_lines_go_away_and_new_tasks_get_fresh_numbers() {
        let t = todo(&[(2, "a"), (5, "  "), (0, " b "), (0, ""), (0, "c")]).checked(true, 6, ITEMS_MAX).unwrap();
        assert_eq!(t.title, "Дом");
        assert_eq!(t.items.iter().map(|i| (i.id, i.text.as_str())).collect::<Vec<_>>(), [(2, "a"), (6, "b"), (7, "c")]);
    }

    #[test]
    fn telegram_limits_are_checked_before_sending() {
        assert!(todo(&[(0, " ")]).checked(true, 1, ITEMS_MAX).is_err());
        assert!(todo(&[(0, &"я".repeat(ITEM_MAX))]).checked(true, 1, ITEMS_MAX).is_ok());
        assert!(todo(&[(0, &"я".repeat(ITEM_MAX + 1))]).checked(true, 1, ITEMS_MAX).is_err());
        assert!(todo(&[(0, "a"), (0, "b")]).checked(true, 1, 1).is_err());
        assert!(Todo { title: String::new(), ..todo(&[(0, "a")]) }.checked(true, 1, 9).is_err());
        assert!(Todo { title: String::new(), ..todo(&[(0, "a")]) }.checked(false, 1, 9).is_ok());
    }

    #[test]
    fn a_mark_is_set_and_taken_back() {
        let mut t = todo(&[(1, "a"), (2, "b")]);
        assert!(t.mark(2, 7));
        assert_eq!((t.done(), t.items[1].by), (1, 7));
        assert!(t.mark(2, 0) && !t.mark(9, 7));
        assert_eq!((t.done(), t.room(), t.next_id()), (0, 28, 3));
    }
}
