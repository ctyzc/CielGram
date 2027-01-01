//! Контакты в окне: добавить, переименовать, удалить, отправить, и полоса о незнакомце над чатом.

use std::collections::HashMap;

use gpui_kit::{
    assets::IconName,
    component::input::{InputEvent, InputState},
    prelude::FluentBuilder as _,
    *,
};

use super::{Cielgram, mac, sheets::Sheet, touch::Touch as _};
use crate::{
    account,
    cards,
    contact::{self, Bar, Reply, Request},
    groups::Person,
    lang::tr,
    model::{ChatKind, Cmd},
    privacy,
    theme::{self, c},
};

pub(super) type Line = Entity<InputState>;

/// Что известно о людях, с которыми переписываются.
#[derive(Default)]
pub(super) struct People {
    /// Что предложить над перепиской; `None` — ещё спрашиваем.
    bars: HashMap<i64, Option<Bar>>,
    /// Группы, где есть и он, и я.
    common: HashMap<i64, Option<Vec<crate::find::Found>>>,
}

#[derive(Clone)]
pub(super) struct Form {
    user: i64,
    /// Человек уже в контактах: меняем имя, а не добавляем.
    known: bool,
    first: Line,
    last: Line,
    phone: Line,
    share: bool,
    busy: bool,
    error: Option<String>,
}

impl Form {
    pub(super) fn touched(&self, cx: &App) -> bool {
        self.busy || (self.user == 0 && [&self.first, &self.last, &self.phone].into_iter().any(|l| !l.read(cx).value().is_empty()))
    }

    fn card(&self, cx: &App) -> contact::Card {
        let text = |l: &Line| l.read(cx).value().trim().to_string();
        contact::Card { user: self.user, first: text(&self.first), last: text(&self.last), phone: text(&self.phone), share: self.share }
    }
}

impl Cielgram {
    fn contact_request(&self, request: Request) {
        self.send_cmd(Cmd::Contact(request));
    }

    fn is_contact(&self, user: i64) -> bool {
        self.chats.iter().any(|c| c.id == user && c.kind == ChatKind::Contact) || self.groups.contacts().is_some_and(|l| l.iter().any(|p| p.id == user))
    }

    /// Предлагать ли добавить этого человека.
    pub(super) fn can_add(&self, user: i64) -> bool {
        user != 0 && Some(user) != self.myself && !self.is_contact(user)
    }

