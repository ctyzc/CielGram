//! Окна «Новый контакт», «Отправить контакт» и «Геопозиция»: открыто всегда одно.

use gpui_kit::*;

use super::{Cielgram, cards, contact, mac, motion, todo};
use crate::theme;

#[derive(Clone)]
pub(super) enum Sheet {
    /// Имя и телефон контакта.
    Person(contact::Form),
    /// Чей контакт отправить в чат.
    Pick { chat: i64, find: contact::Line },
    /// Какое место отправить.
    Place(cards::PlaceForm),
    /// Новый список задач или правка старого.
    Todo(todo::Form),
}

/// Окно по центру поверх затемнения.
pub(super) fn modal(card: Div, shown: f32) -> AnyElement {
    deferred(mac::overlay_at(card, shown)).with_priority(8).into_any_element()
}

impl Cielgram {
    pub(super) fn close_sheet(&mut self, cx: &mut Context<Self>) {
        self.sheet = None;
        cx.notify();
    }

    /// Esc: окно, в котором уже что-то набрали, само не закрывается.
    pub(super) fn sheet_escape(&mut self, cx: &App) -> bool {
        let Some(sheet) = &self.sheet else { return false };
        let keep = match sheet {
            Sheet::Person(form) => form.touched(cx),
            Sheet::Todo(form) => form.touched(cx),
            Sheet::Pick { .. } | Sheet::Place(_) => false,
        };
        if !keep {
            self.sheet = None;
        }
        true
    }

    pub(super) fn sheet_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        // Отправка относится к чату, из которого окно открыли.
        let chat = match &self.sheet {
            Some(Sheet::Pick { chat, .. }) => Some(*chat),
            Some(Sheet::Place(form)) => Some(form.chat),
            Some(Sheet::Todo(form)) => Some(form.chat),
            _ => None,
        };
        if chat.is_some() && chat != self.selected {
            self.sheet = None;
        }
        let now = self.sheet.clone();
        let (sheet, shown, open) = self.motion.sheet.sample("sheet", now, theme::BOX, window, cx)?;
        let view = match sheet {
            Sheet::Person(form) => self.person_view(&form, cx),
            Sheet::Pick { chat, find } => self.pick_view(chat, &find, cx),
            Sheet::Todo(form) => self.todo_view(&form, cx),
            Sheet::Place(form) => self.place_view(&form, cx),
        };
        Some(motion::layer(modal(view, shown), open))
    }
}
