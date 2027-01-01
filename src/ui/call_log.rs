//! Вкладка «Звонки» в боковой панели.

use std::collections::HashSet;

use super::touch::Touch as _;
use gpui_kit::{assets::IconName, prelude::FluentBuilder as _, *};

use super::menu::{self, entry};
use super::{Cielgram, call, mac, motion};
use crate::call_log::{Kind, Record, Reply, Request, Row, rows};
use crate::lang::tr;
use crate::model::{Cmd, fmt_duration};
use crate::privacy;
use crate::theme::{self, c};

#[derive(Default)]
pub(super) struct Log {
    pub(super) open: bool,
    /// Меню строки: номер последнего звонка в ней и место.
    pub(super) menu: Option<(i32, Point<Pixels>)>,
    /// Показываем только пропущенные.
    missed: bool,
    /// None — ещё не пришли.
    list: Option<Vec<Record>>,
    /// Откуда грузить дальше; 0 — это всё.
    next: i32,
    /// Какую страницу ждём.
    waiting: Option<i32>,
    error: Option<String>,
}

impl Cielgram {
    /// Что в левой колонке: 0 — контакты, 1 — звонки, 2 — чаты, 3 — настройки.
    pub(super) fn side(&self) -> usize {
        match () {
            _ if self.settings_open => 3,
            _ if self.contacts_open => 0,
            _ if self.call_log.open => 1,
            _ => 2,
        }
    }

    /// Возвращает в колонку чаты вместо контактов и звонков.
    pub(super) fn show_chats(&mut self) {
        self.contacts_open = false;
        self.call_log.open = false;
    }

    pub(super) fn open_calls(&mut self, cx: &mut Context<Self>) {
        self.show_chats();
        self.settings_open = false;
        self.call_log.open = true;
        self.load_calls(0);
        cx.notify();
    }

    /// Звонок закончился: если вкладка открыта, он появится в ней.
    pub(super) fn refresh_calls(&mut self) {
        if self.call_log.open {
            self.load_calls(0);
        }
    }

    fn load_calls(&mut self, before: i32) {
        self.call_log.waiting = Some(before);
        self.call_log.error = None;
        let _ = self.tg.cmds.send(Cmd::CallLog(Request::Load { before }));
    }

    pub(super) fn call_log_event(&mut self, reply: Reply, cx: &mut Context<Self>) {
        let log = &mut self.call_log;
        match reply {
            // Опоздавшая страница: список с тех пор начали заново.
            Reply::Page { before, .. } if log.waiting != Some(before) => return,
            Reply::Page { before, list, next } => {
                log.waiting = None;
                // Страница без продвижения назад закончила бы бесконечным кругом.
                log.next = if before != 0 && next >= before { 0 } else { next };
                match &mut log.list {
                    Some(all) if before != 0 => all.extend(list),
                    all => *all = Some(list),
                }
            }
            Reply::Forgotten { ids } => {
                let gone: HashSet<i32> = ids.into_iter().collect();
                if let Some(all) = &mut log.list {
                    all.retain(|r| !gone.contains(&r.id));
                }
            }
            Reply::Failed(error) => {
                log.waiting = None;
                if log.list.is_some() {
                    self.toast(error.into(), cx);
                } else {
                    log.error = Some(error);
                }
            }
        }
        cx.notify();
    }

    fn call_rows(&self) -> Vec<Row> {
        rows(self.call_log.list.as_deref().unwrap_or_default(), self.call_log.missed, crate::model::local_offset_secs())
    }

    fn open_caller(&mut self, r: &Record, window: &mut Window, cx: &mut Context<Self>) {
        if self.chats.iter().any(|ch| ch.id == r.user) {
            self.open_chat(r.user, window, cx);
        } else {
            let _ = self.tg.cmds.send(Cmd::Group(crate::groups::Request::Open { user: r.user, name: r.name.clone() }));
        }
    }

    pub(super) fn call_log_entries(&self, id: i32) -> menu::Groups {
        let Some(row) = self.call_rows().into_iter().find(|r| r.last.id == id) else { return Vec::new() };
        let user = row.last.user;
        let last = row.last;
        let ids = row.ids;
        vec![
            vec![
                entry(IconName::Phone, tr("Позвонить", "Call"), move |this, _, cx| this.start_call(user, false, cx)),
                entry(IconName::Video, tr("Видеозвонок", "Video Call"), move |this, _, cx| this.start_call(user, true, cx)),
                entry(IconName::MessageSquare, tr("Открыть чат", "Open Chat"), move |this, window, cx| this.open_caller(&last, window, cx)),
            ],
            vec![menu::danger(entry(IconName::Trash, tr("Удалить из истории", "Delete from History"), move |this, _, cx| {
                let ids = ids.clone();
                this.ask_do(tr("Удалить запись о звонке? У собеседника она останется.", "Delete this call from your history? The other person will still see it.").into(), tr("Удалить", "Delete"), move |this, _, _| {
                    let _ = this.tg.cmds.send(Cmd::CallLog(Request::Forget { ids: ids.clone() }));
                }, cx);
            }))],
        ]
    }

