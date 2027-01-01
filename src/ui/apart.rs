//! Чат в отдельном окне и предпросмотр из меню чата.
//!
//! И то и другое — ещё один экран `Cielgram` без боковой панели. С Telegram он говорит через
//! главный: команды проходят сквозь него, а события тот раздаёт по правилам из `crate::apart`.

use gpui_kit::{assets::IconName, prelude::FluentBuilder as _, *};

use super::touch::Touch as _;
use super::{Cielgram, mac, motion};
use crate::apart::{Asked, To, asks, to};
use crate::lang::tr;
use crate::model::{Cmd, Event};
use crate::privacy;
use crate::theme::{self, c};

/// Чем второй экран отличается от главного.
pub(super) struct Apart {
    pub(super) chat: i64,
    /// Только посмотреть: прочитанным ничего не отмечается, писать нельзя.
    pub(super) peek: bool,
    main: WeakEntity<Cielgram>,
    /// Главное окно: действия, которым нужен весь список чатов, делаются в нём.
    home: AnyWindowHandle,
    pub(super) active: bool,
}

struct Out {
    key: u64,
    chat: i64,
    view: WeakEntity<Cielgram>,
    window: Option<AnyWindowHandle>,
    events: async_channel::Sender<Event>,
}

/// Что главный экран знает о вторых.
#[derive(Default)]
pub(super) struct Windows {
    list: Vec<Out>,
    asked: Asked,
    last: u64,
    peek: Option<(i64, Entity<Cielgram>)>,
}

impl Cielgram {
    /// Смотрит ли человек сейчас в это окно.
    pub(super) fn focused(&self) -> bool {
        self.apart.as_ref().map_or_else(super::window_focused, |a| a.active && !a.peek)
    }

    pub(super) fn peeking(&self) -> bool {
        self.apart.as_ref().is_some_and(|a| a.peek)
    }

    /// Ширина боковой панели: у отдельного окна её нет.
    pub(super) fn column_width(&self, window: &Window) -> f32 {
        if self.apart.is_some() { 0. } else { super::column::width(window) }
    }

    /// Чат открыт в отдельном окне, и в него сейчас смотрят: уведомлять о нём незачем.
    pub(super) fn watched_apart(&self, chat: i64, cx: &App) -> bool {
        self.windows.list.iter().any(|o| o.chat == chat && o.view.upgrade().is_some_and(|v| v.read(cx).focused()))
    }

    /// Каналы связи второго экрана: его команды идут через главный.
    fn connect(&mut self, cx: &mut Context<Self>) -> (u64, crate::tg::Handle, async_channel::Sender<Event>) {
        self.windows.last += 1;
        let key = self.windows.last;
        let (cmds, mut wanted) = tokio::sync::mpsc::unbounded_channel();
        let (events, inbox) = async_channel::unbounded();
        cx.spawn(async move |this, cx| {
            while let Some(cmd) = wanted.recv().await {
                if this.update(cx, |this, cx| this.relay(key, cmd, cx)).is_err() {
                    return;
                }
            }
            // Экран закрыт.
            this.update(cx, |this, cx| {
                this.windows.list.retain(|o| o.key != key);
                this.windows.asked.forget(key);
                cx.notify();
            })
            .ok();
        })
        .detach();
        (key, crate::tg::Handle { cmds, events: inbox, cached: Vec::new() }, events)
    }

    fn relay(&mut self, key: u64, cmd: Cmd, cx: &mut Context<Self>) {
        if let Some((page, chat)) = asks(&cmd) {
            self.windows.asked.note(page, chat, key);
        }
        match &cmd {
            // Дочитанное во втором окне прочитано и здесь.
            Cmd::ReadUpTo { chat, max_id } => {
                self.reading.marks(vec![(*chat, *max_id)]);
                let view = self.windows.list.iter().find(|o| o.key == key).and_then(|o| o.view.upgrade());
                let left = view.and_then(|v| v.read(cx).chats.iter().find(|c| c.id == *chat).map(|c| c.unread));
                if let (Some(left), Some(ch)) = (left, self.chats.iter_mut().find(|c| c.id == *chat)) {
                    ch.unread = left;
                }
                self.show_badge();
            }
            Cmd::SaveDraft { chat, topic: None, text } if self.selected != Some(*chat) => {
                self.drafts.save(*chat, text);
            }
            // Ответ на это открывает чат, а чаты открывает главное окно.
            Cmd::OpenSaved | Cmd::OpenLink { .. } | Cmd::CheckInvite(_) | Cmd::Replies(_) | Cmd::Discuss { .. } | Cmd::Group(crate::groups::Request::Open { .. }) => {
                self.asked = Some(self.selected);
                crate::tray::show_main();
            }
            _ => {}
        }
        let _ = self.tg.cmds.send(cmd);
        cx.notify();
    }

