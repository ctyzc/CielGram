//! Группы с темами: список тем вместо общей ленты и открытая тема внутри чата.

use super::touch::{self, Touch as _};
use crate::lang::tr;
use std::collections::{HashMap, HashSet};

use gpui_kit::{assets::IconName, prelude::FluentBuilder as _, *};

use super::column::counter;
use super::{Cielgram, mac, short};
use crate::model::{Cmd, Drafts, Msg, Topic, bump_topic, in_topic, topic_muted};
use crate::privacy;
use crate::theme::{self, c};

/// Название темы на экране.
fn topic_name(hide: bool, t: &Topic) -> String {
    if hide { tf!("Тема {}", "Topic {}", t.id) } else { t.title.clone() }
}

#[derive(Default)]
pub(super) struct Forum {
    /// Открытая тема: чат и номер темы. Без неё группа показана целиком — вкладка «Все».
    open: Option<(i64, i32)>,
    /// Группа, в которой вместо ленты открыт список тем.
    listing: Option<i64>,
    /// История, которую кладём сейчас, — открытой темы, а не всей группы.
    pub(super) from_topic: bool,
    topics: HashMap<i64, Vec<Topic>>,
    /// Недописанный текст по темам.
    pub(super) drafts: Drafts<(i64, i32)>,
    /// Из какой темы ушла отправка: по чату и тому, на что она отвечала.
    pub(super) sent: HashMap<(i64, Option<i32>), i32>,
    /// Известный звук тем: свой срок или `None` — как у группы.
    sound: HashMap<(i64, i32), Option<i32>>,
    /// Сообщения тем, чей звук ещё спрашиваем: сообщить о них или нет, решит ответ.
    unsure: Vec<Msg>,
    /// Из какой темы было последнее уведомление группы.
    rang: HashMap<i64, i32>,
    /// Докуда тему прочитали здесь: список, запрошенный раньше отметки, счётчик не вернёт.
    seen: HashMap<(i64, i32), i32>,
    /// Прокрутка вкладок под шапкой.
    tabs: ScrollHandle,
    /// Группы, чей список тем скоро перечитаем.
    stale: HashSet<i64>,
    /// Группы, чьи темы уже спросили ради счётчика.
    counted: HashSet<i64>,
    /// Меню темы: чат, тема и место.
    pub(super) menu: Option<(i64, i32, Point<Pixels>)>,
}

impl Cielgram {
    pub(super) fn is_forum(&self, chat: i64) -> bool {
        self.chats.iter().any(|c| c.id == chat && c.forum)
    }

    pub(super) fn open_topic(&self, chat: i64) -> Option<i32> {
        if let Some(thread) = self.comments.in_chat(chat) {
            return Some(thread.root());
        }
        self.forum.open.filter(|(c, _)| *c == chat).map(|(_, t)| t)
    }

    /// В ленте чата не вся переписка, а одна её ветка (тема форума или комментарии к посту)
    /// или вместо ленты список тем.
    pub(super) fn threaded(&self, chat: i64) -> bool {
        self.comments.on(chat) || (self.is_forum(chat) && (self.open_topic(chat).is_some() || self.shows_topics(chat)))
    }

    /// Вместо ленты показывается список тем.
    pub(super) fn shows_topics(&self, chat: i64) -> bool {
        self.is_forum(chat) && self.forum.listing == Some(chat)
    }

    /// Группа с темами показана целиком, вкладка «Все».
    pub(super) fn shows_all(&self, chat: i64) -> bool {
        self.is_forum(chat) && !self.threaded(chat)
    }

    /// Чей черновик в поле ввода, если не всего чата. Во вкладке «Все» пишут в общую тему.
    pub(super) fn draft_topic(&self, chat: i64) -> Option<i32> {
        if self.shows_topics(chat) {
            return None;
        }
        self.open_topic(chat).or_else(|| self.is_forum(chat).then_some(1))
    }

    /// Виден ли сейчас чату этот пришедший или найденный текст: в открытой теме — только её.
    pub(super) fn topic_shows(&self, m: &Msg) -> bool {
        if let Some(thread) = self.comments.in_chat(m.chat_id) {
            return thread.shows(m);
        }
        match self.open_topic(m.chat_id) {
            Some(t) if self.is_forum(m.chat_id) => in_topic(m.topic, t),
            _ => !self.shows_topics(m.chat_id),
        }
    }

    /// Первое сообщение открытой темы: ответ на него и кладёт сообщение в тему.
    pub(super) fn topic_root(&self) -> Option<i32> {
        if let Some(root) = self.comments.root_for(self.selected) {
            return Some(root);
        }
        let chat = self.selected.filter(|c| self.is_forum(*c))?;
        // Общая тема — это сам чат, отвечать там не на что.
        self.open_topic(chat).filter(|t| *t > 1)
    }

