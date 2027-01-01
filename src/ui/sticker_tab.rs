//! Вкладки стикеров и GIF в панели эмодзи: избранное, недавние, установленные наборы, сохранённые GIF.
//! Наборы и картинки запрашиваются, только когда их показывают.

use super::touch::Touch as _;
use crate::lang::tr;
use std::{cell::RefCell, collections::{HashMap, HashSet}, path::PathBuf, rc::Rc};

use gpui_kit::{assets::IconName, prelude::FluentBuilder as _, *};
use tokio::sync::mpsc::UnboundedSender;

use crate::{
    model::{Cmd, Sticker},
    theme::{self, c},
};

/// Столбцы и высота ячейки: стикеры и GIF.
const STICKER: (usize, f32) = (5, 62.);
const GIF: (usize, f32) = (3, 88.);

/// Что открыто во вкладке стикеров.
#[derive(Clone, Copy, Default, PartialEq)]
enum Tab {
    Faved,
    #[default]
    Recent,
    Set(i64),
    Gifs,
}

#[derive(Default)]
pub(super) struct Stickers {
    pub faved: Vec<Sticker>,
    pub recent: Vec<Sticker>,
    /// Сохранённые GIF; `None` — ещё не пришли.
    pub gifs: Option<Vec<Sticker>>,
    /// Номер и название набора.
    pub sets: Vec<(i64, String)>,
    pub loaded: HashMap<i64, Vec<Sticker>>,
    pub thumbs: HashMap<i64, PathBuf>,
    /// Поиск GIF: запрос, найденное и с чего продолжить. `None` внутри — ещё ищем.
    search: Option<(String, Option<Vec<Sticker>>, String)>,
    chosen: Tab,
    listed: bool,
    gifs_listed: bool,
    asked_sets: HashSet<i64>,
    asked_thumbs: HashSet<i64>,
}

impl Stickers {
    /// Вкладку открыли заново: списки обновляются, а несостоявшееся запрашивается ещё раз.
    pub fn reopen(&mut self) {
        self.listed = false;
        self.gifs_listed = false;
        self.asked_sets.clear();
        self.asked_thumbs.clear();
        // Старые картинки кэш мог уже удалить.
        self.thumbs.retain(|_, path| path.exists());
    }

    /// В поле поиска GIF набрали другое; пусто — снова показываем сохранённые.
    pub fn gifs_asked(&mut self, query: &str) {
        self.search = (!query.is_empty()).then(|| (query.to_string(), None, String::new()));
    }

    pub fn gifs_found(&mut self, query: &str, offset: &str, list: Vec<Sticker>, next: String) {
        let Some(now) = self.search.as_mut().filter(|now| now.0 == query) else { return };
        match &mut now.1 {
            Some(old) if !offset.is_empty() => {
                let known: HashSet<i64> = old.iter().map(|s| s.id).collect();
                old.extend(list.into_iter().filter(|s| !known.contains(&s.id)));
            }
            old => *old = Some(list),
        }
        now.2 = next;
    }

    /// Готовые картинки и номера тех, что пора попросить.
    pub fn pictures(&mut self, ids: impl Iterator<Item = i64>) -> (HashMap<i64, PathBuf>, Vec<i64>) {
        let (mut ready, mut missing) = (HashMap::new(), Vec::new());
        for id in ids {
            match self.thumbs.get(&id) {
                Some(path) => drop(ready.insert(id, path.clone())),
                None if self.asked_thumbs.insert(id) => missing.push(id),
                None => {}
            }
        }
        (ready, missing)
    }

    /// Открытое исчезло из новых списков (набор удалили, избранное опустело): показываем недавние.
    pub fn settle(&mut self) {
        let gone = match self.chosen {
            Tab::Faved => self.faved.is_empty(),
            Tab::Set(set) => !self.sets.iter().any(|(id, _)| *id == set),
            _ => false,
        };
        if gone {
            self.chosen = Tab::Recent;
        }
    }

    fn list(&self, tab: Tab) -> &[Sticker] {
        match tab {
            Tab::Faved => &self.faved,
            Tab::Recent => &self.recent,
            Tab::Set(set) => self.loaded.get(&set).map(Vec::as_slice).unwrap_or_default(),
            Tab::Gifs if self.search.is_some() => self.search.as_ref().and_then(|s| s.1.as_deref()).unwrap_or_default(),
            Tab::Gifs => self.gifs.as_deref().unwrap_or_default(),
        }
    }
}

type OnSend = Rc<dyn Fn(i64, &mut App)>;
type Redraw = Rc<dyn Fn(&mut App)>;

