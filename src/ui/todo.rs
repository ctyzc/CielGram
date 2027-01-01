//! Списки задач в окне: карточка в пузыре, отметки и форма списка.

use gpui_kit::{assets::IconName, component::input::{InputEvent, InputState}, prelude::FluentBuilder as _, *};

use super::{Cielgram, cards, mac, sheets::Sheet, touch::Touch as _};
use crate::{
    cards::Card,
    lang::tr,
    model::{Cmd, Msg},
    theme::{self, c},
    todo::{Goal, ITEMS_MAX, Item, Reply, Request, Todo},
};

const WIDTH: f32 = 300.;

pub(super) fn of(m: &Msg) -> Option<&Todo> {
    match cards::of(m)? {
        Card::Todo(t) => Some(t),
        _ => None,
    }
}

/// Своё или открытое для всех; в пересланной копии менять нечего.
fn open(m: &Msg, shared: bool) -> bool {
    !m.deleted && m.id > 0 && m.forwarded.is_none() && (m.outgoing || shared)
}

/// Карточка внутри пузыря. `names` — кто выполнил, по порядку задач; в личном чате пусто.
pub(super) fn card(m: &Msg, t: &Todo, names: &[Option<String>], weak: &WeakEntity<Cielgram>) -> AnyElement {
    let (chat, id) = (m.chat_id, m.id);
    let (ink, dim) = if m.outgoing { (theme::out_fg(), theme::out_date()) } else { (theme::FG, theme::IN_DATE) };
    let can = open(m, t.complete);
    let kind = if t.complete { tr("Общий список задач", "Group checklist") } else { tr("Список задач", "Checklist") };
    let rows = t.items.iter().enumerate().map(|(n, i)| {
        let done = i.by != 0;
        let (w, item) = (weak.clone(), i.id);
        let mark = div()
            .size(px(20.))
            .mt(px(1.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(c(if done { ink } else { dim }))
            .when(done, |d| d.bg(c(ink)).child(mac::icon(IconName::Check, 13., if m.outgoing { theme::out_bg() } else { theme::IN_BG })));
        let who = names.get(n).cloned().flatten().filter(|_| done);
        div()
            .id(("todo", ((id as u32 as usize) << 8) | n))
            .flex()
            .items_start()
            .gap(px(10.))
            .py(px(5.))
            .px(px(4.))
            .mx(px(-4.))
            .rounded(px(theme::R_ROW))
            .when(can, |d| {
                d.cursor_pointer().wash(hsla(0., 0., 0.5, 0.15)).on_click(move |_, _, cx| {
                    w.update(cx, |this, cx| {
                        if !this.selecting() {
                            this.todo_mark(chat, id, item, !done, cx);
                        }
                    })
                    .ok();
                })
            })
            .child(mark)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().when(done, |d| d.line_through().text_color(c(dim))).child(i.text.clone()))
                    .children(who.map(|name| div().text_xs().text_color(c(dim)).truncate().child(name))),
            )
    });
    div()
        .w(px(WIDTH))
        .max_w_full()
        .flex()
        .flex_col()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(t.title.clone()))
        .child(div().mb_1().text_xs().text_color(c(dim)).child(kind))
        .children(rows)
        .child(div().mt_1().flex().justify_center().text_xs().text_color(c(dim)).child(tf!("Выполнено {} из {}", "{} of {} completed", t.done(), t.items.len())))
        .into_any_element()
}

#[derive(Clone)]
pub(super) struct Form {
    pub chat: i64,
    goal: Goal,
    title: Entity<InputState>,
    /// Номер задачи (0 — новая) и её поле.
    items: Vec<(Item, Entity<InputState>)>,
    append: bool,
    complete: bool,
    /// Сколько задач уже есть и с какого номера идут новые.
    room: usize,
    next: i32,
    busy: bool,
    error: Option<String>,
}

impl Form {
    pub(super) fn touched(&self, cx: &App) -> bool {
        let changed = |(i, input): &(Item, Entity<InputState>)| input.read(cx).value().as_ref() != i.text;
        self.busy || self.goal == Goal::New && !self.title.read(cx).value().is_empty() || self.items.iter().any(changed)
    }
}

impl Cielgram {
    /// Имена выполнивших для строк списка.
    pub(super) fn todo_names(&self, m: &Msg, t: &Todo) -> Vec<Option<String>> {
        if !t.complete || m.chat_id > 0 {
            return Vec::new();
        }
        let list = self.msgs.get(&m.chat_id);
        let name = |id: i64| {
            let chat = self.chats.iter().find(|ch| ch.id == id).map(|ch| ch.name.clone());
            chat.or_else(|| list?.iter().find(|m| m.sender_id == id && !m.sender.is_empty()).map(|m| m.sender.clone()))
        };
        t.items.iter().map(|i| if i.by == 0 { None } else { name(i.by) }).collect()
    }