    /// Раздаёт событие вторым экранам. Возвращает его, если оно нужно и главному.
    pub(super) fn share(&mut self, ev: Event, cx: &App) -> Option<Event> {
        if self.windows.list.is_empty() {
            return Some(ev);
        }
        let only = match to(&ev) {
            To::Main => return Some(ev),
            To::All => {
                for out in &self.windows.list {
                    let _ = out.events.try_send(ev.clone());
                }
                return Some(ev);
            }
            To::Asked(page, chat) => self.windows.asked.answer(page, chat),
            To::Front => {
                if matches!(ev, Event::Error(_)) {
                    self.windows.asked.clear();
                }
                self.windows.list.iter().find(|o| o.view.upgrade().is_some_and(|v| v.read(cx).focused())).map(|o| o.key)
            }
        };
        match only.and_then(|key| self.windows.list.iter().find(|o| o.key == key)) {
            Some(out) => {
                let _ = out.events.try_send(ev);
                None
            }
            None => Some(ev),
        }
    }

    /// Второй экран начинает с того, что главный уже знает.
    fn seed(&self, view: &mut Self) {
        view.phase = self.phase.clone();
        view.link = self.link;
        view.myself = self.myself;
        view.chats = self.chats.clone();
        view.folders = self.folders.clone();
        view.readonly = self.readonly.clone();
        view.outside = self.outside.clone();
        view.avatars = self.avatars.clone();
        view.face_names = self.face_names.clone();
        view.mentions = self.mentions.clone();
        view.quiet = self.quiet.clone();
        view.waiting = self.waiting.clone();
        view.read_out = self.read_out.clone();
        view.info = self.info.clone();
        view.kept = self.kept.clone();
        view.own_deleted = self.own_deleted.clone();
        view.filters.list = self.filters.list.clone();
        view.reading.copy_marks(&self.reading);
        let Some(chat) = view.apart.as_ref().map(|a| a.chat) else { return };
        view.drafts.save(chat, self.drafts.get(chat));
        if let Some(pinned) = self.pinned.get(&chat).filter(|_| !self.is_forum(chat)) {
            view.pinned.insert(chat, pinned.clone());
        }
        let (from, mut to) = (self.media.borrow(), view.media.borrow_mut());
        let mine = |m: &std::collections::HashMap<(i64, i32), std::path::PathBuf>| m.iter().filter(|((c, _), _)| *c == chat).map(|(k, p)| (*k, p.clone())).collect();
        to.previews = mine(&from.previews);
        to.stills = mine(&from.stills);
        to.done = mine(&from.done);
        to.emoji.files = from.emoji.files.clone();
    }

    fn second(&mut self, chat: i64, peek: bool, home: AnyWindowHandle, window: &mut Window, cx: &mut Context<Self>) -> Entity<Self> {
        let (key, handle, events) = self.connect(cx);
        let apart = Apart { chat, peek, main: cx.weak_entity(), home, active: !peek };
        let view = cx.new(|cx| {
            let mut view = Self::build(handle, Some(apart), window, cx);
            self.seed(&mut view);
            view.open_chat(chat, window, cx);
            // Экран показывается сразу целиком.
            view.screen_gen = 0;
            view
        });
        self.windows.list.push(Out { key, chat, view: view.downgrade(), window: (!peek).then(|| window.window_handle()), events });
        view
    }

    /// Выводит вперёд окно этого чата, если оно есть.
    pub(super) fn show_apart(&self, chat: i64, cx: &mut Context<Self>) -> bool {
        let Some(window) = self.windows.list.iter().find(|o| o.chat == chat && o.view.upgrade().is_some()).and_then(|o| o.window) else { return false };
        cx.defer(move |cx| {
            window.update(cx, |_, window, _| window.activate_window()).ok();
        });
        true
    }