    /// На что отвечает отправляемое сообщение.
    pub(super) fn take_reply(&mut self) -> Option<i32> {
        let reply_to = self.reply.take().or_else(|| self.topic_root());
        if let Some(chat) = self.selected {
            match self.draft_topic(chat) {
                Some(topic) => self.forum.sent.insert((chat, reply_to), topic),
                None => self.forum.sent.remove(&(chat, reply_to)),
            };
        }
        reply_to
    }

    /// Не ушло, а открыта уже другая тема: текст возвращается в черновик своей темы,
    /// иначе его отправили бы не туда. `true` — в поле ввода класть не надо.
    pub(super) fn failed_elsewhere(&mut self, chat: i64, text: &str, reply_to: Option<i32>, edit: Option<i32>) -> bool {
        if !self.threaded(chat) && !self.forum.sent.contains_key(&(chat, reply_to)) {
            return false;
        }
        if let Some(id) = edit {
            // Правку возвращаем, только пока изменяемое сообщение на экране.
            return !self.msgs.get(&chat).is_some_and(|l| l.iter().any(|m| m.id == id));
        }
        let from = self.forum.sent.get(&(chat, reply_to)).copied();
        if from.is_some() && from == self.draft_topic(chat) && self.selected == Some(chat) {
            return false;
        }
        // Писали в саму группу, а сейчас в ней открыты комментарии: текст ждёт в черновике группы.
        if from.is_none() && !self.is_forum(chat) {
            let typed = self.drafts.get(chat);
            let back = if typed.is_empty() { text.to_string() } else { format!("{text} {typed}") };
            self.drafts.save(chat, &back);
        }
        if let Some(topic) = from {
            let draft = self.thread_draft(chat, topic);
            let back = if draft.is_empty() { text.to_string() } else { format!("{text} {draft}") };
            self.forum.drafts.save((chat, topic), &back);
        }
        true
    }

    /// Заново запрашивает то, что сейчас открыто в чате.
    pub(super) fn reload(&mut self, chat: i64) {
        if self.reload_comments(chat) {
            return;
        }
        let cmd = match self.open_topic(chat) {
            Some(topic) if self.is_forum(chat) => Cmd::OpenTopic { chat, topic },
            _ if self.shows_topics(chat) => Cmd::Topics { chat },
            _ => {
                // Вкладкам и подписям тем в общей ленте нужен список тем.
                if self.is_forum(chat) {
                    let _ = self.tg.cmds.send(Cmd::Topics { chat });
                }
                Cmd::OpenChat(chat)
            }
        };
        let _ = self.tg.cmds.send(cmd);
    }

    /// Запоминает недописанное перед уходом из чата или темы.
    pub(super) fn keep_draft(&mut self, cx: &mut Context<Self>) {
        let Some(chat) = self.selected else { return };
        // В поле текст изменяемого сообщения: черновик уже убран на хранение в `begin_edit`.
        if self.editing.is_some() {
            return;
        }
        let text = self.compose.read(cx).value().to_string();
        match self.draft_topic(chat) {
            Some(topic) => self.save_topic_draft(chat, topic, &text),
            // В списке тем поля ввода нет, сохранять нечего.
            None if self.is_forum(chat) => {}
            None => {
                self.drafts.save(chat, &text);
                self.sync_draft(chat, &text);
            }
        }
    }

    pub(super) fn drop_thread_draft(&mut self, chat: i64, topic: i32) {
        self.save_topic_draft(chat, topic, "");
    }

    /// Черновик темы запоминается и уходит в Telegram; комментариев — остаётся только здесь.
    fn save_topic_draft(&mut self, chat: i64, topic: i32, text: &str) {
        self.forum.drafts.save((chat, topic), text);
        if !self.is_forum(chat) {
            return;
        }
        if let Some(text) = self.forum.drafts.push((chat, topic), text) {
            let _ = self.tg.cmds.send(Cmd::SaveDraft { chat, topic: Some(topic), text });
        }
    }

    /// Черновик темы пришёл из Telegram.
    pub(super) fn topic_draft(&mut self, chat: i64, topic: i32, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_forum(chat) {
            return;
        }
        let open = self.selected == Some(chat) && self.draft_topic(chat) == Some(topic) && self.editing.is_none();
        if open {
            let typed = self.compose.read(cx).value().to_string();
            if let Some(text) = self.forum.drafts.remote((chat, topic), &text, &typed) {
                self.compose.update(cx, |s, cx| super::compose::put(s, text, window, cx));
            }
        } else {
            let kept = self.thread_draft(chat, topic);
            self.forum.drafts.remote((chat, topic), &text, &kept);
        }
        cx.notify();
    }

