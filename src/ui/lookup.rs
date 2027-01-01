//! Список закреплённых вместо ленты, кто прочитал сообщение и ссылка на него.

use gpui_kit::{assets::IconName, *};

use super::{
    Cielgram, mac,
    menu::{Entry, entry, submenu},
    motion,
};
use crate::{
    lang::tr,
    lookup::{self, Person, Reply, Request},
    model::{ChatKind, Cmd, Msg},
    privacy, reactions,
    theme::{self, c},
};

/// Сколько людей помещается в подменю.
const PEOPLE: usize = 14;

#[derive(Default)]
pub(super) struct Lookup {
    /// Закреплённые открытого чата; `None` внутри — ещё спрашиваем.
    pub(super) pins: Option<(i64, Option<Vec<Msg>>)>,
    who: Option<(i64, i32, Vec<Person>)>,
}

impl Cielgram {
    fn pins_topic(&self, chat: i64) -> Option<i32> {
        self.open_topic(chat).filter(|_| self.is_forum(chat))
    }

    /// Закреплённые занимают место результатов поиска и закрываются там же, где и они.
    pub(super) fn open_pins(&mut self, chat: i64, cx: &mut Context<Self>) {
        // Второе нажатие на тот же значок закрывает список.
        if self.pins_shown() {
            self.search_open = false;
            self.lookup.pins = None;
            return cx.notify();
        }
        self.search_open = true;
        self.searching = false;
        self.results = None;
        self.lookup.pins = Some((chat, None));
        self.send_cmd(Cmd::Lookup(Request::Pins { chat, topic: self.pins_topic(chat) }));
        cx.notify();
    }

    pub(super) fn pins_shown(&self) -> bool {
        self.search_open && self.lookup.pins.as_ref().is_some_and(|(chat, _)| Some(*chat) == self.selected)
    }

    pub(super) fn lookup_event(&mut self, reply: Reply, cx: &mut Context<Self>) {
        match reply {
            Reply::Pins { chat, msgs } => {
                if self.pins_shown() && self.selected == Some(chat) {
                    self.lookup.pins = Some((chat, Some(msgs)));
                }
            }
            Reply::Unpinned { chat } => {
                // Своё у каждой темы: закреп другой темы не трогаем.
                if self.selected == Some(chat) || !self.is_forum(chat) {
                    self.pinned.remove(&chat);
                }
                if self.pins_shown() && self.selected == Some(chat) {
                    self.search_open = false;
                    self.lookup.pins = None;
                }
            }
            Reply::Who { chat, id, list } => self.lookup.who = Some((chat, id, list)),
        }
        cx.notify();
    }

    pub(super) fn pins_view(&mut self, chat: i64, cx: &mut Context<Self>) -> AnyElement {
        let col = div().id("pins").size_full().overflow_y_scroll().px_3();
        let hint = |t: &'static str| div().p_4().text_color(c(theme::SUB)).child(t);
        match self.lookup.pins.take() {
            Some((of, Some(msgs))) => {
                let rows = self.found_messages(chat, &msgs, cx);
                let empty = msgs.is_empty();
                self.lookup.pins = Some((of, Some(msgs)));
                if empty { col.child(hint(tr("Закреплённых сообщений нет", "No pinned messages"))) } else { col.children(rows) }
            }
            waiting => {
                self.lookup.pins = waiting;
                col.child(hint(tr("Загружаю…", "Loading…")))
            }
        }
        .into_any_element()
    }

