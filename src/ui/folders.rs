//! Раздел «Папки»: список, порядок, готовые папки Telegram и правка одной папки.

use std::collections::HashSet;

use gpui_kit::{
    assets::IconName,
    component::input::{InputEvent, InputState},
    *,
};

use super::{Cielgram, account::{chevron_row, small}, mac, motion, settings_view::Sub};
use crate::{
    folders::{self, Reply, Request},
    lang::tr,
    model::{Cmd, Folder, Phase},
    privacy,
    theme::{self, c},
};

pub(super) struct Book {
    /// Папка, которую сейчас правят; `id` 0 — новая.
    draft: Folder,
    title: Entity<InputState>,
    search: Entity<InputState>,
    suggested: Vec<(Folder, String)>,
    tags: Option<bool>,
    asked: bool,
    busy: bool,
    error: Option<String>,
}

impl Book {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Cielgram>) -> Self {
        let mut field = |hint: &str| {
            let hint = hint.to_string();
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
            cx.subscribe(&input, |this: &mut Cielgram, input, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    if input == this.book.title {
                        this.book.draft.title = input.read(cx).value().to_string();
                    }
                    cx.notify();
                }
            })
            .detach();
            input
        };
        Self {
            draft: Folder::default(),
            title: field(tr("Название папки", "Folder name")),
            search: field(tr("Найти чат", "Find a chat")),
            suggested: Vec::new(),
            tags: None,
            asked: false,
            busy: false,
            error: None,
        }
    }

    pub(super) fn settings_closed(&mut self) {
        self.asked = false;
        self.error = None;
    }
}

impl Cielgram {
    fn book_request(&mut self, request: Request, cx: &mut Context<Self>) {
        self.book.error = None;
        let _ = self.tg.cmds.send(Cmd::Folders(request));
        cx.notify();
    }

    pub(super) fn book_reply(&mut self, reply: Reply, cx: &mut Context<Self>) {
        match reply {
            Reply::Suggested(list) => self.book.suggested = list,
            Reply::Tags(on) => self.book.tags = Some(on),
            Reply::Saved => {
                // Страница папки закрывается, только когда сервер принял.
                if std::mem::take(&mut self.book.busy) && self.settings_sub.last() == Some(&Sub::Folder) {
                    self.close_sub(cx);
                }
            }
            Reply::Failed(text) => {
                self.book.busy = false;
                self.book.error = Some(text);
            }
        }
        cx.notify();
    }

    fn edit_folder(&mut self, folder: Folder, window: &mut Window, cx: &mut Context<Self>) {
        self.book.title.update(cx, |s, cx| s.set_value(folder.title.clone(), window, cx));
        self.book.draft = folder;
        self.book.error = None;
        self.open_sub(Sub::Folder, cx);
    }

    fn book_error(&self) -> Option<AnyElement> {
        let text = self.book.error.as_ref()?;
        Some(div().px_3().text_xs().text_color(c(theme::RED)).child(tf!("Не получилось: {text}", "Failed: {text}")).into_any_element())
    }