    pub(super) fn thread_draft(&self, chat: i64, topic: i32) -> String {
        self.forum.drafts.get((chat, topic)).to_string()
    }

    /// Текст сообщения занимает поле ввода, набранное до этого не теряется.
    pub(super) fn begin_edit(&mut self, id: i32, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_draft(cx);
        self.editing = Some(id);
        self.compose.update(cx, |s, cx| super::compose::put(s, text, window, cx));
    }

    /// Правка брошена или отправлена: в поле возвращается черновик. `false` — правки не было.
    pub(super) fn end_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.editing.take().is_none() {
            return false;
        }
        let draft = match self.selected {
            Some(chat) => match self.draft_topic(chat) {
                Some(topic) => self.thread_draft(chat, topic),
                None => self.drafts.get(chat).to_string(),
            },
            None => String::new(),
        };
        self.compose.update(cx, |s, cx| super::compose::put(s, draft, window, cx));
        true
    }

    pub(super) fn sync_draft(&mut self, chat: i64, text: &str) {
        if let Some(text) = self.drafts.push(chat, text) {
            let _ = self.tg.cmds.send(Cmd::SaveDraft { chat, topic: None, text });
        }
    }

    /// Набор остановился: недописанное уходит в Telegram, даже если из чата не выходили.
    pub(super) fn draft_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.selected else { return };
        // Набранное в комментариях остаётся здесь, в списке тем поля ввода нет.
        if self.editing.is_some() || self.comments.on(chat) || self.shows_topics(chat) {
            return;
        }
        let topic = self.draft_topic(chat);
        let typed = self.compose.read(cx).value().to_string();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(3)).await;
            this.update(cx, |this, cx| {
                let same = this.selected == Some(chat) && this.draft_topic(chat) == topic && !this.comments.on(chat);
                if same && this.editing.is_none() && *this.compose.read(cx).value() == *typed {
                    this.keep_draft(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Чат открыт заново: тема не выбрана, список тем и комментарии закрыты.
    pub(super) fn leave_topic(&mut self) {
        self.drop_comments();
        // Оставшееся от темы — не вся переписка группы.
        if let Some((chat, _)) = self.forum.open.take() {
            self.msgs.remove(&chat);
        }
        self.forum.listing = None;
    }

    fn clear_pane(&mut self, chat: i64, cx: &mut Context<Self>) {
        self.msgs.remove(&chat);
        self.ready.remove(&chat);
        self.detached.remove(&chat);
        self.exhausted.remove(&chat);
        self.pinned.remove(&chat);
        self.older_pending = None;
        self.forget_place();
        self.search_open = false;
        self.results = None;
        self.picked.set(None);
        self.reply = None;
        self.editing = None;
        self.cancel_staged(cx);
        self.screen_gen += 1;
        self.refresh_list(true, true, cx);
    }

    /// Ставит на экран другую тему, пока пустую: её сообщения кладёт или просит вызвавший.
    pub(super) fn switch_topic(&mut self, chat: i64, topic: i32, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_draft(cx);
        self.forum.listing = None;
        self.forum.open = Some((chat, topic));
        self.clear_pane(chat, cx);
        let draft = self.thread_draft(chat, topic);
        self.compose.update(cx, |s, cx| super::compose::put(s, draft, window, cx));
        match self.forum.topics.get(&chat) {
            Some(list) => {
                if let Some(t) = list.iter().find(|t| t.id == topic) {
                    self.read_out.insert(chat, t.read_outbox);
                }
            }
            // Открыли по ссылке или из поиска, минуя список: из него — название и счётчик темы.
            None => {
                self.read_out.remove(&chat);
                let _ = self.tg.cmds.send(Cmd::Topics { chat });
            }
        }
    }

    fn enter_topic(&mut self, chat: i64, topic: i32, window: &mut Window, cx: &mut Context<Self>) {
        self.switch_topic(chat, topic, window, cx);
        self.count_read(chat, topic);
        self.reload(chat);
        cx.notify();
    }

    /// Переход к сообщению темы из общих медиа: сразу в нужное место, без загрузки конца темы.
    pub(super) fn jump_to_topic(&mut self, chat: i64, topic: i32, id: i32, window: &mut Window, cx: &mut Context<Self>) {
        let topic = topic.max(1);
        if self.open_topic(chat) == Some(topic) {
            self.jump_to(id, cx);
            return;
        }
        self.switch_topic(chat, topic, window, cx);
        let _ = self.tg.cmds.send(Cmd::Jump { chat, id });
        cx.notify();
    }

    fn back_to_topics(&mut self, chat: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_draft(cx);
        self.forum.open = None;
        self.forum.listing = Some(chat);
        self.clear_pane(chat, cx);
        self.compose.update(cx, |s, cx| super::compose::put(s, "", window, cx));
        // Список перечитывается: счётчики и последние сообщения могли измениться.
        self.reload(chat);
        cx.notify();
    }

    /// Вся группа одной лентой: из темы или из списка тем.
    fn show_all(&mut self, chat: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_draft(cx);
        self.forum.open = None;
        self.forum.listing = None;
        self.clear_pane(chat, cx);
        let draft = self.thread_draft(chat, 1);
        self.compose.update(cx, |s, cx| super::compose::put(s, draft, window, cx));
        self.want_unread(chat);
        self.reload(chat);
        cx.notify();
    }

    /// Сообщения из общей ленты группы прочитаны до `max_id`: Telegram отмечает это по темам.
    pub(super) fn read_in_all(&mut self, chat: i64, max_id: i32, cx: &mut Context<Self>) {
        if crate::ghost::reads() {
            return;
        }
        let mut upto: HashMap<i32, i32> = HashMap::new();
        for m in self.msgs.get(&chat).into_iter().flatten().filter(|m| m.id > 0 && m.id <= max_id && !crate::migrated::is_old(m.id)) {
            let top = upto.entry(m.topic.max(1)).or_insert(0);
            *top = (*top).max(m.id);
        }
        let mut sent = false;
        for (topic, id) in upto {
            let known = self.forum.topics.get(&chat).and_then(|l| l.iter().find(|t| t.id == topic));
            if known.is_some_and(|t| t.unread == 0) || self.forum.seen.get(&(chat, topic)).is_some_and(|seen| *seen >= id) {
                continue;
            }
            self.forum.seen.insert((chat, topic), id);
            if known.is_some_and(|t| t.top <= id) {
                if let Some(t) = self.forum.topics.get_mut(&chat).and_then(|l| l.iter_mut().find(|t| t.id == topic)) {
                    t.unread = 0;
                }
            }
            let _ = self.tg.cmds.send(Cmd::ReadTopic { chat, topic, max_id: id });
            sent = true;
        }
        // Сколько осталось в темах, прочитанных не до конца, знает только сервер.
        if sent {
            self.topics_stale(chat, cx);
        }
    }

    /// Снимает счётчик темы и вычитает его из счётчика чата. Возвращает, было ли что снимать.
    fn count_read(&mut self, chat: i64, topic: i32) -> bool {
        let Some(t) = self.forum.topics.get_mut(&chat).and_then(|l| l.iter_mut().find(|t| t.id == topic)) else {
            return false;
        };
        let n = std::mem::take(&mut t.unread);
        if let Some(ch) = self.chats.iter_mut().find(|c| c.id == chat) {
            ch.unread = (ch.unread - n).max(0);
        }
        n > 0
    }

    /// Открытую тему увидели.
    pub(super) fn read_topic(&mut self, chat: i64) {
        let Some(topic) = self.open_topic(chat) else { return };
        // Пока открыта старая часть темы, новое в ней ещё не видели.
        if !self.detached.contains(&chat) {
            self.count_read(chat, topic);
        }
        // Номера сообщений старой группы к теме не относятся.
        let last = self.msgs.get(&chat).and_then(|l| l.last()).map(|m| m.id).filter(|id| !crate::migrated::is_old(*id));
        if let Some(max_id) = last {
            if self.is_forum(chat) && !crate::ghost::reads() {
                let seen = self.forum.seen.entry((chat, topic)).or_insert(0);
                *seen = (*seen).max(max_id);
            }
            let _ = self.tg.cmds.send(Cmd::ReadTopic { chat, topic, max_id });
        }
    }

    /// Отмечает прочитанным весь чат, у форума — каждую его тему. Счётчик чата снимает вызвавший.
    /// Темы форума прочитаны — только в окне.
    pub(super) fn topics_seen(&mut self, chat: i64) {
        for t in self.forum.topics.get_mut(&chat).into_iter().flatten() {
            t.unread = 0;
        }
    }

    pub(super) fn mark_all_read(&mut self, chat: i64) {
        let _ = self.tg.cmds.send(Cmd::MarkRead { chat });
        if self.is_forum(chat) {
            for t in self.forum.topics.get_mut(&chat).into_iter().flatten() {
                t.unread = 0;
            }
            let _ = self.tg.cmds.send(Cmd::ReadTopics { chat });
        }
    }

    /// Пришло новое сообщение в форуме, а его тема не открыта.
    pub(super) fn count_new(&mut self, m: &Msg, cx: &mut Context<Self>) {
        let Some(list) = self.forum.topics.get_mut(&m.chat_id) else { return };
        let known = bump_topic(list, m.topic.max(1), (m.id, m.date), &crate::tg::preview_text(m), m.outgoing);
        // Тему только что создали, переименовали или закрыли.
        if !known || m.service.is_some() {
            self.topics_stale(m.chat_id, cx);
        }
    }

    /// Список тем устарел: перечитываем его чуть погодя, одним запросом на всю пачку перемен.
    pub(super) fn topics_stale(&mut self, chat: i64, cx: &mut Context<Self>) {
        if !self.is_forum(chat) || !self.forum.stale.insert(chat) {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
            this.update(cx, |this, _| {
                this.forum.stale.remove(&chat);
                let _ = this.tg.cmds.send(Cmd::Topics { chat });
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn set_topics(&mut self, chat: i64, mut list: Vec<Topic>, drafts: Vec<(i32, String)>, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.open_topic(chat).filter(|_| self.selected == Some(chat));
        let old = self.forum.topics.remove(&chat);
        for t in &mut list {
            self.forum.sound.insert((chat, t.id), t.quiet);
            let shown = old.iter().flatten().find(|o| Some(o.id) == open && o.id == t.id);
            if let Some(o) = shown {
                // Открытую тему считаем сами: ответ мог уйти раньше отметки о прочтении.
                t.unread = o.unread;
            } else if self.forum.seen.get(&(chat, t.id)).is_some_and(|seen| *seen >= t.top) {
                t.unread = 0;
            }
        }
        // Счётчик группы — сумма её тем: прочитанное на телефоне по одной теме иначе не узнать.
        if let Some(ch) = self.chats.iter_mut().find(|c| c.id == chat && all) {
            ch.unread = list.iter().map(|t| t.unread).sum();
        }
        let outbox = list.iter().find(|t| Some(t.id) == open).map(|t| t.read_outbox);
        self.forum.topics.insert(chat, list);
        // Подписи тем и галочки в общей ленте берутся из этого списка.
        if self.selected == Some(chat) && self.shows_all(chat) {
            self.apply_read(chat);
            self.refresh_list(false, false, cx);
        }
        if let (Some(topic), Some(max)) = (open, outbox) {
            self.topic_outbox(chat, topic, max, cx);
            if self.focused() && self.ready.contains(&chat) {
                self.read_topic(chat);
            }
        }
        // Дальше черновики приходят обновлениями: собранное со списком уже могло устареть.
        if old.is_none() {
            for (topic, text) in drafts {
                self.topic_draft(chat, topic, text, window, cx);
            }
        }
        self.show_badge();
    }

    /// Мои сообщения в теме прочитаны.
    pub(super) fn topic_outbox(&mut self, chat: i64, topic: i32, max: i32, cx: &mut Context<Self>) {
        if let Some(t) = self.forum.topics.get_mut(&chat).and_then(|l| l.iter_mut().find(|t| t.id == topic)) {
            t.read_outbox = t.read_outbox.max(max);
        }
        if self.selected == Some(chat) && self.open_topic(chat) == Some(topic) {
            let e = self.read_out.entry(chat).or_insert(0);
            *e = (*e).max(max);
            self.apply_read(chat);
            self.refresh_list(false, false, cx);
        } else if self.selected == Some(chat) && self.shows_all(chat) {
            self.apply_read(chat);
            self.refresh_list(false, false, cx);
        }
    }

    pub(super) fn topic_read_elsewhere(&mut self, chat: i64, topic: i32, max: i32, cx: &mut Context<Self>) {
        if !self.is_forum(chat) {
            return;
        }
        let top = self.forum.topics.get(&chat).and_then(|l| l.iter().find(|t| t.id == topic)).map(|t| t.top);
        if top.is_some_and(|top| max >= top) {
            self.count_read(chat, topic);
            cx.notify();
        } else {
            // Прочитана часть темы: сколько осталось, знает только сервер.
            self.topics_stale(chat, cx);
        }
    }

    /// В какой теме отметить прочитанным сообщение `id`: в открытой, а во вкладке «Все» — в его.
    pub(super) fn topic_of_message(&self, chat: i64, id: i32) -> Option<i32> {
        if !self.is_forum(chat) {
            return None;
        }
        self.open_topic(chat).or_else(|| self.msgs.get(&chat)?.iter().find(|m| m.id == id).map(|m| m.topic.max(1)))
    }

    /// До какого моего сообщения тему прочитали собеседники.
    pub(super) fn topic_read_outbox(&self, chat: i64) -> HashMap<i32, i32> {
        self.forum.topics.get(&chat).into_iter().flatten().map(|t| (t.id, t.read_outbox)).collect()
    }

    /// Значки и названия тем для подписей в общей ленте.
    pub(super) fn topic_labels(&self, chat: i64) -> HashMap<i32, Topic> {
        if !self.shows_all(chat) {
            return HashMap::new();
        }
        self.forum.topics.get(&chat).into_iter().flatten().map(|t| (t.id, t.clone())).collect()
    }

    pub(super) fn open_label(&mut self, chat: i64, topic: i32, window: &mut Window, cx: &mut Context<Self>) {
        self.enter_topic(chat, topic, window, cx);
    }

    /// Молчать ли о сообщении. Звук незнакомой темы сначала спрашиваем и до ответа молчим.
    pub(super) fn quiet_topic(&mut self, m: &Msg, chat_muted: bool) -> bool {
        if !self.is_forum(m.chat_id) {
            return chat_muted;
        }
        let (chat, topic) = (m.chat_id, m.topic.max(1));
        if let Some(own) = self.forum.sound.get(&(chat, topic)) {
            return topic_muted(*own, chat_muted, crate::days::now());
        }
        if !self.forum.unsure.iter().any(|x| (x.chat_id, x.topic.max(1)) == (chat, topic)) {
            let _ = self.tg.cmds.send(Cmd::TopicSound { chat, topic });
        }
        self.forum.unsure.push(m.clone());
        true
    }

    pub(super) fn topic_sound(&mut self, chat: i64, topic: i32, quiet: Option<i32>) {
        self.forum.sound.insert((chat, topic), quiet);
        if let Some(t) = self.forum.topics.get_mut(&chat).and_then(|l| l.iter_mut().find(|t| t.id == topic)) {
            t.quiet = quiet;
        }
        let (mine, rest): (Vec<Msg>, Vec<Msg>) = std::mem::take(&mut self.forum.unsure).into_iter().partition(|m| (m.chat_id, m.topic.max(1)) == (chat, topic));
        self.forum.unsure = rest;
        if self.focused() || self.topic_quiet(chat, quiet) {
            return;
        }
        for m in &mine {
            self.announce(m);
        }
    }

    /// Без звука ли тема сейчас.
    fn topic_quiet(&self, chat: i64, quiet: Option<i32>) -> bool {
        let muted = self.chats.iter().any(|c| c.id == chat && c.muted);
        topic_muted(quiet, muted, crate::days::now())
    }

    /// Непрочитанное в темах со звуком. `None` — не форум или его темы ещё не известны.
    pub(super) fn loud_topics(&self, c: &crate::model::Chat) -> Option<i32> {
        let list = self.forum.topics.get(&c.id).filter(|_| c.forum)?;
        Some(list.iter().filter(|t| !topic_muted(t.quiet, c.muted, crate::days::now())).map(|t| t.unread).sum())
    }

    /// Темы форумов с непрочитанным: без них не узнать, что из него со звуком.
    pub(super) fn count_forums(&mut self) {
        const AT_ONCE: usize = 10;
        let unknown: Vec<i64> = self.chats.iter().filter(|c| c.forum && c.unread > 0 && !c.archived && !self.forum.topics.contains_key(&c.id)).map(|c| c.id).collect();
        for chat in unknown.into_iter().take(AT_ONCE) {
            if self.forum.counted.insert(chat) {
                self.send_cmd(Cmd::Topics { chat });
            }
        }
    }

    pub(super) fn topic_name(&self, chat: i64, topic: i32) -> Option<String> {
        self.forum.topics.get(&chat)?.iter().find(|t| t.id == topic).map(|t| topic_name(privacy::on(), t))
    }

    pub(super) fn topic_of(&self, chat: i64, topic: i32) -> Option<(&Topic, bool)> {
        let t = self.forum.topics.get(&chat)?.iter().find(|t| t.id == topic)?;
        Some((t, self.topic_quiet(chat, t.quiet)))
    }

    /// Уведомление называет и тему, а щелчок по нему её откроет.
    pub(super) fn rang_in(&mut self, m: &Msg, name: String) -> String {
        if !self.is_forum(m.chat_id) {
            return name;
        }
        let topic = m.topic.max(1);
        self.forum.rang.insert(m.chat_id, topic);
        match self.forum.topics.get(&m.chat_id).and_then(|l| l.iter().find(|t| t.id == topic)) {
            Some(t) => format!("{name} › {}", t.title),
            None => name,
        }
    }

    pub(super) fn enter_rang(&mut self, chat: i64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(topic) = self.forum.rang.remove(&chat).filter(|_| self.is_forum(chat) && self.open_topic(chat) != Some(1)) {
            self.enter_topic(chat, topic, window, cx);
        }
    }

    /// Кнопка «назад» в шапке комментариев. К списку тем возвращает первая вкладка под шапкой.
    pub(super) fn topic_back(&self, chat: i64, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.comments.on(chat).then(|| self.comments_back(chat, cx)).flatten()
    }

    /// Открытая тема форума: её значок и название для шапки чата.
    pub(super) fn topic_title(&self, chat: i64) -> Option<(AnyElement, String)> {
        if self.comments.on(chat) || !self.is_forum(chat) {
            return None;
        }
        let id = self.open_topic(chat)?;
        let t = self.forum.topics.get(&chat)?.iter().find(|t| t.id == id)?;
        Some((topic_icon(t, 30.).into_any_element(), topic_name(privacy::on(), t)))
    }

    /// Вкладки тем под шапкой открытой темы; первая — обратно к списку.
    pub(super) fn topic_tabs(&self, chat: i64, _: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        if self.comments.on(chat) || !self.is_forum(chat) || self.settings_open || self.info_open {
            return None;
        }
        if self.shows_topics(chat) {
            return None;
        }
        let open = self.open_topic(chat);
        let tab = |id: i32, on: bool| {
            div()
                .id(("topic-tab", (id + 1) as usize))
                .flex_none()
                .h_full()
                .relative()
                .px(px(9.))
                .flex()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .text_color(c(if on { theme::FG } else { theme::SUB }))
                .sense()
                .when(on, |d| d.child(div().absolute().bottom_0().left(px(7.)).right(px(7.)).h(px(2.)).rounded_full().bg(c(theme::FG))))
        };
        // Первая кнопка открывает список тем, за ней — вся группа одной лентой.
        let list = tab(-1, false)
            .child(mac::icon(IconName::PanelLeft, 17., theme::SUB))
            .on_click(cx.listener(move |this, _, window, cx| this.back_to_topics(chat, window, cx)));
        let all = tab(0, open.is_none())
            .child(touch::tinted(if open.is_none() { theme::FG } else { theme::SUB }, theme::FG, tr("Все", "All")))
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.open_topic(chat).is_some() {
                    this.show_all(chat, window, cx);
                }
            }));
        let tabs = self.forum.topics.get(&chat).into_iter().flatten().map(|t| {
            let (id, on) = (t.id, Some(t.id) == open);
            let quiet = self.topic_quiet(chat, t.quiet);
            tab(id, on)
                .child(topic_icon(t, 18.))
                .child(touch::tinted(if on { theme::FG } else { theme::SUB }, theme::FG, div().max_w(px(170.)).truncate().child(topic_name(privacy::on(), t))))
                .children(quiet.then(|| mac::icon(IconName::VolumeOff, 11., theme::SUB)))
                .children((t.unread > 0 && !on).then(|| counter(t.unread.to_string(), quiet).h(px(17.)).min_w(px(17.)).px(px(5.))))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.open_topic(chat) != Some(id) {
                        this.enter_topic(chat, id, window, cx);
                    }
                }))
        });
        Some(
            div().pb(px(theme::TOPIC_TABS - theme::CAPSULE)).px_3().child(
                mac::capsule().h(px(theme::CAPSULE)).px(px(8.)).overflow_hidden().text_size(theme::text(theme::T_BODY)).child(
                    div().id("topic-tabs").size_full().flex().overflow_x_scroll().track_scroll(&self.forum.tabs).child(list).child(all).children(tabs),
                ),
            ),
        )
    }

    pub(super) fn topics_pane(&mut self, chat: i64, cx: &mut Context<Self>) -> Div {
        let name = self.chats.iter().find(|c| c.id == chat).map(|c| privacy::chat_name(privacy::on(), c)).unwrap_or_default();
        let header = self.chat_header(chat, &name, cx);
        let hint = |t: &str| div().p_4().flex().justify_center().text_size(theme::text(theme::T_BODY)).text_color(c(theme::SUB)).child(t.to_string());
        let body = match self.forum.topics.get(&chat) {
            None => hint(tr("Загружаю темы…", "Loading topics…")),
            Some(list) if list.is_empty() => hint(tr("Тем пока нет", "No topics yet")),
            Some(list) => {
                let last = list.len() - 1;
                let rows: Vec<AnyElement> = list.iter().enumerate().map(|(i, t)| self.topic_row(chat, t, i == last, cx)).collect();
                let all = div()
                    .id("topics-all")
                    .h(theme::text(40.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(theme::R_SELECTED + 3.))
                    .cursor_pointer()
                    .text_size(theme::text(theme::T_BODY))
                    .text_color(c(theme::FG))
                    .wash(c(theme::DIALOG_OVER))
                    .child(tr("Все сообщения", "All messages"))
                    .on_click(cx.listener(move |this, _, window, cx| this.show_all(chat, window, cx)));
                div().w_full().max_w(px(theme::PROFILE_COLUMN)).p(px(4.)).rounded(px(theme::R_CARD)).bg(c(theme::PANEL)).child(all).children(rows)
            }
        };
        div()
            .flex_1()
            .min_w_0()
            .relative()
            .flex()
            .flex_col()
            .child(
                div().id("topics").flex_1().min_h_0().overflow_y_scroll().pt(px(theme::HEADER + 4.)).pb_3().px_3().flex().flex_col().items_center().child(body.flex_none()),
            )
            .children(self.error.clone().map(|e| div().px_4().py_2().text_sm().text_color(c(theme::RED)).child(e)))
            .child(mac::over_feed(theme::HEADER).child(header))
    }

    /// Сколько тем в группе — подпись под её названием.
    pub(super) fn topics_count(&self, chat: i64) -> Option<String> {
        let n = self.forum.topics.get(&chat).filter(|_| self.shows_topics(chat))?.len();
        let word = crate::poll::plural(n as i32, ["тема", "темы", "тем"], ["topic", "topics"]);
        (n > 0).then(|| format!("{n} {word}"))
    }

    fn topic_row(&self, chat: i64, t: &Topic, last_row: bool, cx: &mut Context<Self>) -> AnyElement {
        let id = t.id;
        // Режим стримера и фильтры действуют и на список тем.
        let title = topic_name(privacy::on(), t);
        let last = if privacy::on() {
            privacy::preview(true, String::new())
        } else if self.filters.list.borrow().matches(chat, &t.last_text) {
            tr("Скрыто фильтром", "Hidden by a filter").to_string()
        } else {
            short(&t.last_text.replace('\n', " "), 120)
        };
        let quiet = self.topic_quiet(chat, t.quiet);
        let mark = |icon| mac::icon(icon, 12., theme::SUB);
        let when = (t.last_date > 0).then(|| crate::days::in_list(t.last_date, crate::days::now(), crate::model::local_offset_secs(), crate::settings::english()));
        let group = SharedString::from(format!("topic-row-{id}"));
        div()
            .id(("topic", id as usize))
            .group(group.clone())
            .relative()
            .h(theme::text(56.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded(px(theme::R_SELECTED + 3.))
            .cursor_pointer()
            .wash(c(theme::DIALOG_OVER))
            .on_click(cx.listener(move |this, _, window, cx| this.enter_topic(chat, id, window, cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                this.close_popups(cx);
                this.forum.menu = Some((chat, id, ev.position));
            }))
            .children((!last_row).then(|| div().absolute().bottom_0().left(px(58.)).right(px(10.)).h(px(1.)).bg(c(theme::SEPARATOR))))
            .child(topic_icon(t, 36.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .line_height(theme::text(18.))
                            .child(div().min_w_0().truncate().text_size(theme::text(theme::T_NAME)).font_weight(FontWeight::SEMIBOLD).text_color(c(theme::FG)).child(title))
                            .children(t.closed.then(|| mark(IconName::Lock)))
                            .children(quiet.then(|| mark(IconName::VolumeOff)))
                            .child(div().flex_1())
                            .children(when.map(|w| div().flex_none().text_size(theme::text(theme::T_TIME)).text_color(c(theme::SUB)).child(w))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .h(theme::text(20.))
                            .child(div().flex_1().min_w_0().truncate().text_size(theme::text(theme::T_BODY)).text_color(c(theme::DIALOG_TEXT)).child(last))
                            .children((t.unread > 0).then(|| counter(t.unread.to_string(), quiet)))
                            .children((t.pinned && t.unread == 0).then(|| mac::icon(IconName::Pin, 14., theme::SUB))),
                    ),
            )
            .into_any_element()
    }
}

/// Подпись над первым сообщением темы в общей ленте.
pub(super) fn topic_label(t: &Topic) -> Stateful<Div> {
    div()
        .id(("topic-label", t.id as usize))
        .flex()
        .items_center()
        .gap(px(5.))
        .cursor_pointer()
        .text_size(theme::text(theme::T_TIME))
        .text_color(c(theme::SUB))
        .child(topic_icon(t, 15.))
        .child(div().max_w(px(260.)).truncate().child(topic_name(privacy::on(), t)))
}

/// Значок темы: первая буква на её цвете, у общей — решётка.
fn topic_icon(t: &Topic, size: f32) -> Div {
    let general = t.id == 1;
    let letter = if general { "#".to_string() } else { mac::initial(&topic_name(privacy::on(), t)).unwrap_or_else(|| "#".into()) };
    div()
        .flex_none()
        .size(px(size))
        .rounded(px(size * 0.32))
        .flex()
        .items_center()
        .justify_center()
        .font_weight(FontWeight::SEMIBOLD)
        .line_height(px(size))
        .map(|d| if general { d.text_size(px(size * 0.8)).text_color(c(theme::SUB)) } else { d.bg(c(t.color)).text_size(px(size * 0.5)).text_color(c(theme::OUT_FG)) })
        .child(letter)
}