    fn todo_mut(&mut self, chat: i64, id: i32) -> Option<&mut Todo> {
        let m = self.msgs.get_mut(&chat)?.iter_mut().find(|m| m.id == id)?;
        match m.media.as_mut()?.card.as_deref_mut()? {
            Card::Todo(t) => Some(t),
            _ => None,
        }
    }

    /// Отметка видна сразу; если сервер откажет, вернётся назад.
    fn todo_mark(&mut self, chat: i64, id: i32, item: i32, done: bool, cx: &mut Context<Self>) {
        // Свой номер окну не нужен: настоящий придёт с правкой сообщения.
        if self.todo_set(chat, id, item, done, cx) {
            self.send_cmd(Cmd::Todo(Request::Mark { chat, id, item, done }));
        }
    }

    fn todo_set(&mut self, chat: i64, id: i32, item: i32, done: bool, cx: &mut Context<Self>) -> bool {
        let found = self.todo_mut(chat, id).is_some_and(|t| t.mark(item, i64::from(done)));
        if found {
            self.remember(chat);
            if self.selected == Some(chat) {
                self.refresh_list(false, false, cx);
            }
            cx.notify();
        }
        found
    }

    pub(super) fn todo_event(&mut self, reply: Reply, cx: &mut Context<Self>) {
        match reply {
            Reply::Rights(on) => self.todo_allowed = on,
            Reply::Unmarked { chat, id, item, done, error } => {
                self.todo_set(chat, id, item, !done, cx);
                self.error = Some(tf!("Список задач: {error}", "Checklist: {error}"));
            }
            Reply::Saved { chat, error } => match &mut self.sheet {
                Some(Sheet::Todo(form)) if form.chat == chat && form.busy => match error {
                    Some(e) => (form.busy, form.error) = (false, Some(e)),
                    None => self.sheet = None,
                },
                _ => {
                    if let Some(e) = error {
                        self.error = Some(tf!("Список задач: {e}", "Checklist: {e}"));
                    }
                }
            },
        }
        cx.notify();
    }

    /// Пункты меню сообщения.
    pub(super) fn todo_entries(&self, m: &Msg) -> Vec<super::menu::Entry> {
        use super::menu::entry;
        let Some(t) = of(m).filter(|_| self.todo_allowed) else { return Vec::new() };
        let id = m.id;
        let add = (open(m, t.append) && t.room() > 0).then(|| entry(IconName::Plus, tr("Добавить задачу", "Add a task"), move |this, window, cx| this.open_todo(Goal::Append(id), window, cx)));
        let edit = open(m, false).then(|| entry(IconName::Pencil, tr("Изменить список", "Edit the list"), move |this, window, cx| this.open_todo(Goal::Edit(id), window, cx)));
        add.into_iter().chain(edit).collect()
    }