    /// Капсула над списком: сколько закреплено и как снять всё разом.
    pub(super) fn pins_strip(&self, chat: i64, cx: &mut Context<Self>) -> AnyElement {
        let count = self.lookup.pins.as_ref().and_then(|(_, list)| list.as_ref()).map(Vec::len);
        let title = match count {
            Some(n) if n > 0 => tf!("Закреплено: {n}", "Pinned: {n}"),
            _ => tr("Закреплённые сообщения", "Pinned messages").into(),
        };
        let mut strip = mac::capsule().mx_3().mb_1().px_4().py_1().min_h(px(theme::CAPSULE)).flex().items_center().text_sm().child(
            div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(title),
        );
        if count.is_some_and(|n| n > 0) {
            strip = strip.child(mac::link("pins-clear", tr("Открепить все", "Unpin all")).on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                if motion::repeated(ev) {
                    return;
                }
                let topic = this.pins_topic(chat);
                this.ask_do(
                    tr("Открепить все сообщения? Для собеседников они тоже открепятся.", "Unpin all messages? They will be unpinned for others too.").into(),
                    tr("Открепить", "Unpin"),
                    move |this, _, _| this.send_cmd(Cmd::Lookup(Request::UnpinAll { chat, topic })),
                    cx,
                );
            })));
        }
        strip.into_any_element()
    }

    /// Спрашивает, кто прочитал и поставил реакцию: в группе по любому сообщению с реакцией и по своему.
    pub(super) fn ask_who(&mut self, id: i32) {
        self.lookup.who = None;
        let Some(chat) = self.selected.filter(|chat| !self.comments.on(*chat)) else { return };
        if !self.chats.iter().any(|x| x.id == chat && x.kind == ChatKind::Group) {
            return;
        }
        let (read, reacted) = {
            let shown = self.shown.borrow();
            let Some(m) = shown.iter().find(|m| m.id == id && !m.deleted && m.service.is_none()) else { return };
            (m.outgoing, !m.reactions.is_empty())
        };
        if read || reacted {
            self.send_cmd(Cmd::Lookup(Request::Who { chat, id, read }));
        }
    }

    /// Строка с людьми в подменю; щелчок открывает переписку с человеком.
    pub(super) fn who_entry(&self, id: i32) -> Option<Entry> {
        let (_, _, list) = self.lookup.who.as_ref().filter(|(chat, msg, list)| Some(*chat) == self.selected && *msg == id && !list.is_empty())?;
        let hidden = privacy::on();
        let mut rows: Vec<Entry> = list
            .iter()
            .take(PEOPLE)
            .map(|p| {
                let (user, name) = (p.id, p.name.clone());
                let shown = if hidden { tr("Скрыто", "Hidden").to_string() } else { p.name.clone() };
                let mut row = entry(IconName::UserRound, shown.clone(), move |this, _, _| {
                    if user > 0 {
                        this.send_cmd(Cmd::Group(crate::groups::Request::Open { user, name: name.clone() }));
                    }
                });
                row.face = Some((user, shown, self.avatars.get(&user).filter(|_| !hidden).cloned()));
                // У своего эмодзи вместо картинки буквы нет: показываем, что реакция была.
                row.hint = if reactions::custom_id(&p.reaction).is_some() { "★".into() } else { p.reaction.clone().into() };
                row
            })
            .collect();
        if list.len() > PEOPLE {
            let rest = list.len() - PEOPLE;
            rows.push(entry(IconName::Ellipsis, tf!("И ещё {rest}", "And {rest} more"), |_, _, _| {}));
        }
        let people = lookup::count(list);
        let reacted = list.iter().any(|p| !p.reaction.is_empty());
        let label = if reacted && list.iter().all(|p| !p.reaction.is_empty()) {
            tf!("Реакции: {people}", "Reactions: {people}")
        } else if reacted {
            tf!("Реакции и просмотры: {people}", "Reactions and views: {people}")
        } else {
            tf!("Прочитали: {people}", "Seen by {people}")
        };
        Some(submenu(if reacted { IconName::Heart } else { IconName::CheckCheck }, label, rows))
    }

    pub(super) fn link_entry(&self, m: &Msg) -> Option<Entry> {
        let chat = self.chats.iter().find(|x| x.id == m.chat_id)?;
        let topic = if self.is_forum(m.chat_id) { m.topic } else { 0 };
        let link = lookup::link(m.chat_id, &chat.username, topic, m.id).filter(|_| !self.comments.on(m.chat_id))?;
        Some(entry(IconName::Link, tr("Копировать ссылку", "Copy link"), move |this, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
            this.toast(tr("Ссылка скопирована", "Link copied").into(), cx);
        }))
    }
}
