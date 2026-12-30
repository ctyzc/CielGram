//! Контакт, место и кубик в ленте и окно «Геопозиция».

use gpui_kit::{assets::IconName, component::input::{InputEvent, InputState}, prelude::FluentBuilder as _, *};

use super::{Cielgram, MediaState, Visual, album::round, contact::Line, fmt_time, mac, sheets::Sheet, touch::Touch as _};
use crate::{
    cards::{self, Card, Place, Reply, Request},
    lang::tr,
    model::{Cmd, Msg},
    theme::{self, c},
};

/// Карта в пузыре.
const MAP: (f32, f32) = (320., 180.);
const DICE: f32 = 160.;

pub(super) fn of(m: &Msg) -> Option<&Card> {
    m.media.as_ref()?.card.as_deref()
}

/// Кубик лежит без пузыря, как стикер.
pub(super) fn bare(m: &Msg) -> bool {
    matches!(of(m), Some(Card::Dice { .. }))
}

/// Карта с булавкой; щелчок открывает место в браузере.
pub(super) fn map(m: &Msg, st: &MediaState) -> Option<Visual> {
    let Some(Card::Place { place, .. }) = of(m) else { return None };
    let (id, url) = (m.id, place.url());
    let picture = st.previews.get(&(m.chat_id, m.id)).cloned();
    let draw = move |corners: Corners<Pixels>| {
        let tile = match picture {
            Some(path) => round(img(crate::photo::file(path)).size_full().object_fit(ObjectFit::Cover), corners).into_any_element(),
            None => round(div().size_full().bg(hsla(0., 0., 0.5, 0.25)), corners).into_any_element(),
        };
        // Остриё булавки стоит ровно в точке.
        let pin = div()
            .absolute()
            .left(px(MAP.0 / 2. - 18.))
            .top(px(MAP.1 / 2. - 42.))
            .size(px(36.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(c(theme::RED))
            .border_2()
            .border_color(c(0xffffff))
            .child(mac::icon(IconName::MapPin, 20., 0xffffff));
        let foot = div().absolute().left(px(MAP.0 / 2. - 3.)).top(px(MAP.1 / 2. - 4.)).size(px(6.)).rounded_full().bg(c(theme::RED)).border_1().border_color(c(0xffffff));
        div()
            .id(("place", id as usize))
            .relative()
            .w(px(MAP.0))
            .h(px(MAP.1))
            .cursor_pointer()
            .child(tile)
            .child(foot)
            .child(pin)
            .on_click(move |_, _, cx| crate::desktop::open_url(cx, &url))
            .into_any_element()
    };
    Some(Visual { width: MAP.0, draw: Box::new(draw) })
}

/// Подпись под картой: заведение или до какого времени место обновляется.
pub(super) fn caption(m: &Msg) -> Option<AnyElement> {
    let Some(Card::Place { place, until }) = of(m) else { return None };
    let (title, note) = if *until > 0 {
        let left = *until > crate::days::now();
        let note = if left { tf!("обновляется до {}", "updates until {}", fmt_time(*until)) } else { tr("завершена", "ended").to_string() };
        (tr("Трансляция геопозиции", "Live location").to_string(), note)
    } else if !place.title.is_empty() {
        (place.title.clone(), place.address.clone())
    } else {
        return None;
    };
    Some(
        div()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .children((!note.is_empty()).then(|| div().text_sm().opacity(0.7).child(note)))
            .into_any_element(),
    )
}

/// Контакт или кубик внутри строки ленты. `can_add` — этого человека ещё нет в контактах.
pub(super) fn view(m: &Msg, st: &MediaState, can_add: bool, picture: Option<std::path::PathBuf>, weak: &WeakEntity<Cielgram>) -> Option<AnyElement> {
    match of(m)? {
        Card::Dice { emoji, value } => Some(dice(m, emoji, *value, st)),
        Card::Contact { name, phone, user } => {
            let ink = if m.outgoing { theme::out_fg() } else { theme::FG };
            let user = *user;
            let shown = if name.is_empty() { tr("Без имени", "No name") } else { name.as_str() };
            let number = if phone.is_empty() { tr("номер скрыт", "number hidden").to_string() } else { crate::phone::format(phone) };
            let button = |id: &'static str, text: &str| {
                div()
                    .id((id, m.id as usize))
                    .flex_1()
                    .h(px(30.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(theme::R_BUTTON))
                    .bg(c(ink).opacity(0.12))
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .ink(ink)
                    .child(text.to_string())
            };
            let (w, who) = (weak.clone(), shown.to_string());
            let write = (user != 0).then(|| {
                button("card-write", tr("Написать", "Message")).on_click(move |_, window, cx| {
                    w.update(cx, |this, cx| {
                        if !this.selecting() {
                            this.write_to(user, &who, window, cx);
                        }
                    })
                    .ok();
                })
            });
            let (w, who, number_to) = (weak.clone(), shown.to_string(), phone.clone());
            let add = (user != 0 && can_add).then(|| {
                button("card-add", tr("Добавить", "Add")).on_click(move |_, window, cx| {
                    w.update(cx, |this, cx| {
                        if !this.selecting() {
                            this.open_person(user, &who, &number_to, window, cx);
                        }
                    })
                    .ok();
                })
            });
            let copy = (user == 0 && !phone.is_empty()).then(|| {
                let phone = format!("+{}", phone.trim_start_matches('+'));
                button("card-copy", tr("Копировать номер", "Copy number")).on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(phone.clone())))
            });
            Some(
                div()
                    .w(px(260.))
                    .max_w_full()
                    .py_1()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div().flex().items_center().gap_3().child(mac::avatar(user, shown, picture, 40.)).child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(shown.to_string()))
                                .child(div().truncate().text_sm().opacity(0.7).child(number)),
                        ),
                    )
                    .child(div().flex().gap_2().children(write).children(add).children(copy))
                    .into_any_element(),
            )
        }
        Card::Place { .. } | Card::Todo(_) => None,
    }
}

