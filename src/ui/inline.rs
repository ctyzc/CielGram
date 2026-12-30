//! Ответы бота над полем ввода («@gif котик»), стикеры к эмодзи и поиск во вкладке GIF.

use std::time::Duration;

use gpui_kit::{
    assets::IconName,
    component::input::{InputEvent, InputState},
    prelude::FluentBuilder as _,
    *,
};

use super::{Cielgram, compose, mac, motion, touch::Touch as _};
use crate::{
    inline::{self, Found, Item, Reply, Request},
    lang::tr,
    model::{Cmd, Sticker},
    theme::{self, c},
};

/// Сколько ждать после последней буквы, прежде чем спрашивать бота.
const PAUSE: Duration = Duration::from_millis(350);
/// Плитка — по три в ряд, строк видно пять.
const COLUMNS: usize = 3;
const TILE: f32 = 96.;
const ROW: f32 = 52.;

#[derive(Default)]
pub(super) struct Inline {
    /// О чём спрошено последним: чат, бот и запрос.
    asked: Option<(i64, String, String)>,
    found: Option<Found>,
    /// Начало части, которая уже в пути.
    more: String,
    /// Эмодзи из поля и подходящие к нему стикеры.
    stickers: Option<(String, Vec<Sticker>)>,
    /// Закрытое крестиком или Esc: тот же текст снова не открывает.
    dismissed: String,
    /// Поле поиска вкладки GIF.
    gif_search: Option<Entity<InputState>>,
}