pub(super) fn view(
    gifs: bool,
    search: Option<AnyElement>,
    state: &Rc<RefCell<Stickers>>,
    cmds: &UnboundedSender<Cmd>,
    on_send: OnSend,
    redraw: Redraw,
) -> AnyElement {
    let (chosen, sets, count, waiting, faved, query) = {
        let st = &mut *state.borrow_mut();
        let chosen = if gifs { Tab::Gifs } else { st.chosen };
        if gifs && !st.gifs_listed {
            st.gifs_listed = true;
            let _ = cmds.send(Cmd::Gifs);
        }
        if !gifs && !st.listed {
            st.listed = true;
            let _ = cmds.send(Cmd::Stickers);
        }
        if let Tab::Set(set) = chosen {
            if !st.loaded.contains_key(&set) && st.asked_sets.insert(set) {
                let _ = cmds.send(Cmd::StickerSet { set });
            }
        }
        let waiting = match chosen {
            Tab::Set(set) => !st.loaded.contains_key(&set),
            Tab::Gifs => st.search.as_ref().map_or(st.gifs.is_none(), |s| s.1.is_none()),
            _ => false,
        };
        (chosen, st.sets.clone(), st.list(chosen).len(), waiting, !st.faved.is_empty(), st.search.as_ref().filter(|_| gifs).map(|s| s.0.clone()))
    };
    let chip = |id: usize, tab: Tab, title: String| {
        let (state, redraw) = (state.clone(), redraw.clone());
        div()
            .id(("sticker-set", id))
            .flex_none()
            .px_2()
            .py_1()
            .rounded(px(8.))
            .text_sm()
            .cursor_pointer()
            .wash(c(theme::DIALOG_ACTIVE))
            .when(tab == chosen, |d| d.bg(c(theme::DIALOG_ACTIVE)))
            .child(title)
            .on_click(move |_, _, cx| {
                state.borrow_mut().chosen = tab;
                redraw(cx);
            })
    };
    let chips = faved
        .then(|| chip(0, Tab::Faved, tr("Избранные", "Favourites").into()))
        .into_iter()
        .chain(std::iter::once(chip(1, Tab::Recent, tr("Недавние", "Recent").into())))
        .chain(sets.iter().enumerate().map(|(i, (set, title))| chip(i + 2, Tab::Set(*set), title.chars().take(24).collect())));
    let body = if count == 0 {
        let empty = match chosen {
            _ if waiting => tr("Загрузка…", "Loading…"),
            Tab::Gifs if query.is_some() => tr("Ничего не нашлось", "Nothing found"),
            Tab::Gifs => tr("Сохранённых GIF нет. Добавить: правый щелчок по GIF в чате", "No saved GIFs. To add one, right-click a GIF in a chat"),
            Tab::Set(_) => tr("В наборе ничего нет", "The set is empty"),
            _ => tr("Недавних пока нет", "No recent ones yet"),
        };
        div().flex_1().flex().items_center().justify_center().px_4().text_center().text_sm().opacity(0.6).child(empty).into_any_element()
    } else {
        let (state, cmds) = (state.clone(), cmds.clone());
        // Рисуются только видимые ряды, поэтому и картинки качаются только для них.
        let (cols, cell) = if gifs { GIF } else { STICKER };
        let key = match chosen {
            Tab::Set(set) => set as u64,
            Tab::Recent => 0,
            Tab::Faved => 1,
            Tab::Gifs => 2,
        };
        // Свой список: из него можно и убрать.
        let own = matches!(chosen, Tab::Faved | Tab::Gifs) && query.is_none();
        let id = SharedString::from(format!("sticker-grid-{key}-{}", query.unwrap_or_default()));
        uniform_list(id, count.div_ceil(cols), move |rows, _, _| {
            let st = &mut *state.borrow_mut();
            // Список берём по частям: рядом меняется `asked_thumbs`.
            let shown: Vec<Sticker> = st.list(chosen).iter().skip(rows.start * cols).take(rows.len() * cols).cloned().collect();
            let first = rows.start;
            if gifs && rows.end * cols >= st.list(chosen).len() {
                if let Some((query, Some(_), next)) = &mut st.search {
                    if !next.is_empty() {
                        let _ = cmds.send(Cmd::Inline(crate::inline::Request::Gifs { query: query.clone(), offset: std::mem::take(next) }));
                    }
                }
            }
            let mut missing = Vec::new();
            let out = rows
                .map(|row| {
                    let cells = shown.iter().enumerate().skip((row - first) * cols).take(cols).map(|(i, sticker)| {
                        let i = first * cols + i;
                        let id = sticker.id;
                        let picture = match st.thumbs.get(&id) {
                            Some(path) => {
                                let fit = if gifs { ObjectFit::Cover } else { ObjectFit::Contain };
                                img(crate::photo::file(path.clone())).w(relative(if gifs { 0.96 } else { 0.9 })).h(px(cell - 6.)).rounded(px(6.)).object_fit(fit).into_any_element()
                            },
                            None => {
                                if st.asked_thumbs.insert(id) {
                                    missing.push(id);
                                }
                                div().text_2xl().child(sticker.emoji.clone()).into_any_element()
                            }
                        };
                        let on_send = on_send.clone();
                        let group = SharedString::from(format!("sticker-{i}"));
                        let cmds = cmds.clone();
                        let remove = own.then(|| {
                            div()
                                .id(("sticker-remove", i))
                                .absolute()
                                .top(px(3.))
                                .right(px(3.))
                                .size(px(18.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .bg(c(theme::COMPOSE))
                                .invisible()
                                .group_hover(group.clone(), |s| s.visible())
                                .child(super::mac::icon(IconName::Close, 11., theme::FG))
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    let _ = cmds.send(Cmd::ForgetMedia { id, gif: gifs });
                                })
                        });
                        div()
                            .id(("sticker", i))
                            .group(group)
                            .relative()
                            .min_w_0()
                            .w(relative(1. / cols as f32))
                            .h(px(cell))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(8.))
                            .cursor_pointer()
                            .wash(c(theme::DIALOG_ACTIVE))
                            .child(picture)
                            .children(remove)
                            .on_click(move |_, _, cx| on_send(id, cx))
                    });
                    // Без своей ширины ряд брал её по картинкам и не помещался в панель.
                    div().w_full().flex().h(px(cell)).children(cells.collect::<Vec<_>>())
                })
                .collect::<Vec<_>>();
            if !missing.is_empty() {
                let _ = cmds.send(Cmd::StickerThumbs { ids: missing });
            }
            out
        })
        .flex_1()
        .min_h_0()
        // Место под переключатель внизу панели.
        .pb(px(52.))
        .into_any_element()
    };
    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .children(search)
        .when(!gifs, |d| d.child(div().id("sticker-sets").flex_none().w_full().min_w_0().flex().gap_1().overflow_x_scroll().children(chips)))
        .child(body)
        .into_any_element()
}