    pub(super) fn calls_sidebar(&mut self, cx: &mut Context<Self>) -> Div {
        let missed = self.call_log.missed;
        let list = self.call_rows();
        // Пропущенных в странице может не оказаться вовсе: тогда сразу просим следующую.
        if list.len() < 12 && self.call_log.list.is_some() && self.call_log.next != 0 && self.call_log.waiting.is_none() {
            self.load_calls(self.call_log.next);
        }
        let note = match (&self.call_log.list, &self.call_log.error) {
            (None, Some(e)) => Some(e.clone()),
            (None, None) => Some(tr("Загрузка звонков…", "Loading calls…").to_string()),
            _ if !list.is_empty() || self.call_log.waiting.is_some() => None,
            _ if missed => Some(tr("Пропущенных звонков нет", "No missed calls").to_string()),
            _ => Some(tr("Здесь будут ваши звонки", "Your calls will appear here").to_string()),
        };
        let pick = |id: &'static str, text: &str, on: bool, value: bool| {
            mac::segment(id, text, on).on_click(cx.listener(move |this, _, _, cx| {
                this.call_log.missed = value;
                cx.notify();
            }))
        };
        let tabs = mac::segments()
            .mx(px(10.))
            .mt(px(4.))
            .mb(px(4.))
            .child(pick("calls-all", tr("Все", "All"), !missed, false))
            .child(pick("calls-missed", tr("Пропущенные", "Missed"), missed, true));
        let count = list.len();
        let hide = privacy::on();
        // Строятся только видимые строки.
        let rows = uniform_list("calls", count, cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
            // Дошли до конца — просим звонки постарше.
            if range.end + 8 > count && this.call_log.next != 0 && this.call_log.waiting.is_none() {
                this.load_calls(this.call_log.next);
            }
            range.filter_map(|i| list.get(i)).map(|row| this.call_log_row(row, hide, cx)).collect::<Vec<AnyElement>>()
        }))
        .flex_1()
        .min_h_0()
        .pt_1()
        .pb(px(70.));
        let shown = usize::from(self.call_log.list.is_some()) * 2 + usize::from(missed);
        let body = div().flex_1().min_h_0().flex().flex_col().children(note.map(|n| mac::note(&n))).child(rows);
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(tabs)
            .child(motion::enter(body, ("calls-list", shown), theme::FADE, |el, t| el.opacity(t)))
    }

    fn call_log_row(&self, row: &Row, hide: bool, cx: &mut Context<Self>) -> AnyElement {
        let r = &row.last;
        let (id, user, video) = (r.id, r.user, r.video);
        let name = privacy::person(hide, user, &r.name);
        let picture = self.avatars.get(&user).filter(|_| !hide).cloned();
        let missed = r.kind == Kind::Missed;
        let (arrow, color, what) = match r.kind {
            Kind::Out => (IconName::ArrowUpRight, call::GREEN, tr("Исходящий", "Outgoing")),
            Kind::In => (IconName::ArrowDownLeft, call::GREEN, tr("Входящий", "Incoming")),
            Kind::Missed => (IconName::ArrowDownLeft, theme::RED, tr("Пропущенный", "Missed")),
        };
        let mut line = what.to_string();
        if r.video {
            line += tr(", видео", ", video");
        }
        if r.seconds > 0 {
            line += &format!(", {}", fmt_duration(r.seconds));
        }
        let title = if row.ids.len() > 1 { format!("{name} ({})", row.ids.len()) } else { name.clone() };
        let when = crate::days::in_list(r.date, crate::days::now(), crate::model::local_offset_secs(), crate::settings::english());
        let record = r.clone();
        let line = div()
            .id(("call-row", id as usize))
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .py(px(5.))
            .rounded(px(theme::R_BOX))
            .cursor_pointer()
            .wash(c(theme::DIALOG_OVER))
            .on_click(cx.listener(move |this, _, window, cx| this.open_caller(&record, window, cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                this.call_log.menu = Some((id, ev.position));
                cx.notify();
            }))
            .child(mac::avatar(user, &name, picture, 36.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_size(theme::text(theme::T_NAME)).font_weight(FontWeight::SEMIBOLD).when(missed, |d| d.text_color(c(theme::RED))).child(title))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(theme::text(theme::T_TIME))
                            .text_color(c(theme::SUB))
                            .child(mac::icon(arrow, 13., color))
                            .child(div().flex_1().min_w_0().truncate().child(line)),
                    ),
            )
            .child(div().flex_none().text_size(theme::text(theme::T_TIME)).text_color(c(theme::SUB)).child(when))
            .child(
                mac::icon_button_id(("call-again", id as usize), IconName::Phone)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.start_call(user, video, cx);
                    })),
            );
        div().w_full().px_2().child(line).into_any_element()
    }
}