    fn line(&mut self, hint: &'static str, window: &mut Window, cx: &mut Context<Self>) -> Line {
        let line = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        cx.subscribe_in(&line, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.save_person(cx);
            }
            cx.notify();
        })
        .detach();
        line
    }

    /// `user` 0 — новый человек по телефону; `name` и `phone` — то, что о нём уже известно.
    pub(super) fn open_person(&mut self, user: i64, name: &str, phone: &str, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.line(tr("Имя", "First name"), window, cx);
        let last = self.line(tr("Фамилия (не обязательно)", "Last name (optional)"), window, cx);
        let line = self.line(tr("Телефон с кодом страны", "Phone with country code"), window, cx);
        let (a, b) = contact::split(name);
        first.update(cx, |s, cx| {
            s.set_value(a, window, cx);
            s.focus(window, cx);
        });
        last.update(cx, |s, cx| s.set_value(b, window, cx));
        line.update(cx, |s, cx| s.set_value(phone.to_string(), window, cx));
        let known = user != 0 && self.is_contact(user);
        self.sheet = Some(Sheet::Person(Form { user, known, first, last, phone: line, share: false, busy: false, error: None }));
        if user != 0 {
            // Имя и фамилия порознь есть только у Telegram.
            self.contact_request(Request::Look { user });
        }
        cx.notify();
    }

    fn save_person(&mut self, cx: &mut Context<Self>) {
        let Some(Sheet::Person(form)) = &self.sheet else { return };
        let card = form.card(cx);
        let ready = contact::ready(&card);
        let Some(Sheet::Person(form)) = &mut self.sheet else { return };
        if form.busy {
            return;
        }
        if ready {
            (form.busy, form.error) = (true, None);
            self.contact_request(Request::Save(card));
        } else {
            let error = if card.first.is_empty() { tr("Напишите имя", "Enter a name") } else { tr("Напишите телефон с кодом страны", "Enter the phone with its country code") };
            form.error = Some(error.into());
        }
        cx.notify();
    }

    pub(super) fn contact_event(&mut self, reply: Reply, window: &mut Window, cx: &mut Context<Self>) {
        match reply {
            Reply::Bar { chat, bar } => {
                self.people.bars.insert(chat, Some(bar));
            }
            Reply::Look(card) => {
                if let Some(Sheet::Person(form)) = &self.sheet
                    && form.user == card.user
                    && !form.busy
                {
                    // Телефон из присланного контакта точнее скрытого.
                    let lines = [(form.first.clone(), card.first), (form.last.clone(), card.last), (form.phone.clone(), card.phone)];
                    for (line, text) in lines {
                        if !text.is_empty() {
                            line.update(cx, |s, cx| s.set_value(text, window, cx));
                        }
                    }
                }
            }
            Reply::Saved { user, name } => {
                if matches!(self.sheet, Some(Sheet::Person(_))) {
                    self.sheet = None;
                }
                if let Some(chat) = self.chats.iter_mut().find(|c| c.id == user) {
                    (chat.kind, chat.name) = (ChatKind::Contact, name);
                }
                self.people.bars.insert(user, Some(Bar::default()));
                self.reread_contacts(user, cx);
                self.toast(tr("Контакт сохранён", "Contact saved").into(), cx);
            }
            Reply::Deleted { user } => {
                if let Some(chat) = self.chats.iter_mut().find(|c| c.id == user) {
                    chat.kind = ChatKind::NonContact;
                }
                self.people.bars.remove(&user);
                self.reread_contacts(user, cx);
                self.toast(tr("Контакт удалён", "Contact deleted").into(), cx);
            }
            Reply::Reported { chat, blocked } => {
                self.people.bars.insert(chat, Some(Bar::default()));
                // Блокировка в профиле перечитается.
                self.account.state.status.remove(&chat);
                let text = if blocked { tr("Жалоба отправлена, человек заблокирован", "Reported and blocked") } else { tr("Жалоба отправлена", "Reported") };
                self.toast(text.into(), cx);
            }
            Reply::Common { user, list } => {
                self.people.common.insert(user, Some(list));
            }
            Reply::Refused(error) => match &mut self.sheet {
                Some(Sheet::Person(form)) => (form.busy, form.error) = (false, Some(error)),
                _ => self.error = Some(error),
            },
        }
        cx.notify();
    }

    fn reread_contacts(&mut self, user: i64, cx: &mut Context<Self>) {
        self.send_cmd(Cmd::Group(crate::groups::Request::Contacts));
        self.info.remove(&user);
        if self.info_open && self.selected == Some(user) {
            self.send_cmd(Cmd::Info { chat: user });
        }
        // Кнопка «Добавить» в карточке контакта исчезает.
        self.refresh_list(false, false, cx);
    }

    fn ask_delete_contact(&mut self, user: i64, name: &str, cx: &mut Context<Self>) {
        let text = tf!("Удалить контакт «{name}»? Переписка останется.", "Delete the contact “{name}”? The chat stays.");
        self.ask_do(text, tr("Удалить", "Delete"), move |this, _, _| this.contact_request(Request::Delete { user }), cx);
    }

    fn ask_spam(&mut self, chat: i64, person: bool, cx: &mut Context<Self>) {
        let text = if person {
            tr("Пожаловаться на спам? Telegram проверит переписку, а человек будет заблокирован.", "Report spam? Telegram will check the chat, and the person will be blocked.")
        } else {
            tr("Пожаловаться на спам? Telegram проверит эту группу.", "Report spam? Telegram will check this group.")
        };
        self.ask_do(text.into(), tr("Пожаловаться", "Report"), move |this, _, _| this.contact_request(Request::Spam { chat, block: person }), cx);
    }

    /// Полоса под шапкой: незнакомца можно добавить, заблокировать или отправить жалобу.
    pub(super) fn stranger_bar(&mut self, chat: i64, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ch = self.chats.iter().find(|c| c.id == chat)?;
        let person = ch.kind == ChatKind::NonContact;
        if !(person || ch.kind == ChatKind::Group) || self.outside.contains(&chat) || self.comments.on(chat) || self.shows_topics(chat) {
            return None;
        }
        let name = ch.name.clone();
        let bar = match self.people.bars.get(&chat) {
            Some(bar) => bar.filter(|b| !b.is_empty())?,
            None => {
                self.people.bars.insert(chat, None);
                self.contact_request(Request::Bar { chat });
                return None;
            }
        };
        let button = |id: &'static str, text: &str, color: u32| {
            div()
                .id(id)
                .flex_1()
                .h(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(color))
                .wash(c(theme::DIALOG_OVER))
                .child(text.to_string())
        };
        let (n1, n2) = (name.clone(), name);
        let add = (person && bar.add).then(|| {
            button("bar-add", tr("Добавить в контакты", "Add to contacts"), theme::FG).on_click(cx.listener(move |this, _, window, cx| this.open_person(chat, &n1, "", window, cx)))
        });
        let block = (person && bar.block).then(|| {
            button("bar-block", tr("Заблокировать", "Block"), theme::RED).on_click(cx.listener(move |this, _, _, cx| {
                this.ask_do(
                    account::confirm_block(&n2),
                    tr("Заблокировать", "Block"),
                    move |this, _, _| {
                        this.account_request(account::Request::Block { chat });
                        this.people.bars.insert(chat, Some(Bar::default()));
                    },
                    cx,
                );
            }))
        });
        let spam = bar.spam.then(|| button("bar-spam", tr("Спам", "Spam"), theme::RED).on_click(cx.listener(move |this, _, _, cx| this.ask_spam(chat, person, cx))));
        Some(
            mac::capsule()
                .mx_3()
                .mb_1()
                .pl_1()
                .pr(px(4.))
                .h(px(theme::CAPSULE))
                .flex()
                .items_center()
                .occlude()
                .children(add)
                .children(block)
                .children(spam)
                .child(mac::icon_button("bar-hide", IconName::Close).on_click(cx.listener(move |this, _, _, cx| {
                    this.people.bars.insert(chat, Some(Bar::default()));
                    this.contact_request(Request::Hide { chat });
                    cx.notify();
                })))
                .into_any_element(),
        )
    }

    /// Строки профиля: добавить или изменить и удалить.
    pub(super) fn contact_card(&self, chat: i64, title: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let kind = self.chats.iter().find(|c| c.id == chat)?.kind;
        if !matches!(kind, ChatKind::Contact | ChatKind::NonContact) || Some(chat) == self.myself {
            return None;
        }
        let phone = self.info.get(&chat).map(|i| i.phone.clone()).unwrap_or_default();
        let known = kind == ChatKind::Contact;
        let name = title.to_string();
        let row = |id: &'static str, text: &str| mac::row().id(id).cursor_pointer().wash(c(theme::DIALOG_OVER)).child(mac::label(text, ""));
        let edit = row("profile-contact", if known { tr("Изменить контакт", "Edit contact") } else { tr("Добавить в контакты", "Add to contacts") })
            .on_click(cx.listener(move |this, _, window, cx| this.open_person(chat, &name, &phone, window, cx)))
            .into_any_element();
        let name = title.to_string();
        let delete = known.then(|| {
            row("profile-contact-delete", tr("Удалить контакт", "Delete contact"))
                .text_color(c(theme::RED))
                .on_click(cx.listener(move |this, _, _, cx| this.ask_delete_contact(chat, &name, cx)))
                .into_any_element()
        });
        Some(mac::card(std::iter::once(edit).chain(delete).collect()).into_any_element())
    }

    /// Общие группы в профиле человека.
    pub(super) fn common_section(&mut self, chat: i64, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let person = self.chats.iter().any(|c| c.id == chat && matches!(c.kind, ChatKind::Contact | ChatKind::NonContact)) && Some(chat) != self.myself;
        if !person {
            return Vec::new();
        }
        let Some(asked) = self.people.common.get(&chat) else {
            self.people.common.insert(chat, None);
            self.contact_request(Request::Common { user: chat });
            return Vec::new();
        };
        let Some(list) = asked.clone().filter(|l| !l.is_empty()) else { return Vec::new() };
        let rows = list
            .into_iter()
            .map(|found| {
                let id = found.chat.id;
                let name = privacy::chat_name(privacy::on(), &found.chat);
                let picture = self.avatars.get(&id).filter(|_| !privacy::on()).cloned();
                mac::row()
                    .id(("common", id as usize))
                    .justify_start()
                    .gap_3()
                    .cursor_pointer()
                    .wash(c(theme::DIALOG_OVER))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.add_found(found.clone());
                        this.open_chat(id, window, cx);
                    }))
                    .child(mac::avatar(id, &name, picture, 32.))
                    .child(div().flex_1().min_w_0().truncate().child(name))
                    .into_any_element()
            })
            .collect();
        vec![mac::section_title(tr("Общие группы", "Groups in common")).into_any_element(), mac::card(rows).into_any_element()]
    }

    /// Профиль закрыли: в следующий раз список спросим заново.
    pub(super) fn people_closed(&mut self) {
        self.people.common.clear();
    }

    pub(super) fn person_view(&self, form: &Form, cx: &mut Context<Self>) -> Div {
        let close = mac::close_button("person-close").on_click(cx.listener(|this, _, _, cx| this.close_sheet(cx)));
        let title = if form.known { tr("Изменить контакт", "Edit contact") } else { tr("Новый контакт", "New contact") };
        // У знакомого номер уже есть, менять его здесь нельзя.
        let phone = (form.user == 0).then(|| mac::field(&form.phone));
        let share = (form.user != 0 && !form.known).then(|| {
            mac::card(vec![
                mac::row()
                    .id("person-share")
                    .cursor_pointer()
                    .child(mac::label(tr("Показать мой номер", "Share my phone number"), tr("Этому человеку, даже если номер скрыт от всех", "To this person, even if the number is hidden from everyone")))
                    .child(mac::switch(form.share))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(Sheet::Person(form)) = &mut this.sheet {
                            form.share = !form.share;
                            cx.notify();
                        }
                    }))
                    .into_any_element(),
            ])
        });
        mac::sheet(theme::DIALOG_SMALL)
            .child(mac::sheet_header(title, close))
            .child(mac::field(&form.first))
            .child(mac::field(&form.last))
            .children(phone)
            .children(share)
            .children(form.error.clone().map(|e| div().text_sm().text_color(c(theme::RED)).child(e)))
            .child(
                mac::primary("person-save", if form.busy { tr("Сохраняю…", "Saving…") } else { tr("Сохранить", "Save") })
                    .when(!contact::ready(&form.card(cx)), |d| d.opacity(0.5))
                    .on_click(cx.listener(|this, _, _, cx| this.save_person(cx))),
            )
    }

    /// Меню скрепки → «Контакт».
    pub(super) fn open_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.selected else { return };
        self.send_cmd(Cmd::Group(crate::groups::Request::Contacts));
        let find = self.line(tr("Поиск по контактам", "Search contacts"), window, cx);
        find.update(cx, |s, cx| s.focus(window, cx));
        self.sheet = Some(Sheet::Pick { chat, find });
        cx.notify();
    }

    pub(super) fn pick_view(&self, chat: i64, find: &Line, cx: &mut Context<Self>) -> Div {
        let close = mac::close_button("pick-close").on_click(cx.listener(|this, _, _, cx| this.close_sheet(cx)));
        let typed = find.read(cx).value().to_lowercase();
        let people: Vec<Person> = self.groups.contacts().into_iter().flatten().filter(|p| p.name.to_lowercase().contains(&typed)).cloned().collect();
        let note = match self.groups.contacts() {
            None => Some(tr("Загрузка контактов…", "Loading contacts…")),
            Some(_) if people.is_empty() => Some(tr("Никого не нашлось", "Nobody found")),
            _ => None,
        };
        let count = people.len();
        // Строятся только видимые строки: контактов бывают тысячи.
        let list = uniform_list("pick-contacts", count, cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
            people[range]
                .iter()
                .map(|p| {
                    let id = p.id;
                    let name = privacy::person(privacy::on(), id, &p.name);
                    let who = name.clone();
                    let picture = this.avatars.get(&id).filter(|_| !privacy::on()).cloned();
                    div()
                        .id(("pick-contact", id as usize))
                        .w_full()
                        .px_2()
                        .py_1()
                        .flex()
                        .items_center()
                        .gap_3()
                        .rounded(px(theme::R_BOX))
                        .cursor_pointer()
                        .wash(c(theme::DIALOG_OVER))
                        .child(mac::avatar(id, &name, picture, 32.))
                        .child(div().flex_1().min_w_0().truncate().child(name))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.sheet = None;
                            let text = tf!("Отправить контакт «{who}»? В чат уйдут имя и номер телефона.", "Send the contact “{who}”? The name and phone number go to the chat.");
                            let send = move |this: &mut Self, _: &mut Window, _: &mut Context<Self>| {
                                if this.selected == Some(chat) {
                                    let reply_to = this.take_reply();
                                    this.dispatch(Cmd::Card(cards::Request::Contact { chat, reply_to, user: id }));
                                }
                            };
                            this.ask_either(text, (tr("Отправить", "Send"), send), (tr("Отмена", "Cancel"), |_, _, _| {}), cx);
                        }))
                        .into_any_element()
                })
                .collect::<Vec<_>>()
        }));
        mac::sheet(theme::DIALOG)
            .child(mac::sheet_header(tr("Отправить контакт", "Send a contact"), close))
            .child(mac::field(find))
            .child(div().h(px(360.)).flex().flex_col().children(note.map(mac::note)).child(list.flex_1().min_h_0()))
    }
}