    pub(super) fn open_apart(&mut self, chat: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.windows.peek = None;
        if self.show_apart(chat, cx) {
            return;
        }
        // Один чат не читается и не пишется в двух окнах сразу.
        if self.selected == Some(chat) {
            self.keep_draft(cx);
            self.leave_topic();
            self.selected = None;
            self.info_open = false;
            self.screen_gen += 1;
        }
        let home = window.window_handle();
        let this = cx.entity();
        let near = window.bounds().origin + point(px(60.), px(40.));
        // Окно создаётся, когда главный экран свободен: новый берёт из него всё нужное.
        cx.defer(move |cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(near, size(px(620.), px(720.))))),
                window_min_size: Some(size(px(420.), px(480.))),
                titlebar: Some(TitlebarOptions { title: Some("CielGram".into()), appears_transparent: true, ..Default::default() }),
                focus: !crate::desktop::demo() || std::env::var_os("CIEL_DEMO_FOCUS").is_some(),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                super::pip::cover(window);
                let view = this.update(cx, |this, cx| this.second(chat, false, home, window, cx));
                let closing = view.downgrade();
                window.on_window_should_close(cx, move |_, cx| {
                    closing
                        .update(cx, |view, cx| {
                            view.keep_draft(cx);
                            view.flush_read(cx);
                            view.close_video(cx);
                        })
                        .ok();
                    true
                });
                view
            })
            .detach_and_log_err(cx);
        });
        cx.notify();
    }

    /// Аккаунт меняется или из него вышли: его окна больше не нужны.
    pub(super) fn close_apart(&mut self, cx: &mut Context<Self>) {
        self.windows.peek = None;
        self.close_video(cx);
        for out in self.windows.list.drain(..) {
            if let Some(view) = out.view.upgrade() {
                view.update(cx, |view, cx| {
                    view.keep_draft(cx);
                    view.flush_read(cx);
                    view.close_video(cx);
                });
            }
            if let Some(window) = out.window {
                cx.defer(move |cx| {
                    window.update(cx, |_, window, _| window.remove_window()).ok();
                });
            }
        }
    }

    /// Делает `act` на главном экране и выводит его вперёд. Ложь — мы и так на главном.
    pub(super) fn at_home(&mut self, cx: &mut Context<Self>, act: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static) -> bool {
        let Some(apart) = &self.apart else { return false };
        let (main, home) = (apart.main.clone(), apart.home);
        cx.defer(move |cx| {
            home.update(cx, |_, window, cx| {
                crate::tray::show_main();
                main.update(cx, |main, cx| act(main, window, cx)).ok();
            })
            .ok();
        });
        true
    }

    /// Программа закрыта кодом: код спрашивает главное окно.
    pub(super) fn locked_apart(&self) -> AnyElement {
        div()
            .relative()
            .size_full()
            .bg(c(theme::BACKDROP))
            .flex()
            .items_center()
            .justify_center()
            .text_color(c(theme::SUB))
            .child(div().absolute().top_0().left_0().right_0().h(px(48.)).window_control_area(WindowControlArea::Drag).child(div().p(px(20.)).child(mac::traffic_lights())))
            .child(tr("Закрыто кодом", "Locked with a passcode"))
            .into_any_element()
    }

    // ---- предпросмотр ----

    pub(super) fn open_peek(&mut self, chat: i64, window: &mut Window, cx: &mut Context<Self>) {
        let home = window.window_handle();
        let view = self.second(chat, true, home, window, cx);
        self.windows.peek = Some((chat, view));
        cx.notify();
    }

    pub(super) fn close_peek(&mut self) -> bool {
        self.windows.peek.take().is_some()
    }

    pub(super) fn peek_open(&self) -> bool {
        self.windows.peek.is_some()
    }

    /// Переписка в карточке поверх окна; щелчок по ней открывает чат, мимо — закрывает.
    pub(super) fn peek_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let now = self.windows.peek.clone();
        let hide = privacy::on();
        self.motion.peek.sample("peek", now, theme::BOX, window, cx).map(|((chat, view), t, open)| {
            let name = self.chats.iter().find(|ch| ch.id == chat).map(|ch| privacy::chat_name(hide, ch)).unwrap_or_default();
            let picture = self.avatars.get(&chat).filter(|_| !hide).cloned();
            let card = div()
                .id("peek-card")
                .w(px(420.))
                .h(relative(0.8))
                .flex()
                .flex_col()
                .rounded(px(theme::R_PANEL))
                .bg(c(theme::BACKDROP))
                .border_1()
                .border_color(c(theme::BORDER))
                .shadow_lg()
                .overflow_hidden()
                .occlude()
                .child(
                    div()
                        .flex_none()
                        .h(px(48.))
                        .px_3()
                        .flex()
                        .items_center()
                        .gap_2()
                        .border_b_1()
                        .border_color(c(theme::SEPARATOR))
                        .child(mac::avatar(chat, &name, picture, 30.))
                        .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(name))
                        .child(mac::icon_button("peek-apart", IconName::AppWindow).on_click(cx.listener(move |this, _, window, cx| this.open_apart(chat, window, cx)))),
                )
                .child(
                    div().flex_1().min_h_0().relative().child(view).child(
                        // Переписка листается, но не нажимается: щелчок открывает чат.
                        div().id("peek-cover").absolute().inset_0().cursor_pointer().block_mouse_except_scroll().on_click(cx.listener(move |this, _, window, cx| {
                            this.close_peek();
                            this.open_chat(chat, window, cx);
                        })),
                    ),
                )
                .child(
                    div()
                        .id("peek-open")
                        .flex_none()
                        .h(px(44.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .border_t_1()
                        .border_color(c(theme::SEPARATOR))
                        .text_size(theme::text(theme::T_BODY))
                        .font_weight(FontWeight::SEMIBOLD)
                        .cursor_pointer()
                        .wash(c(theme::DIALOG_OVER))
                        .child(tr("Открыть чат", "Open Chat"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.close_peek();
                            this.open_chat(chat, window, cx);
                        })),
                );
            let layer = div()
                .id("peek")
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(hsla(0., 0., 0., 0.45 * t))
                .occlude()
                .when(open, |d| {
                    d.on_click(cx.listener(|this, _, _, cx| {
                        this.close_peek();
                        cx.notify();
                    }))
                })
                .child(card.opacity(t).top(px(10. * (1. - t))));
            motion::layer(layer.into_any_element(), open)
        })
    }
}
