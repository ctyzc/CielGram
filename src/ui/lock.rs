//! Экран код-пароля вместо окна программы.

use gpui_kit::{
    assets::IconName,
    component::input::{InputEvent, InputState},
    *,
};

use super::{accounts::Shell, mac};
use crate::{
    lang::tr,
    passcode,
    theme::{self, c},
};

pub(super) struct Lock {
    input: Entity<InputState>,
    note: Option<String>,
    /// Поле уже получило клавиши на этом экране.
    focused: bool,
}

impl Lock {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Код-пароль", "Passcode")).masked(true));
        cx.subscribe_in(&input, window, |this: &mut Shell, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => this.try_unlock(window, cx),
            // Очистка поля после неверного кода не должна стереть и объяснение.
            InputEvent::Change if !this.lock.input.read(cx).value().is_empty() => {
                this.lock.note = None;
                cx.notify();
            }
            _ => {}
        })
        .detach();
        // Следит, не пора ли закрыть. Пять секунд точности хватает.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
                let alive = this.update(cx, |this, cx| {
                    if passcode::watch() {
                        this.now_locked(cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.observe_keystrokes(|this, ev, _, cx| {
            let m = &ev.keystroke.modifiers;
            if ev.keystroke.key == "l" && m.control && !m.alt && !m.shift && passcode::on() && !passcode::locked() {
                passcode::lock();
                this.now_locked(cx);
            }
        })
        .detach();
        Self { input, note: None, focused: false }
    }
}

impl Shell {
    fn now_locked(&mut self, cx: &mut Context<Self>) {
        self.lock.focused = false;
        if let Some(view) = self.screen() {
            // Мини-приложение и окошки уведомлений — отдельные окна, замок их не накрыл бы.
            view.update(cx, |view, cx| {
                view.close_mini_app();
                view.keep_draft(cx);
                view.titled.clear();
            });
            super::toast::dismiss_all(cx);
        }
        cx.refresh_windows();
        cx.notify();
    }

    fn try_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let code = self.lock.input.read(cx).value().to_string();
        if code.is_empty() {
            return;
        }
        self.lock.input.update(cx, |s, cx| s.set_value("", window, cx));
        self.lock.note = match passcode::unlock(&code) {
            Ok(true) => {
                self.lock.focused = false;
                None
            }
            Ok(false) => Some(tr("Неверный код", "Wrong passcode").into()),
            Err(seconds) => Some(tf!("Слишком много попыток. Подождите {seconds} с", "Too many attempts. Wait {seconds} s")),
        };
        cx.notify();
        window.refresh();
    }

    pub(super) fn lock_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        // Других полей здесь нет: клавиши всегда у кода, даже если их забрал экран под замком.
        if !self.lock.input.read(cx).focus_handle(cx).is_focused(window) {
            self.lock.input.update(cx, |s, cx| s.focus(window, cx));
        }
        if !std::mem::replace(&mut self.lock.focused, true) {
            window.set_window_title(&crate::options::title(None, 0));
        }
        div()
            .size_full()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            // За пустое место окно можно двигать, как за шапку.
            .child(div().absolute().top_0().left_0().right_0().h(px(48.)).window_control_area(WindowControlArea::Drag).child(div().p(px(20.)).child(mac::traffic_lights())))
            .child(
                div()
                    .w(px(280.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_4()
                    .child(mac::icon(IconName::Lock, 40., theme::SUB))
                    .child(div().text_size(theme::text(18.)).font_weight(FontWeight::SEMIBOLD).text_color(c(theme::FG)).child(tr("CielGram закрыт", "CielGram is locked")))
                    .child(mac::plain(&self.lock.input).bg(c(theme::PANEL)).rounded_full().px_2().py_1())
                    .child(mac::primary("lock-open", tr("Открыть", "Unlock")).w_full().on_click(cx.listener(|this, _, window, cx| this.try_unlock(window, cx))))
                    .children(self.lock.note.clone().map(|n| div().text_size(theme::text(13.)).text_color(c(theme::RED)).child(n))),
            )
    }
}
