//! Фильтры сообщений в настройках: общие и для отдельных чатов, скрытые люди, перенос.
//! Здесь же заглушка на месте скрытого сообщения.

use std::{cell::RefCell, rc::Rc};

use gpui_kit::{
    assets::IconName,
    component::input::{InputEvent, InputState},
    *,
};

use super::{Cielgram, Phase, account::{chevron_row, small}, extras::{choice, pill}, mac, settings_view::Sub};
use crate::{
    filters::{Filter, Filters},
    lang::tr,
    privacy,
    theme::{self, c},
};

/// Файл с фильтрами больше этого по ссылке не качаем.
const LARGEST: u64 = 2 << 20;

pub(super) struct FilterUi {
    pub list: Rc<RefCell<Filters>>,
    input: Entity<InputState>,
    /// Что сейчас в форме: новый фильтр или правка старого.
    form: Filter,
    editing: bool,
    /// Удалось или нет последнее действие; `true` — отказ.
    said: Option<(String, bool)>,
    loading: bool,
}

impl FilterUi {
    pub fn new(window: &mut Window, cx: &mut Context<Cielgram>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Слово или /шаблон/, Enter", "Word or /pattern/, Enter")));
        cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) && this.settings_sub.last() == Some(&Sub::Filters) {
                this.save_filter(window, cx);
            }
        })
        .detach();
        let file = crate::settings::dir().map(|d| d.join("filters.json"));
        Self { list: Rc::new(RefCell::new(Filters::load(file))), input, form: Filter::new("", None), editing: false, said: None, loading: false }
    }
}

/// Пузырь вместо скрытого сообщения.
pub(super) fn placeholder(chat: i64, id: i32, weak: &WeakEntity<Cielgram>) -> Div {
    let weak = weak.clone();
    div().w_full().px_4().py_1().flex().child(
        div()
            .id(("hidden", id as usize))
            .px_3()
            .py_1()
            .rounded(px(crate::extras::bubble_radius()))
            .bg(c(theme::IN_BG))
            .text_sm()
            .text_color(c(theme::SUB))
            .cursor_pointer()
            .child(tr("Скрыто фильтром · показать", "Hidden by a filter · show"))
            .on_click(move |_, _, cx| {
                weak.update(cx, |this, cx| {
                    this.filters.list.borrow_mut().reveal(chat, id);
                    this.refilter(cx);
                })
                .ok();
            }),
    )
}

impl Cielgram {
    pub(super) fn open_filters(&mut self, cx: &mut Context<Self>) {
        if matches!(self.phase, Phase::Ready { .. }) {
            self.open_sub(Sub::Filters, cx);
        }
    }

    /// Фильтр из меню сообщения: шаблон уже набран, чат выбран.
    pub(super) fn filter_from(&mut self, chat: i64, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.lines().next().unwrap_or_default().to_string();
        self.filters.form = Filter::new("", Some(chat));
        self.filters.editing = false;
        self.filters.said = None;
        self.filters.input.update(cx, |s, cx| {
            s.set_value(text, window, cx);
            s.focus(window, cx);
        });
        self.jump_to_sub(super::account::SECTION, Sub::Filters, cx);
    }

    /// Фильтры поменялись: высоты строк ленты могли измениться.
    pub(super) fn refilter(&mut self, cx: &mut Context<Self>) {
        self.refresh_list(false, false, cx);
        cx.notify();
    }

    /// Какие чаты — каналы и кто заблокирован: фильтрам это нужно, а сами они не знают.
    pub(super) fn filters_know(&self) {
        let mut list = self.filters.list.borrow_mut();
        list.set_channels(self.chats.iter().filter(|c| c.kind == crate::model::ChatKind::Channel).map(|c| c.id).collect());
        if let Some(blocked) = &self.account.state.blocked {
            list.set_blocked(blocked.iter().map(|p| p.id).collect());
        }
    }

