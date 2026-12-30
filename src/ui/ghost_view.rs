//! Страница «Режим призрака» в настройках.

use gpui_kit::{assets::IconName, *};

use super::{Cielgram, extras::{choice, pill}, mac};
use crate::{
    ghost::{self, Ghost, Rule, Silent},
    lang::tr,
    theme::{self, c},
};

/// «Включён», «Выключен» или «2 из 5».
pub(super) fn summary() -> String {
    let now = ghost::get();
    match now.hidden() {
        _ if now.active() => tr("Включён", "On").into(),
        0 => tr("Выключен", "Off").into(),
        n => tf!("{n} из 5", "{n} of 5"),
    }
}

impl Cielgram {
    fn ghost_changed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    pub(super) fn toggle_ghost(&mut self, cx: &mut Context<Self>) {
        ghost::toggle();
        self.ghost_changed(cx);
    }

    pub(super) fn ghost_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let now = ghost::get();
        let active = now.active();
        let toggle = |id: &'static str, label: &str, hint: &str, on: bool, set: fn(&mut Ghost, bool), cx: &mut Context<Self>| {
            mac::row()
                .id(id)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    ghost::change(|g| set(g, !on));
                    this.ghost_changed(cx);
                }))
                .child(mac::label(label, hint))
                .child(mac::switch(on))
                .into_any_element()
        };
        let rule = |i: usize, label: &str, hint: &str, now: Rule, pick: fn(&mut Ghost) -> &mut Rule, cx: &mut Context<Self>| {
            let lock = mac::icon_button_id(("ghost-lock", i), if now.locked { IconName::Lock } else { IconName::LockOpen }).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                ghost::change(|g| pick(g).locked = !now.locked);
                this.ghost_changed(cx);
            }));
            mac::row()
                .id(("ghost-rule", i))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    ghost::change(|g| pick(g).on = !now.on);
                    this.ghost_changed(cx);
                }))
                .child(mac::label(label, hint))
                .child(div().flex().items_center().gap_2().child(lock).child(mac::switch(now.on)))
                .into_any_element()
        };
        let mut out = vec![mac::card(vec![mac::row()
            .id("ghost-all")
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| this.toggle_ghost(cx)))
            .child(mac::label(tr("Режим призрака", "Ghost mode"), tr("Включает и выключает всё ниже, кроме запертого замком", "Turns everything below on and off, except what is locked")))
            .child(mac::switch(active))
            .into_any_element()])
        .into_any_element()];
        out.push(mac::section_title(tr("Что скрывать", "What to hide")).into_any_element());
        out.push(
            mac::card(vec![
                rule(0, tr("Прочтение сообщений", "Read receipts"), tr("Собеседник не видит, что вы прочитали", "Others do not see that you have read their messages"), now.reads, |g| &mut g.reads, cx),
                rule(1, tr("Просмотр историй", "Story views"), tr("Автор не видит вас среди посмотревших", "The author does not see you among the viewers"), now.stories, |g| &mut g.stories, cx),
                rule(2, tr("«В сети»", "“Online”"), tr("Пока вы читаете, статус не меняется", "Your status does not change while you read"), now.online, |g| &mut g.online, cx),
                rule(3, tr("«Печатает…» и отправку файлов", "“Typing…” and file sending"), "", now.typing, |g| &mut g.typing, cx),
                rule(4, tr("Сразу уходить из сети", "Go offline at once"), tr("Отправка сообщения всё равно показывает вас в сети. Программа тут же просит Telegram это убрать", "Sending a message still shows you online. The app asks Telegram to undo that right away"), now.offline, |g| &mut g.offline, cx),
            ])
            .into_any_element(),
        );
        if !now.online.on || !now.typing.on {
            out.push(mac::note(tr("Где переключатель выключен, собеседники видят это, как в обычном Telegram.", "Where a switch is off, others see it, as in ordinary Telegram.")).into_any_element());
        }
        out.push(mac::section_title(tr("Поведение", "Behaviour")).into_any_element());
        let silent = [(Silent::Never, tr("Никогда", "Never")), (Silent::InGhost, tr("В режиме призрака", "In ghost mode")), (Silent::Always, tr("Всегда", "Always"))]
            .into_iter()
            .enumerate()
            .map(|(i, (value, name))| {
                pill(("ghost-silent", i), name, now.silent == value).on_click(cx.listener(move |this, _, _, cx| {
                    ghost::change(|g| g.silent = value);
                    this.ghost_changed(cx);
                }))
            })
            .collect();
        out.push(
            mac::card(vec![
                toggle("ghost-action", tr("Читать при ответе", "Read on interact"), tr("Ответили или поставили реакцию — чат отмечается прочитанным", "Replying or reacting marks the chat as read"), now.read_on_action, |g, v| g.read_on_action = v, cx),
                toggle("ghost-later", tr("Отправлять с задержкой", "Schedule messages"), tr("В режиме призрака сообщения уходят отложенными секунд на 12: так вы не появляетесь в сети", "In ghost mode messages are scheduled about 12 seconds ahead, so you do not appear online"), now.schedule, |g, v| g.schedule = v, cx),
                choice(tr("Отправлять без звука", "Send without sound"), silent),
                toggle("ghost-story", tr("Спрашивать перед историями", "Ask before stories"), tr("Предложить включить призрака, прежде чем открыть чужую историю", "Offer to turn ghost mode on before opening someone's story"), now.story_question, |g, v| g.story_question = v, cx),
            ])
            .into_any_element(),
        );
        if self.accounts.list.len() > 1 {
            let common = ghost::common();
            out.push(
                mac::card(vec![mac::row()
                    .id("ghost-common")
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        ghost::set_common(!common);
                        this.ghost_changed(cx);
                    }))
                    .child(mac::label(tr("Одни настройки на все аккаунты", "Same settings for all accounts"), tr("Выключите, чтобы настроить каждый отдельно", "Turn off to set up each one separately")))
                    .child(mac::switch(common))
                    .into_any_element()])
                .into_any_element(),
            );
        }
        out.push(div().h(px(8.)).text_color(c(theme::SUB)).into_any_element());
        out
    }
}