impl Cielgram {
    /// В поле ввода что-то поменялось: вопрос боту уходит, когда печатать перестали.
    pub(super) fn inline_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.compose.read(cx).value().to_string();
        let chat = self.selected.filter(|_| self.editing.is_none() && self.staged.is_empty());
        let ask = chat.zip(inline::asked(&text)).map(|(chat, (bot, query))| (chat, bot.to_string(), query.to_string()));
        // Другой бот или чат: прежний ответ уже ни к чему. Тот же бот — ответ остаётся до нового.
        let same = |a: &Option<(i64, String, String)>| a.as_ref().zip(ask.as_ref()).is_some_and(|(a, b)| (a.0, &a.1) == (b.0, &b.1));
        if !same(&self.inline.asked) {
            self.inline.asked = None;
            self.inline.found = None;
        }
        if text != self.inline.dismissed {
            self.inline.dismissed.clear();
        }
        let emoji = chat.is_some().then(|| text.trim().to_string()).filter(|t| crate::emoji::only(t) == Some(1) && crate::extras::option(|o| o.sticker_hints));
        if self.inline.stickers.as_ref().map(|s| &s.0) != emoji.as_ref() {
            self.inline.stickers = None;
        }
        if ask.is_none() && emoji.is_none() || !self.inline.dismissed.is_empty() {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            this.update(cx, |this, cx| {
                if this.selected != chat || this.compose.read(cx).value() != text {
                    return;
                }
                if let Some(ask) = ask.filter(|a| this.inline.asked.as_ref() != Some(a)) {
                    let (chat, bot, query) = ask.clone();
                    this.inline.asked = Some(ask);
                    this.inline.more.clear();
                    this.send_cmd(Cmd::Inline(Request::Ask { chat, bot, query, offset: String::new() }));
                }
                if let Some(emoji) = emoji.filter(|_| this.inline.stickers.is_none()) {
                    this.inline.stickers = Some((emoji.clone(), Vec::new()));
                    this.send_cmd(Cmd::Inline(Request::Stickers { emoji }));
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn inline_event(&mut self, reply: Reply, cx: &mut Context<Self>) {
        match reply {
            Reply::Found { chat, bot, query, offset, found } => {
                if self.inline.asked.as_ref() != Some(&(chat, bot, query)) {
                    return;
                }
                match (found, &mut self.inline.found) {
                    (Some(more), Some(old)) if !offset.is_empty() => inline::extend(old, more),
                    (None, Some(old)) if !offset.is_empty() => old.next.clear(),
                    (found, old) => *old = found,
                }
            }
            Reply::Gifs { query, offset, list, next } => self.sticker_tab.borrow_mut().gifs_found(&query, &offset, list, next),
            Reply::Stickers { emoji, list } => {
                if let Some(now) = self.inline.stickers.as_mut().filter(|now| now.0 == emoji) {
                    now.1 = list;
                }
            }
        }
        cx.notify();
    }

    fn inline_dismiss(&mut self, cx: &mut Context<Self>) {
        self.inline.dismissed = self.compose.read(cx).value().to_string();
        cx.notify();
    }

    /// Esc прячет ответ бота или стикеры. `true` — прятать было что.
    pub(super) fn inline_escape(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.inline.dismissed.is_empty() && (self.inline.found.is_some() || self.inline.stickers.as_ref().is_some_and(|s| !s.1.is_empty()));
        if open {
            self.inline_dismiss(cx);
        }
        open
    }

    fn inline_done(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.inline.asked = None;
        self.inline.found = None;
        self.inline.stickers = None;
        self.compose.update(cx, |s, cx| {
            compose::put(s, "", window, cx);
            s.focus(window, cx);
        });
        self.draft_typed(window, cx);
        cx.notify();
    }

    fn inline_send(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.inline.asked.as_ref().map(|a| a.0).filter(|chat| Some(*chat) == self.selected) else { return };
        let reply_to = self.take_reply();
        self.dispatch(Cmd::Inline(Request::Send { chat, reply_to, query_id: item.query_id, id: item.id.clone() }));
        self.inline_done(window, cx);
    }

    /// То, что стоит над полем ввода: ответ бота или стикеры к эмодзи.
    pub(super) fn inline_panel(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.inline.dismissed.is_empty() || self.editing.is_some() {
            return None;
        }
        self.bot_panel(cx).or_else(|| self.sticker_strip(cx))
    }

    fn bot_panel(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (chat, bot, query) = self.inline.asked.clone().filter(|a| Some(a.0) == self.selected)?;
        let found = self.inline.found.as_ref()?;
        let (count, gallery) = (found.items.len(), found.gallery);
        let switch = found.switch.clone().map(|(text, start)| {
            let url = format!("https://t.me/{bot}?start={start}");
            mac::link("inline-switch", &text).on_click(cx.listener(move |this, _, window, cx| this.open_link(&url, window, cx)))
        });
        let head = div()
            .flex_none()
            .h(px(30.))
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .text_sm()
            .text_color(c(theme::SUB))
            .child(div().flex_1().min_w_0().truncate().child(if count == 0 { tf!("@{bot}: ничего не нашлось", "@{bot}: nothing found") } else { format!("@{bot}") }))
            .children(switch)
            .child(mac::icon_button("inline-close", IconName::Close).size(px(24.)).on_click(cx.listener(|this, _, _, cx| this.inline_dismiss(cx))));
        let columns = if gallery { COLUMNS } else { 1 };
        let lines = count.div_ceil(columns);
        let height = if gallery { TILE } else { ROW };
        let list = (count > 0).then(|| {
            let key = SharedString::from(format!("inline-{chat}-{bot}-{query}"));
            uniform_list(key, lines, cx.processor(move |this: &mut Self, range: std::ops::Range<usize>, _, cx| this.inline_rows(range, columns, cx)))
                .h(px(height * (lines as f32).min(if gallery { 2.5 } else { 4.5 })))
                .px_1()
        });
        let card = card().child(head).children(list);
        Some(motion::enter(div().px_3().pb_1().child(card), "inline-enter", theme::MENU, |el, t| el.opacity(t)).into_any_element())
    }

    fn inline_rows(&mut self, range: std::ops::Range<usize>, columns: usize, cx: &mut Context<Self>) -> Vec<Div> {
        let Some(found) = &self.inline.found else { return Vec::new() };
        // Долистали почти до конца: пора за следующей частью.
        if !found.next.is_empty() && found.next != self.inline.more && (range.end + 2) * columns >= found.items.len() {
            if let Some((chat, bot, query)) = self.inline.asked.clone() {
                self.inline.more = found.next.clone();
                self.send_cmd(Cmd::Inline(Request::Ask { chat, bot, query, offset: found.next.clone() }));
            }
        }
        let gallery = found.gallery;
        let items: Vec<(usize, Item)> = found.items.iter().cloned().enumerate().skip(range.start * columns).take(range.len() * columns).collect();
        let pictures = self.pictures(items.iter().filter_map(|(_, item)| item.thumb));
        let mut cells = items.into_iter().map(|(i, item)| {
            let picture = item.thumb.and_then(|id| pictures.get(&id).cloned());
            let (title, note) = (item.title.clone(), item.note.clone());
            let cell = div().id(("inline", i)).cursor_pointer().overflow_hidden().rounded(px(8.)).wash(c(theme::DIALOG_ACTIVE)).on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                if !motion::repeated(ev) {
                    this.inline_send(&item, window, cx);
                }
            }));
            if gallery {
                return cell.w(relative(1. / COLUMNS as f32)).h(px(TILE)).p(px(2.)).child(match picture {
                    Some(path) => img(crate::photo::file(path)).size_full().rounded(px(6.)).object_fit(ObjectFit::Cover).into_any_element(),
                    None => div().size_full().rounded(px(6.)).bg(c(theme::DIALOG_OVER)).p_2().text_xs().text_color(c(theme::SUB)).overflow_hidden().child(title).into_any_element(),
                });
            }
            let letter = title.chars().next().unwrap_or('•').to_uppercase().to_string();
            cell.w_full()
                .h(px(ROW))
                .px_2()
                .flex()
                .items_center()
                .gap_3()
                .child(match picture {
                    Some(path) => img(crate::photo::file(path)).flex_none().size(px(40.)).rounded(px(8.)).object_fit(ObjectFit::Cover).into_any_element(),
                    None => div().flex_none().size(px(40.)).rounded(px(8.)).bg(c(theme::DIALOG_OVER)).flex().items_center().justify_center().child(letter).into_any_element(),
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .child(div().truncate().font_weight(FontWeight::MEDIUM).child(title))
                        .when(!note.is_empty(), |d| d.child(div().truncate().text_xs().text_color(c(theme::SUB)).child(note))),
                )
        });
        let mut rows = Vec::new();
        for _ in range {
            rows.push(div().w_full().flex().children(cells.by_ref().take(columns).collect::<Vec<_>>()));
        }
        rows
    }

    /// Уже скачанные картинки; недостающие просит скачать.
    fn pictures(&self, ids: impl Iterator<Item = i64>) -> std::collections::HashMap<i64, std::path::PathBuf> {
        let (ready, missing) = self.sticker_tab.borrow_mut().pictures(ids);
        if !missing.is_empty() {
            self.send_cmd(Cmd::StickerThumbs { ids: missing });
        }
        ready
    }

    fn sticker_strip(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (emoji, list) = self.inline.stickers.as_ref().filter(|s| !s.1.is_empty())?;
        let (emoji, list) = (emoji.clone(), list.iter().take(30).cloned().collect::<Vec<_>>());
        let pictures = self.pictures(list.iter().map(|s| s.id));
        let cells: Vec<_> = list
            .into_iter()
            .map(|s| {
                let id = s.id;
                div()
                    .id(("hint-sticker", id as usize))
                    .flex_none()
                    .size(px(64.))
                    .p_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .wash(c(theme::DIALOG_ACTIVE))
                    .child(match pictures.get(&id) {
                        Some(path) => img(crate::photo::file(path.clone())).size_full().object_fit(ObjectFit::Contain).into_any_element(),
                        None => div().text_2xl().child(s.emoji.clone()).into_any_element(),
                    })
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        if !motion::repeated(ev) {
                            this.send_sticker_now(id, cx);
                            this.inline_done(window, cx);
                        }
                    }))
            })
            .collect();
        let strip = div().id(SharedString::from(format!("hint-stickers-{emoji}"))).p_1().flex().overflow_x_scroll().children(cells);
        Some(motion::enter(div().px_3().pb_1().child(card().child(strip)), "inline-enter", theme::MENU, |el, t| el.opacity(t)).into_any_element())
    }

    /// Поле поиска над сеткой GIF.
    pub(super) fn gif_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(field) = &self.inline.gif_search {
            return field.clone();
        }
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Поиск GIF", "Search GIFs")));
        cx.subscribe_in(&field, window, |this, field, ev: &InputEvent, window, cx| {
            if !matches!(ev, InputEvent::Change) {
                return;
            }
            let query = field.read(cx).value().trim().to_string();
            this.sticker_tab.borrow_mut().gifs_asked(&query);
            cx.notify();
            if query.is_empty() {
                return;
            }
            let field = field.clone();
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(PAUSE).await;
                this.update(cx, |this, cx| {
                    if field.read(cx).value().trim() == query {
                        this.send_cmd(Cmd::Inline(Request::Gifs { query, offset: String::new() }));
                    }
                })
                .ok();
            })
            .detach();
        })
        .detach();
        self.inline.gif_search = Some(field.clone());
        field
    }
}

fn card() -> Div {
    div().flex().flex_col().rounded(px(theme::R_BOX)).bg(c(theme::COMPOSE)).border_1().border_color(c(theme::BORDER)).overflow_hidden()
}