    pub(super) fn folder_cards(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if !matches!(self.phase, Phase::Ready { .. }) {
            return vec![mac::note(tr("Папки появятся после входа.", "Folders appear after you sign in.")).into_any_element()];
        }
        if !std::mem::replace(&mut self.book.asked, true) {
            let _ = self.tg.cmds.send(Cmd::Folders(Request::Load));
        }
        let ids: Vec<i32> = self.folders.iter().map(|f| f.id).collect();
        let last = ids.len().saturating_sub(1);
        let mut rows = Vec::new();
        for (i, folder) in self.folders.iter().enumerate() {
            let id = folder.id;
            let step = |key: &'static str, icon, up: bool, cx: &mut Context<Self>| {
                let ids = ids.clone();
                mac::icon_button_id((key, i), icon).on_click(cx.listener(move |this, click, _, cx| {
                    cx.stop_propagation();
                    if motion::repeated(click) {
                        return;
                    }
                    if let Some(order) = folders::moved(&ids, id, up) {
                        this.reorder_folders(&order);
                        this.book_request(Request::Order(order), cx);
                    }
                }))
            };
            let up = (i > 0).then(|| step("fo-up", IconName::ChevronUp, true, cx));
            let down = (i < last).then(|| step("fo-down", IconName::ChevronDown, false, cx));
            let edited = folder.clone();
            rows.push(
                mac::row()
                    .id(("fo-row", i))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| this.edit_folder(edited.clone(), window, cx)))
                    .child(mac::label(&folder.title, &folders::summary(folder)))
                    .children(up)
                    .children(down)
                    .child(mac::icon(IconName::ChevronRight, 15., theme::SUB))
                    .into_any_element(),
            );
        }
        rows.push(
            mac::row()
                .id("fo-new")
                .cursor_pointer()
                .on_click(cx.listener(|this, _, window, cx| this.edit_folder(Folder::default(), window, cx)))
                .child(mac::label(tr("Создать папку", "New folder"), ""))
                .child(mac::icon(IconName::Plus, 16., theme::SUB))
                .into_any_element(),
        );
        let mut out = vec![mac::card(rows).into_any_element(), mac::note(tr("Папки общие со всеми вашими устройствами.", "Folders are shared with all your devices.")).into_any_element()];
        out.extend(self.book_error());
        // Уже добавленные Telegram ещё какое-то время предлагает.
        let new: Vec<(Folder, String)> = self.book.suggested.iter().filter(|(f, _)| !self.folders.iter().any(|x| x.title == f.title)).cloned().collect();
        if !new.is_empty() {
            out.push(mac::section_title(tr("Готовые папки", "Recommended folders")).into_any_element());
            let rows = new
                .into_iter()
                .enumerate()
                .map(|(i, (folder, about))| {
                    mac::row()
                        .child(mac::label(&folder.title, &about))
                        .child(small(("fo-add", i), tr("Добавить", "Add"), theme::SUB).on_click(cx.listener(move |this, click, _, cx| {
                            if !motion::repeated(click) {
                                this.book_request(Request::Save(Folder { id: 0, ..folder.clone() }), cx);
                            }
                        })))
                        .into_any_element()
                })
                .collect();
            out.push(mac::card(rows).into_any_element());
        }
        if let Some(on) = self.book.tags {
            out.push(
                mac::card(vec![mac::row()
                    .id("fo-tags")
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.book_request(Request::Tags(!on), cx)))
                    .child(mac::label(tr("Метки папок у чатов", "Folder tags on chats"), tr("Нужен Telegram Premium. Видны в приложениях Telegram", "Needs Telegram Premium. Shown in the Telegram apps")))
                    .child(mac::switch(on))
                    .into_any_element()])
                .into_any_element(),
            );
        }
        out
    }

    /// Порядок виден сразу, ответ сервера его подтвердит или вернёт прежний.
    fn reorder_folders(&mut self, order: &[i32]) {
        let open = self.folder.checked_sub(1).and_then(|i| self.folders.get(i)).map(|f| f.id);
        if self.folder != super::ARCHIVE {
            self.folders.sort_by_key(|f| order.iter().position(|id| *id == f.id));
            if let Some(at) = open.and_then(|id| self.folders.iter().position(|f| f.id == id)) {
                self.folder = at + 1;
            }
        } else {
            self.folders.sort_by_key(|f| order.iter().position(|id| *id == f.id));
        }
    }

    pub(super) fn folder_page(&mut self, sub: Sub, cx: &mut Context<Self>) -> (String, Vec<AnyElement>) {
        if let Sub::FolderChats(include) = sub {
            let title = if include { tr("Добавить в папку", "Include chats") } else { tr("Никогда не показывать", "Exclude chats") };
            return (title.into(), self.folder_chats(include, cx));
        }
        let f = self.book.draft.clone();
        let mut out = vec![mac::card(vec![mac::row_input(&self.book.title).into_any_element()]).into_any_element()];
        type Set = fn(&mut Folder, bool);
        let toggle = |key: &'static str, label: &str, on: bool, set: Set, cx: &mut Context<Self>| {
            mac::row()
                .id(key)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    set(&mut this.book.draft, !on);
                    cx.notify();
                }))
                .child(mac::label(label, ""))
                .child(mac::switch(on))
                .into_any_element()
        };
        let chats = |key: &'static str, label: &str, count: usize, include: bool, cx: &mut Context<Self>| {
            chevron_row(key, label, count.to_string())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.book.search.update(cx, |s, cx| s.set_value("", window, cx));
                    this.open_sub(Sub::FolderChats(include), cx);
                }))
                .into_any_element()
        };
        out.push(mac::section_title(tr("Что показывать", "Include")).into_any_element());
        out.push(
            mac::card(vec![
                chats("fo-in", tr("Выбранные чаты", "Chosen chats"), f.include.len(), true, cx),
                toggle("fo-con", tr("Контакты", "Contacts"), f.contacts, |f, v| f.contacts = v, cx),
                toggle("fo-non", tr("Не контакты", "Non-contacts"), f.non_contacts, |f, v| f.non_contacts = v, cx),
                toggle("fo-gr", tr("Группы", "Groups"), f.groups, |f, v| f.groups = v, cx),
                toggle("fo-ch", tr("Каналы", "Channels"), f.broadcasts, |f, v| f.broadcasts = v, cx),
                toggle("fo-bots", tr("Боты", "Bots"), f.bots, |f, v| f.bots = v, cx),
            ])
            .into_any_element(),
        );
        out.push(mac::section_title(tr("Что скрывать", "Exclude")).into_any_element());
        out.push(
            mac::card(vec![
                chats("fo-out", tr("Выбранные чаты", "Chosen chats"), f.exclude.len(), false, cx),
                toggle("fo-muted", tr("Без звука", "Muted"), f.exclude_muted, |f, v| f.exclude_muted = v, cx),
                toggle("fo-read", tr("Прочитанные", "Read"), f.exclude_read, |f, v| f.exclude_read = v, cx),
                toggle("fo-arch", tr("Из архива", "Archived"), f.exclude_archived, |f, v| f.exclude_archived = v, cx),
            ])
            .into_any_element(),
        );
        out.extend(self.book_error());
        match folders::problem(&f) {
            Some(text) => out.push(mac::note(text).into_any_element()),
            None if self.book.busy => out.push(mac::note(tr("Сохраняется…", "Saving…")).into_any_element()),
            None => out.push(
                mac::primary("fo-save", if f.id == 0 { tr("Создать", "Create") } else { tr("Сохранить", "Save") })
                    .on_click(cx.listener(|this, click, _, cx| {
                        if motion::repeated(click) || this.book.busy {
                            return;
                        }
                        this.book.busy = true;
                        let folder = this.book.draft.clone();
                        this.book_request(Request::Save(folder), cx);
                    }))
                    .into_any_element(),
            ),
        }
        if f.id != 0 {
            let id = f.id;
            out.push(
                mac::card(vec![mac::row()
                    .id("fo-delete")
                    .cursor_pointer()
                    .text_color(c(theme::RED))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let text = tf!("Удалить папку «{}»? Сами чаты останутся.", "Delete the folder “{}”? The chats stay.", this.book.draft.title);
                        this.ask_do(text, tr("Удалить", "Delete"), move |this, _, cx| {
                            this.book.busy = true;
                            this.book_request(Request::Delete(id), cx);
                        }, cx);
                    }))
                    .child(mac::label(tr("Удалить папку", "Delete the folder"), ""))
                    .into_any_element()])
                .into_any_element(),
            );
        }
        (if f.id == 0 { tr("Новая папка", "New folder") } else { tr("Папка", "Folder") }.into(), out)
    }

    /// Отметки у чатов: выбранные сверху, дальше найденные.
    fn folder_chats(&mut self, include: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let query = self.book.search.read(cx).value().to_lowercase();
        let chosen: HashSet<i64> = if include { &self.book.draft.include } else { &self.book.draft.exclude }.iter().copied().collect();
        let hide = privacy::on();
        let mut found: Vec<(i64, String)> = self.chats.iter().filter(|ch| ch.name.to_lowercase().contains(&query)).map(|ch| (ch.id, privacy::chat_name(hide, ch))).collect();
        found.sort_by_key(|(id, _)| !chosen.contains(id));
        found.truncate(100.max(chosen.len()));
        let mut out = vec![mac::field(&self.book.search).into_any_element()];
        if found.is_empty() {
            out.push(mac::note(tr("Ничего не найдено", "Nothing found")).into_any_element());
            return out;
        }
        let rows = found
            .into_iter()
            .enumerate()
            .map(|(i, (chat, name))| {
                let on = chosen.contains(&chat);
                mac::row()
                    .id(("fo-chat", i))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let f = &mut this.book.draft;
                        f.include.retain(|id| *id != chat);
                        f.exclude.retain(|id| *id != chat);
                        if !on {
                            if include { &mut f.include } else { &mut f.exclude }.push(chat);
                        }
                        cx.notify();
                    }))
                    .child(mac::avatar(chat, &name, self.avatars.get(&chat).cloned(), 32.))
                    .child(mac::label(&name, ""))
                    .child(mac::icon(if on { IconName::CircleCheck } else { IconName::Plus }, 18., if on { theme::FG } else { theme::SUB }))
                    .into_any_element()
            })
            .collect();
        out.push(mac::card(rows).into_any_element());
        out
    }
}
