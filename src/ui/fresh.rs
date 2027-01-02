//! Какая сборка открыта и строка «вышла новая» над списком чатов. Сама проверка
//! и карточка обновления — в `Updates`.

use gpui_kit::{assets::IconName, *};

use super::{Cielgram, mac, motion, touch::Touch as _};
use crate::{
    lang::tr,
    theme::{self, c},
};

/// «CielGram 0.2.1 (сборка 17)» мелким серым.
pub(super) fn build_label() -> Div {
    div()
        .flex_none()
        .text_center()
        .text_size(theme::text(theme::T_SECTION))
        .text_color(c(theme::SUB))
        .child(format!("CielGram {}", crate::version::text()))
}

/// Куда прячется окно обновления: на место строки над списком чатов.
const ROW: (f32, f32, f32, f32) = (18., 56., 340., 46.);

/// Большое окно «вышла новая», на полэкрана. `gone` — насколько оно уже уехало
/// влево вверх после «Не сейчас»: 0 — на месте, 1 — на месте строки.
pub(crate) fn offer<T: 'static>(
    title: String,
    hint: String,
    go: &str,
    gone: f32,
    window: &mut Window,
    cx: &mut Context<T>,
    on_go: fn(&mut T, &mut Context<T>),
    on_later: fn(&mut T, &mut Context<T>),
) -> AnyElement {
    let screen = window.viewport_size();
    let (sw, sh) = (f32::from(screen.width), f32::from(screen.height));
    let w = (sw * 0.5).clamp(360., 520.).min(sw - 24.);
    let h = (sh * 0.55).clamp(380., 480.).min(sh - 24.);
    let e = theme::ease_out_cubic(gone);
    let mix = |from: f32, to: f32| from + (to - from) * e;
    let (x, y) = (mix((sw - w) / 2., ROW.0), mix((sh - h) / 2., ROW.1));
    let inner = div()
        .w(px(w - 2.))
        .h(px(h - 2.))
        .flex_none()
        .p(px(24.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(12.))
        .opacity((1. - 2. * e).max(0.))
        .child(div().flex_1())
        .child(mac::logo())
        .child(div().text_center().text_size(theme::text(theme::T_TITLE * 1.5)).font_weight(FontWeight::BOLD).child(title))
        .child(div().text_center().text_color(c(theme::SUB)).child(hint))
        .child(div().flex_1())
        .child(mac::primary("offer-go", go).w_full().on_click(cx.listener(move |this, _, _, cx| on_go(this, cx))))
        .child(mac::link("offer-later", tr("Не сейчас", "Not now")).w_full().py(px(6.)).on_click(cx.listener(move |this, _, _, cx| on_later(this, cx))));
    let card = div()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(mix(w, ROW.2)))
        .h(px(mix(h, ROW.3)))
        .overflow_hidden()
        .occlude()
        .opacity(1. - 0.6 * e)
        .rounded(px(theme::R_PANEL))
        .bg(c(theme::BACKDROP))
        .border_1()
        .border_color(c(theme::BORDER))
        .text_size(theme::text(theme::T_SETTING))
        .text_color(c(theme::FG))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(inner);
    let dim = div().absolute().inset_0().bg(hsla(0., 0., 0., theme::scrim())).opacity(1. - e);
    // Пока уезжает, окно под ним уже можно нажимать.
    let mut whole = div().absolute().top_0().left_0().size_full();
    if gone == 0. {
        whole = whole.occlude();
    }
    let whole = whole.child(dim).child(card);
    deferred(motion::enter(whole, "update-offer", theme::BOX, |el, t| el.opacity(t))).with_priority(30).into_any_element()
}

impl Cielgram {
    /// Новая версия известна и не скрыта: строка стоит, пока не обновят или не нажмут крестик.
    pub(super) fn update_bar(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let title = self.updates.read(cx).news()?;
        Some(
            div()
                .id("update-bar")
                .flex_none()
                .mx(px(10.))
                .mt(px(4.))
                .pl(px(12.))
                .pr(px(6.))
                .py(px(5.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(px(theme::R_BUTTON))
                .bg(c(theme::DIALOG_OVER))
                .cursor_pointer()
                .wash(c(theme::DIALOG_ACTIVE))
                .on_click(cx.listener(|this, _, _, cx| this.updates.update(cx, |u, cx| u.open(cx))))
                .child(mac::icon(IconName::ArrowDown, 16., theme::FG))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().text_size(theme::text(theme::T_NAME)).font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(
                            div()
                                .truncate()
                                .text_size(theme::text(theme::T_SECTION))
                                .text_color(c(theme::SUB))
                                .child(tf!("У вас {}", "You have {}", crate::version::text())),
                        ),
                )
                .child(mac::icon_button("update-hide", IconName::Close).size(px(28.)).on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.updates.update(cx, |u, cx| u.hide(cx));
                }))),
        )
    }

    /// До входа списка чатов нет: сборка и новая версия — внизу окна.
    pub(super) fn update_corner(&self, cx: &mut Context<Self>) -> Div {
        let news = self.updates.read(cx).news();
        div()
            .absolute()
            .bottom(px(16.))
            .right(px(16.))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(build_label())
            .children(news.map(|title| {
                self.pill("update-open", &format!("{title}. {}", tr("Подробнее", "Details")), cx, |this, _, cx| {
                    this.updates.update(cx, |u, cx| u.open(cx));
                })
            }))
    }
}