    pub(super) fn open_todo(&mut self, goal: Goal, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.selected else { return };
        let was = match goal {
            Goal::New => Todo::default(),
            Goal::Append(id) | Goal::Edit(id) => match self.todo_mut(chat, id) {
                Some(t) => t.clone(),
                None => return,
            },
        };
        let title = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Название списка", "Title of the list")).default_value(was.title.clone()));
        self.watch_todo_input(&title, window, cx);
        let (next, room) = (was.next_id(), if matches!(goal, Goal::Append(_)) { was.room() } else { ITEMS_MAX });
        let form = Form { chat, goal, title: title.clone(), items: Vec::new(), append: was.append, complete: was.complete, room, next, busy: false, error: None };
        self.sheet = Some(Sheet::Todo(form));
        if matches!(goal, Goal::Edit(_)) {
            for item in was.items {
                self.add_todo_item(item, window, cx);
            }
        }
        let first = self.add_todo_item(Item::default(), window, cx);
        // Дописывают сразу задачу, а новый список начинают с названия.
        let focus = first.filter(|_| matches!(goal, Goal::Append(_))).unwrap_or(title);
        focus.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn add_todo_item(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<InputState>> {
        match &self.sheet {
            Some(Sheet::Todo(form)) if form.items.len() < form.room => {}
            _ => return None,
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Новая задача", "New task")).default_value(item.text.clone()));
        self.watch_todo_input(&input, window, cx);
        if let Some(Sheet::Todo(form)) = &mut self.sheet {
            form.items.push((item, input.clone()));
        }
        Some(input)
    }

    fn watch_todo_input(&mut self, input: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        cx.subscribe_in(input, window, |this, input, ev: &InputEvent, window, cx| {
            let Some(Sheet::Todo(form)) = &this.sheet else { return };
            if matches!(ev, InputEvent::PressEnter { .. }) {
                // Enter переносит к следующему полю.
                let next = if *input == form.title { 0 } else { form.items.iter().position(|(_, i)| i == input).map_or(0, |i| i + 1) };
                if let Some((_, next)) = form.items.get(next).cloned() {
                    next.update(cx, |s, cx| s.focus(window, cx));
                }
            } else if form.items.last().is_some_and(|(_, last)| last == input) && !input.read(cx).value().is_empty() {
                // Начали писать в последнее поле — появляется следующее.
                this.add_todo_item(Item::default(), window, cx);
            }
            cx.notify();
        })
        .detach();
    }

    fn submit_todo(&mut self, cx: &mut Context<Self>) {
        let Some(Sheet::Todo(form)) = &mut self.sheet else { return };
        if form.busy {
            return;
        }
        let items = form.items.iter().map(|(i, input)| Item { text: input.read(cx).value().to_string(), ..i.clone() }).collect();
        let todo = Todo { title: form.title.read(cx).value().to_string(), items, append: form.append, complete: form.complete };
        let (chat, goal) = (form.chat, form.goal);
        match todo.checked(!matches!(goal, Goal::Append(_)), form.next, form.room) {
            Err(e) => form.error = Some(e.into()),
            Ok(todo) => {
                (form.busy, form.error) = (true, None);
                let request = match goal {
                    Goal::New => Request::Create { chat, reply_to: self.take_reply(), todo },
                    Goal::Append(id) => Request::Append { chat, id, items: todo.items },
                    Goal::Edit(id) => Request::Edit { chat, id, todo },
                };
                self.send_cmd(Cmd::Todo(request));
            }
        }
        cx.notify();
    }

    pub(super) fn todo_view(&self, form: &Form, cx: &mut Context<Self>) -> Div {
        let close = mac::close_button("todo-close").on_click(cx.listener(|this, _, _, cx| this.close_sheet(cx)));
        let adding = matches!(form.goal, Goal::Append(_));
        let last = form.items.len().saturating_sub(1);
        let rows = form.items.iter().enumerate().map(|(i, (_, input))| {
            // Крестика нет у пустого поля в конце и у единственного.
            let removable = form.items.len() > 1 && !(i == last && input.read(cx).value().is_empty());
            let drop = removable.then(|| {
                let drop = mac::icon_button_id(("todo-drop", i), IconName::X).size(px(24.)).on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(Sheet::Todo(f)) = &mut this.sheet {
                        f.items.remove(i);
                        cx.notify();
                    }
                }));
                div().absolute().top_0().bottom_0().right(px(6.)).flex().items_center().child(drop)
            });
            div().relative().child(mac::field(input).when(removable, |d| d.pr(px(34.)))).children(drop)
        });
        let rows: Vec<_> = rows.collect();
        let switch = |cx: &mut Context<Self>, id: &'static str, label: &str, on: bool, flip: fn(&mut Form)| {
            mac::row()
                .id(id)
                .cursor_pointer()
                .child(mac::label(label, ""))
                .child(mac::switch(on))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(Sheet::Todo(f)) = &mut this.sheet {
                        flip(f);
                        cx.notify();
                    }
                }))
                .into_any_element()
        };
        let switches = (!adding).then(|| {
            mac::card(vec![
                switch(cx, "todo-append", tr("Другие могут добавлять задачи", "Others can add tasks"), form.append, |f| f.append = !f.append),
                switch(cx, "todo-complete", tr("Другие могут отмечать задачи", "Others can mark tasks as done"), form.complete, |f| f.complete = !f.complete),
            ])
        });
        let (title, action) = match form.goal {
            Goal::New => (tr("Новый список задач", "New checklist"), tr("Создать", "Create")),
            Goal::Append(_) => (tr("Добавить задачи", "Add tasks"), tr("Добавить", "Add")),
            Goal::Edit(_) => (tr("Изменить список", "Edit the list"), tr("Сохранить", "Save")),
        };
        let body = div()
            .id("todo-form")
            .max_h(px(520.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2()
            .when(!adding, |d| d.child(mac::field(&form.title)).child(mac::section_title(tr("Задачи", "Tasks"))))
            .children(rows)
            .children(switches);
        mac::sheet(theme::DIALOG)
            .child(mac::sheet_header(title, close))
            .child(body)
            .children(form.error.clone().map(|e| div().text_sm().text_color(c(theme::RED)).child(e)))
            .child(mac::primary("todo-save", if form.busy { tr("Отправка…", "Sending…") } else { action }).on_click(cx.listener(|this, _, _, cx| this.submit_todo(cx))))
    }
}
