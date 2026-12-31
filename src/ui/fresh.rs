//! Какая сборка открыта и строка «вышла новая» над списком чатов. Сама проверка
//! и карточка обновления — в `Updates`.

use gpui_kit::{assets::IconName, *};

use super::{Cielgram, mac, touch::Touch as _};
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