fn dice(m: &Msg, emoji: &str, value: i32, st: &MediaState) -> AnyElement {
    if let Some(faces) = cards::slots(value).filter(|_| emoji == "🎰") {
        let win = faces[0] == faces[1] && faces[1] == faces[2];
        let reels = faces.map(|face| {
            div()
                .w(px(50.))
                .h(px(60.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .bg(c(0xf4f4f6))
                .text_color(c(0x1c1c1e))
                .map(|d| match face {
                    "BAR" => d.text_size(px(18.)).font_weight(FontWeight::BOLD),
                    "7" => d.text_size(px(40.)).font_weight(FontWeight::BLACK).text_color(c(0xd0202a)),
                    _ => d.text_size(px(30.)),
                })
                .child(face)
        });
        return div()
            .p(px(10.))
            .mb(px(18.))
            .flex()
            .gap(px(6.))
            .rounded(px(16.))
            .bg(c(if win { 0xd9a321 } else { 0xb3262e }))
            .children(reels)
            .into_any_element();
    }
    let holder = div().size(px(DICE));
    match st.previews.get(&(m.chat_id, m.id)).and_then(|p| st.stickers.show(p)) {
        Some(picture) => holder.child(img(ImageSource::from(picture)).size(px(DICE)).object_fit(ObjectFit::Contain)).into_any_element(),
        // Анимации нет: эмодзи и выпавшее число.
        None => holder
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(div().text_size(px(72.)).line_height(px(90.)).child(emoji.to_string()))
            .child(div().text_sm().child(value.max(0).to_string()))
            .into_any_element(),
    }
}

#[derive(Clone)]
pub(super) struct PlaceForm {
    pub chat: i64,
    /// Координаты или ссылка, а когда точка выбрана — поиск заведений.
    line: Line,
    find: Line,
    at: Option<(f64, f64)>,
    looking: bool,
    nearby: Option<Vec<Place>>,
    error: Option<String>,
}

impl Cielgram {
    /// «Написать» в присланном контакте.
    fn write_to(&mut self, user: i64, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.chats.iter().any(|c| c.id == user) {
            self.open_chat(user, window, cx);
        } else {
            self.send_cmd(Cmd::Group(crate::groups::Request::Open { user, name: name.to_string() }));
        }
    }

    /// Меню скрепки → «Геопозиция».
    pub(super) fn open_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.selected else { return };
        let line = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Координаты или ссылка на карту", "Coordinates or a map link")));
        let find = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Найти место рядом", "Find a place nearby")));
        cx.subscribe_in(&line, window, |this, line, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                let text = line.read(cx).value().to_string();
                let at = cards::parse_place(&text);
                this.place_at(at, cx);
            }
        })
        .detach();
        cx.subscribe_in(&find, window, |this, find, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                let query = find.read(cx).value().trim().to_string();
                this.look_nearby(query, cx);
            }
        })
        .detach();
        line.update(cx, |s, cx| s.focus(window, cx));
        self.sheet = Some(Sheet::Place(PlaceForm { chat, line, find, at: None, looking: false, nearby: None, error: None }));
        cx.notify();
    }

    fn place_at(&mut self, at: Option<(f64, f64)>, cx: &mut Context<Self>) {
        let Some(Sheet::Place(form)) = &mut self.sheet else { return };
        if form.at == at {
            return;
        }
        (form.at, form.nearby, form.error) = (at, None, None);
        self.look_nearby(String::new(), cx);
    }

    fn look_nearby(&mut self, query: String, cx: &mut Context<Self>) {
        let Some(Sheet::Place(form)) = &mut self.sheet else { return };
        form.nearby = None;
        if let Some((lat, lon)) = form.at {
            self.send_cmd(Cmd::Card(Request::Nearby { lat, lon, query }));
        }
        cx.notify();
    }

    fn find_me(&mut self, cx: &mut Context<Self>) {
        let Some(Sheet::Place(form)) = &mut self.sheet else { return };
        if std::mem::replace(&mut form.looking, true) {
            return;
        }
        form.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let found = cx.background_executor().spawn(async { crate::whereami::find() }).await;
            this.update(cx, |this, cx| {
                let Some(Sheet::Place(form)) = &mut this.sheet else { return };
                form.looking = false;
                match found {
                    Ok(at) => this.place_at(Some(at), cx),
                    Err(e) => form.error = Some(e),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn cards_event(&mut self, reply: Reply, cx: &mut Context<Self>) {
        let Reply::Nearby { query, list } = reply;
        if let Some(Sheet::Place(form)) = &mut self.sheet
            && form.find.read(cx).value().trim() == query
        {
            form.nearby = Some(list);
            cx.notify();
        }
    }

    fn send_place(&mut self, chat: i64, place: Place, cx: &mut Context<Self>) {
        self.sheet = None;
        if self.selected == Some(chat) {
            let reply_to = self.take_reply();
            self.dispatch(Cmd::Card(Request::Place { chat, reply_to, place }));
        }
        cx.notify();
    }

    pub(super) fn place_view(&self, form: &PlaceForm, cx: &mut Context<Self>) -> Div {
        let chat = form.chat;
        let close = mac::close_button("place-close").on_click(cx.listener(|this, _, _, cx| this.close_sheet(cx)));
        let row = |id: usize, icon: IconName, title: String, note: String| {
            mac::row()
                .id(("place-row", id))
                .justify_start()
                .gap_3()
                .cursor_pointer()
                .wash(c(theme::DIALOG_OVER))
                .child(mac::icon(icon, 18., theme::DIALOG_TEXT))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(title))
                        .children((!note.is_empty()).then(|| div().truncate().text_sm().text_color(c(theme::SUB)).child(note))),
                )
        };
        let me = row(0, IconName::Navigation, if form.looking { tr("Определяю…", "Looking…") } else { tr("Моё местоположение", "My location") }.into(), String::new())
            .on_click(cx.listener(|this, _, _, cx| this.find_me(cx)))
            .into_any_element();
        let typed = !form.line.read(cx).value().trim().is_empty();
        let wrong = (typed && form.at.is_none()).then(|| tr("Например: 44.8176, 20.4569 или ссылка из Google и Яндекс Карт", "For example: 44.8176, 20.4569 or a Google or Yandex Maps link"));
        let picked = form.at.map(|(lat, lon)| {
            let place = Place::point(lat, lon);
            let note = place.coordinates();
            let send = row(1, IconName::MapPin, tr("Отправить эту точку", "Send this point").into(), note).on_click(cx.listener(move |this, _, _, cx| this.send_place(chat, place.clone(), cx)));
            let rows: Vec<AnyElement> = form
                .nearby
                .iter()
                .flatten()
                .cloned()
                .enumerate()
                .map(|(i, place)| {
                    row(i + 2, IconName::MapPin, place.title.clone(), place.address.clone())
                        .on_click(cx.listener(move |this, _, _, cx| this.send_place(chat, place.clone(), cx)))
                        .into_any_element()
                })
                .collect();
            let note = match &form.nearby {
                None => Some(tr("Ищу места рядом…", "Looking for places nearby…")),
                Some(l) if l.is_empty() => Some(tr("Рядом ничего не нашлось", "Nothing found nearby")),
                _ => None,
            };
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(mac::card(vec![send.into_any_element()]))
                .child(mac::field(&form.find))
                .children(note.map(mac::note))
                .when(!rows.is_empty(), |d| d.child(mac::scroll_card("place-list", 220., rows)))
        });
        mac::sheet(theme::DIALOG)
            .child(mac::sheet_header(tr("Геопозиция", "Location"), close))
            .child(mac::card(vec![me]))
            .child(mac::field(&form.line))
            .children(wrong.map(mac::note))
            .children(form.error.as_deref().map(|e| div().text_sm().text_color(c(theme::RED)).child(e.to_string())))
            .children(picked)
    }
}