    fn save_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut form = self.filters.form.clone();
        form.pattern = self.filters.input.read(cx).value().trim().to_string();
        let done = if self.filters.editing { self.filters.list.borrow_mut().edit(form) } else { self.filters.list.borrow_mut().add(form) };
        match done {
            Ok(()) => self.new_filter(window, cx),
            Err(why) => self.filters.said = Some((why.into(), true)),
        }
        self.refilter(cx);
    }

    /// Форма снова пустая. Для какого чата был прошлый фильтр, помним: их добавляют подряд.
    fn new_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filters.form = Filter::new("", self.filters.form.chat);
        self.filters.editing = false;
        self.filters.said = None;
        self.filters.input.update(cx, |s, cx| s.set_value("", window, cx));
    }

    fn change_filters(&mut self, edit: impl FnOnce(&mut Filters), cx: &mut Context<Self>) {
        {
            let mut list = self.filters.list.borrow_mut();
            edit(&mut list);
            list.changed();
        }
        self.refilter(cx);
    }

    /// Тихо скрыть человека или вернуть.
    pub(super) fn set_shadow(&mut self, id: i64, name: &str, on: bool, cx: &mut Context<Self>) {
        self.filters.list.borrow_mut().set_shadow(id, name, on);
        self.refilter(cx);
    }

    fn import_filters(&mut self, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|i| i.text()).unwrap_or_default().trim().to_string();
        if !text.starts_with("https://") || text.contains(char::is_whitespace) {
            self.take_filters(&text, cx);
            return;
        }
        if std::mem::replace(&mut self.filters.loading, true) {
            return;
        }
        self.filters.said = None;
        cx.spawn(async move |this, cx| {
            let got = cx.background_executor().spawn(async move { crate::web::get(&text, LARGEST) }).await;
            this.update(cx, |this, cx| {
                this.filters.loading = false;
                match got {
                    Ok(text) => this.take_filters(&text, cx),
                    Err(e) => this.filters.said = Some((tf!("Ссылка не открылась: {e}", "The link did not open: {e}"), true)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn take_filters(&mut self, text: &str, cx: &mut Context<Self>) {
        let chats: Vec<i64> = self.chats.iter().map(|c| c.id).collect();
        let done = self.filters.list.borrow_mut().import(text, &chats);
        self.filters.said = Some(match done {
            Ok((0, 0)) => (tr("Ничего нового: такие фильтры уже есть", "Nothing new: you have these filters").into(), false),
            Ok((n, 0)) => (tf!("Перенесено: {n}", "Imported: {n}"), false),
            Ok((n, bad)) => (tf!("Перенесено: {n}, не разобрано: {bad}", "Imported: {n}, not understood: {bad}"), false),
            Err(why) => (tf!("{why}. Скопируйте в буфер сами фильтры или ссылку на них", "{why}. Copy the filters or a link to them first"), true),
        });
        self.refilter(cx);
    }

    pub(super) fn filters_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let hide = privacy::on();
        let chat_name = |id: i64| self.chats.iter().find(|ch| ch.id == id).map_or_else(|| tr("другой чат", "another chat").to_string(), |ch| privacy::chat_name(hide, ch));
        let (enabled, in_chats, from_blocked, shadow, all) = {
            let l = self.filters.list.borrow();
            (l.enabled, l.in_chats, l.from_blocked, l.shadow().len(), l.list().cloned().collect::<Vec<Filter>>())
        };
        let toggle = |id: &'static str, label: &str, hint: &str, on: bool, set: fn(&mut Filters, bool), cx: &mut Context<Self>| {
            mac::row()
                .id(id)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.change_filters(|f| set(f, !on), cx)))
                .child(mac::label(label, hint))
                .child(mac::switch(on))
                .into_any_element()
        };
        let mut main = vec![toggle("flt-on", tr("Фильтры включены", "Filters on"), "", enabled, |f, v| f.enabled = v, cx)];
        if enabled {
            main.push(toggle("flt-chats", tr("Действуют и в чатах", "Work in chats too"), tr("Иначе только в каналах", "Otherwise in channels only"), in_chats, |f, v| f.in_chats = v, cx));
            main.push(toggle("flt-blocked", tr("Прятать сообщения заблокированных", "Hide messages from blocked users"), tr("В группах и пересланное от них", "In groups, and what is forwarded from them"), from_blocked, |f, v| f.from_blocked = v, cx));
            main.push(chevron_row("flt-shadow", tr("Скрытые люди", "Hidden people"), shadow.to_string()).on_click(cx.listener(|this, _, _, cx| this.open_sub(Sub::Shadow, cx))).into_any_element());
        }
        let mut out = vec![mac::card(main).into_any_element()];

        // Форма: шаблон, где действует, как сравнивать.
        let form = self.filters.form.clone();
        let editing = self.filters.editing;
        out.push(mac::section_title(if editing { tr("Изменить фильтр", "Edit filter") } else { tr("Новый фильтр", "New filter") }).into_any_element());
        out.push(mac::field(&self.filters.input).into_any_element());
        let mut fields = Vec::new();
        let here = form.chat.or(self.selected);
        if let Some(here) = here {
            let scopes = [(None, tr("Все чаты", "All chats").to_string()), (Some(here), chat_name(here))]
                .into_iter()
                .enumerate()
                .map(|(i, (chat, name))| {
                    pill(("flt-where", i), &name, form.chat == chat).on_click(cx.listener(move |this, _, _, cx| {
                        this.filters.form.chat = chat;
                        cx.notify();
                    }))
                })
                .collect();
            fields.push(choice(tr("Где действует", "Where it works"), scopes));
        }
        let flag = |id: &'static str, label: &str, hint: &str, on: bool, set: fn(&mut Filter, bool), cx: &mut Context<Self>| {
            mac::row()
                .id(id)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    set(&mut this.filters.form, !on);
                    cx.notify();
                }))
                .child(mac::label(label, hint))
                .child(mac::switch(on))
                .into_any_element()
        };
        fields.push(flag("flt-case", tr("Не различать заглавные и строчные", "Case insensitive"), "", form.any_case, |f, v| f.any_case = v, cx));
        fields.push(flag("flt-not", tr("Наоборот", "Reversed"), tr("Прятать всё, что под шаблон не подходит", "Hide everything that does not match"), form.reversed, |f, v| f.reversed = v, cx));
        out.push(mac::card(fields).into_any_element());
        let mut buttons = div().flex().gap_2().child(
            mac::primary("flt-save", if editing { tr("Сохранить", "Save") } else { tr("Добавить", "Add") }).px_5().on_click(cx.listener(|this, _, window, cx| this.save_filter(window, cx))),
        );
        if editing {
            buttons = buttons.child(mac::cancel("flt-cancel", tr("Отмена", "Cancel")).px_5().on_click(cx.listener(|this, _, window, cx| {
                this.new_filter(window, cx);
                cx.notify();
            })));
        }
        out.push(buttons.into_any_element());
        if let Some((text, bad)) = &self.filters.said {
            out.push(div().px_3().text_sm().text_color(c(if *bad { theme::RED } else { theme::SUB })).child(text.clone()).into_any_element());
        }
        out.push(mac::note(tr("Чужие сообщения прячутся только на этом компьютере. Шаблон — регулярное выражение между косыми чертами.", "Messages from others are hidden on this computer only. A pattern is a regular expression between slashes.")).into_any_element());

        // Общие, затем по чатам.
        let mut groups: Vec<Option<i64>> = all.iter().map(|f| f.chat).collect();
        groups.sort();
        groups.dedup();
        for place in groups {
            out.push(mac::section_title(&place.map_or_else(|| tr("Во всех чатах", "In all chats").to_string(), chat_name)).into_any_element());
            let rows = all.iter().filter(|f| f.chat == place).map(|f| self.filter_row(f, cx)).collect();
            out.push(mac::card(rows).into_any_element());
        }
        if all.is_empty() {
            out.push(mac::note(tr("Фильтров пока нет", "No filters yet")).into_any_element());
        }

        out.push(mac::section_title(tr("Перенос", "Transfer")).into_any_element());
        let mut moves = vec![mac::row()
            .id("flt-import")
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| this.import_filters(cx)))
            .child(mac::label(tr("Вставить из буфера", "Import from the clipboard"), tr("Фильтры AyuGram или CielGram либо ссылка на них", "AyuGram or CielGram filters, or a link to them")))
            .child(mac::icon(IconName::ClipboardPaste, 16., theme::SUB))
            .into_any_element()];
        if !all.is_empty() {
            moves.push(
                mac::row()
                    .id("flt-export")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        let text = this.filters.list.borrow().export();
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        this.filters.said = Some((tr("Фильтры скопированы: их понимает и AyuGram", "Filters copied: AyuGram understands them too").into(), false));
                        cx.notify();
                    }))
                    .child(mac::label(tr("Скопировать все", "Copy all"), ""))
                    .child(mac::icon(IconName::Copy, 16., theme::SUB))
                    .into_any_element(),
            );
            moves.push(
                mac::row()
                    .id("flt-clear")
                    .cursor_pointer()
                    .text_color(c(theme::RED))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let count = this.filters.list.borrow().list().count();
                        let text = tf!("Удалить все фильтры ({count})? Вернуть их можно будет только из копии.", "Delete all filters ({count})? Only a copy can bring them back.");
                        this.ask_do(text, tr("Удалить", "Delete"), |this, _, cx| this.change_filters(Filters::clear, cx), cx);
                    }))
                    .child(mac::label(tr("Удалить все", "Delete all"), ""))
                    .into_any_element(),
            );
        }
        out.push(mac::card(moves).into_any_element());
        out
    }

    fn filter_row(&self, f: &Filter, cx: &mut Context<Self>) -> AnyElement {
        let key = |what: &str| ElementId::Name(format!("flt-{what}-{}", f.id).into());
        let mut marks = Vec::new();
        if !f.any_case {
            marks.push(tr("точный регистр", "exact case"));
        }
        if f.reversed {
            marks.push(tr("наоборот", "reversed"));
        }
        // Общий фильтр можно отключить в открытом чате.
        let here = self.selected.filter(|_| f.chat.is_none());
        let excluded = here.is_some_and(|chat| self.filters.list.borrow().excluded(chat, &f.id));
        if excluded {
            marks.push(tr("не в открытом чате", "not in the open chat"));
        }
        let (edit, switch, drop, except) = (f.clone(), f.clone(), f.id.clone(), f.id.clone());
        mac::row()
            .id(key("row"))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.filters.form = edit.clone();
                this.filters.editing = true;
                this.filters.said = None;
                let pattern = edit.pattern.clone();
                this.filters.input.update(cx, |s, cx| {
                    s.set_value(pattern, window, cx);
                    s.focus(window, cx);
                });
                cx.notify();
            }))
            .child(mac::label(&f.pattern, &marks.join(" · ")))
            .children(here.map(|chat| {
                small(key("except"), if excluded { tr("Вернуть в чат", "Use in this chat") } else { tr("Кроме этого чата", "Except this chat") }, theme::SUB).on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.filters.list.borrow_mut().exclude(chat, &except, !excluded);
                    this.refilter(cx);
                }))
            }))
            .child(mac::icon_button_id(key("drop"), IconName::Trash).on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.filters.list.borrow_mut().remove(&drop);
                if this.filters.form.id == drop {
                    this.new_filter(window, cx);
                }
                this.refilter(cx);
            })))
            .child(div().id(key("on")).child(mac::switch(f.enabled)).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                let _ = this.filters.list.borrow_mut().edit(Filter { enabled: !switch.enabled, ..switch.clone() });
                this.refilter(cx);
            })))
            .into_any_element()
    }

    pub(super) fn shadow_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let list = self.filters.list.borrow().shadow().to_vec();
        let mut out = vec![mac::note(tr(
            "Их сообщения в группах и пересланное от них не видны на этом компьютере. Сами они об этом не узнают: в Telegram ничего не меняется. Скрыть человека можно из его профиля.",
            "Their messages in groups and what is forwarded from them are not shown on this computer. They do not find out: nothing changes in Telegram. Hide someone from their profile.",
        ))
        .into_any_element()];
        if list.is_empty() {
            out.push(mac::note(tr("Список пуст.", "The list is empty.")).into_any_element());
            return out;
        }
        let rows = list
            .into_iter()
            .enumerate()
            .map(|(i, p)| {
                let name = if p.name.is_empty() { p.id.to_string() } else { p.name.clone() };
                mac::row()
                    .child(mac::label(&privacy::person(privacy::on(), p.id, &name), &p.id.to_string()))
                    .child(small(("flt-unhide", i), tr("Показывать", "Show"), theme::SUB).on_click(cx.listener(move |this, _, _, cx| this.set_shadow(p.id, "", false, cx))))
                    .into_any_element()
            })
            .collect();
        out.push(mac::card(rows).into_any_element());
        out
    }
}
