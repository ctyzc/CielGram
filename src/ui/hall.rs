//! Голосовой чат группы: плашка под шапкой, своё окно с участниками, как в Telegram для macOS,
//! и карточка в главном окне, если то окно закрыли. Закрыть окно — не выйти из чата.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui_kit::{assets::IconName, prelude::FluentBuilder as _, *};

use super::call::{GREEN, round};
use super::call_window::{Images, next_frame};
use super::touch::Touch as _;
use super::viewer::white;
use super::{Cielgram, c, mac, motion};
use crate::calls::Stage;
use crate::calls::group::{Ask, Brief, FULL, Room, Seat};
use crate::calls::picture::Face;
use crate::lang::tr;
use crate::model::{ChatKind, Cmd};
use crate::{privacy, settings, theme};

const WIDTH: f32 = 400.;
const HEIGHT: f32 = 620.;
/// Как часто забираем кадры.
const STEP: Duration = Duration::from_millis(40);

struct Opened {
    view: WeakEntity<HallWindow>,
    window: AnyWindowHandle,
}

#[derive(Default)]
pub(super) struct HallUi {
    /// Чаты, где сейчас идёт голосовой чат.
    briefs: HashMap<i64, Brief>,
    asked: HashSet<i64>,
    pub(super) room: Option<Room>,
    images: Images,
    window: Option<Opened>,
    opening: bool,
    watching: bool,
    /// Номер звонка, чьё окно закрыли: само оно больше не открывается.
    put_away: u64,
}

fn running(room: &Room) -> bool {
    !matches!(room.stage, Stage::Ended(_))
}

pub(super) fn people(n: i32) -> String {
    let word = crate::poll::plural(n, ["участник", "участника", "участников"], ["participant", "participants"]);
    format!("{n} {word}")
}

fn state(r: &Room) -> String {
    match &r.stage {
        Stage::Ended(why) => why.clone(),
        Stage::Active => people(r.count),
        _ if r.since.is_some() => tr("Связь пропала, переподключаемся…", "Connection lost, reconnecting…").to_string(),
        _ => tr("Соединение…", "Connecting…").to_string(),
    }
}

/// Что делает участник: подпись под именем и её цвет.
fn doing(s: &Seat) -> (String, u32) {
    if s.silenced {
        return (tr("заглушён у вас", "muted for you").into(), theme::RED);
    }
    if s.hand {
        return (tr("просит слова", "wants to speak").into(), 0x5ac8fa);
    }
    if s.speaking && !s.muted {
        let loud = if s.volume == FULL { String::new() } else { format!(" · {}%", s.volume / 100) };
        return (format!("{}{loud}", tr("говорит", "speaking")), GREEN);
    }
    let text = match (s.muted, s.forced) {
        (true, true) => tr("микрофон выключил администратор", "muted by an admin"),
        (true, false) => tr("микрофон выключен", "muted"),
        _ => tr("слушает", "listening"),
    };
    (text.into(), theme::SUB)
}

impl Cielgram {
    pub(super) fn in_hall(&self) -> bool {
        self.hall.room.as_ref().is_some_and(running)
    }

    pub(super) fn hall_ask(&self, ask: Ask) {
        let _ = self.tg.cmds.send(Cmd::Hall(ask));
    }

    /// Открыли чат: спрашиваем, не идёт ли там голосовой чат.
    pub(super) fn hall_opened(&mut self, chat: i64) {
        let fits = self.chats.iter().any(|c| c.id == chat && matches!(c.kind, ChatKind::Group | ChatKind::Channel));
        if fits && self.hall.asked.insert(chat) {
            self.hall_ask(Ask::Look { chat });
        }
    }

    pub(super) fn hall_brief(&mut self, chat: i64, brief: Option<Brief>) {
        match brief {
            Some(b) => self.hall.briefs.insert(chat, b),
            None => self.hall.briefs.remove(&chat),
        };
    }

    /// Голосовой чат можно начать: есть права и он ещё не идёт.
    pub(super) fn can_start_hall(&self, chat: i64) -> bool {
        self.manage.allowed(chat) && !self.hall.briefs.contains_key(&chat) && !self.outside.contains(&chat)
    }

    /// Войти в голосовой чат или начать новый.
    pub(super) fn enter_hall(&mut self, chat: i64, create: bool, cx: &mut Context<Self>) {
        if self.at_home(cx, move |main, _, cx| main.enter_hall(chat, create, cx)) {
            return;
        }
        if self.in_call() {
            return self.toast(tr("Сначала завершите звонок", "End the call first").into(), cx);
        }
        if self.in_hall() {
            if self.hall.room.as_ref().is_some_and(|r| r.chat == chat) {
                return self.open_hall_window(cx);
            }
            return self.toast(tr("Сначала выйдите из другого голосового чата", "Leave the other voice chat first").into(), cx);
        }
        let ask = if create { Ask::Create { chat } } else { Ask::Join { chat } };
        // Вход виден всем, а начало приходит уведомлением всей группе: просто так этого не делаем.
        let mut text = if create {
            tr("Начать голосовой чат? Участники группы получат уведомление.", "Start a voice chat? Members of the group will be notified.").to_string()
        } else {
            tr("Войти в голосовой чат? Участники увидят вас. Микрофон будет выключен.", "Join the voice chat? The participants will see you. Your microphone will be off.").to_string()
        };
        if settings::proxied() {
            text.push_str(tr(" Звук пойдёт мимо прокси: серверы Telegram увидят ваш IP-адрес.", " The sound will bypass the proxy: Telegram servers will see your IP address."));
        }
        let button = if create { tr("Начать", "Start") } else { tr("Войти", "Join") };
        self.ask_calm(text, button, move |this, _, _| this.hall_ask(ask.clone()), cx);
    }

    /// Плашка под шапкой чата.
    pub(super) fn hall_bar(&self, chat: i64, cx: &mut Context<Self>) -> Option<AnyElement> {
        let brief = self.hall.briefs.get(&chat)?;
        if self.outside.contains(&chat) || self.comments.on(chat) {
            return None;
        }
        let here = self.hall.room.as_ref().is_some_and(|r| r.chat == chat && running(r));
        let title = if brief.title.is_empty() { tr("Голосовой чат", "Voice chat").to_string() } else { brief.title.clone() };
        let label = if here { tr("Открыть", "Open") } else { tr("Войти", "Join") };
        let button = div()
            .id("hall-join")
            .flex_none()
            .h(px(28.))
            .px_3()
            .flex()
            .items_center()
            .rounded_full()
            .cursor_pointer()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .plate(c(GREEN), None, 0xffffff)
            .child(div().text_color(rgb(0xffffff)).child(label))
            .on_click(cx.listener(move |this, _, _, cx| this.enter_hall(chat, false, cx)));
        Some(
            mac::capsule()
                .mx_3()
                .mb_1()
                .pl_3()
                .pr(px(5.))
                .h(px(theme::CAPSULE))
                .flex()
                .items_center()
                .gap_2()
                .occlude()
                .child(mac::icon(IconName::AudioLines, 18., GREEN))
                .child(div().min_w_0().truncate().text_sm().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(div().flex_1().flex_none().text_sm().text_color(c(theme::SUB)).child(people(brief.count)))
                .child(div().flex_1())
                .child(button)
                .into_any_element(),
        )
    }

    pub(super) fn hall_event(&mut self, room: Room, cx: &mut Context<Self>) {
        let call = room.call;
        if self.hall.room.as_ref().is_none_or(|r| r.call != call) && running(&room) {
            self.hall.put_away = 0;
        }
        if running(&room) {
            // Плашка не отстаёт от окна.
            self.hall.briefs.insert(room.chat, Brief { title: room.title.clone(), count: room.count });
        } else {
            self.hall.asked.remove(&room.chat);
            if self.selected == Some(room.chat) {
                self.hall_opened(room.chat);
            }
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(3000)).await;
                let _ = this.update(cx, |this, cx| {
                    if this.hall.room.as_ref().is_some_and(|r| r.call == call) {
                        this.hall.room = None;
                        this.drop_hall_window(cx);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        self.hall.room = Some(room);
        if self.in_hall() && self.hall.window.is_none() && self.hall.put_away != call {
            self.open_hall_window(cx);
        }
        self.hall_changed(cx);
        self.watch_hall(cx);
        cx.notify();
    }

    fn hall_changed(&self, cx: &mut Context<Self>) {
        if let Some(opened) = &self.hall.window {
            opened.view.update(cx, |_, cx| cx.notify()).ok();
        }
    }

    /// Пока в чате есть видео, кадры забираются по таймеру.
    fn watch_hall(&mut self, cx: &mut Context<Self>) {
        let seeing = |r: &Room| running(r) && (r.camera || !r.videos.is_empty());
        if self.hall.watching || !self.hall.room.as_ref().is_some_and(seeing) {
            return;
        }
        self.hall.watching = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(STEP).await;
                let going = this.update(cx, |this, cx| {
                    let Some(r) = this.hall.room.clone().filter(seeing) else {
                        for (_, old) in this.hall.images.drain() {
                            cx.drop_image(old, None);
                        }
                        this.hall.watching = false;
                        this.hall_changed(cx);
                        return false;
                    };
                    if this.hall.window.is_none() {
                        return true;
                    }
                    let mut fresh = next_frame(&mut this.hall.images, &r.faces, Face::Near, r.camera, cx);
                    for v in &r.videos {
                        fresh |= next_frame(&mut this.hall.images, &r.faces, v.face, true, cx);
                    }
                    let gone: Vec<Face> = this.hall.images.keys().copied().filter(|f| *f != Face::Near && !r.videos.iter().any(|v| v.face == *f)).collect();
                    for face in gone {
                        fresh |= next_frame(&mut this.hall.images, &r.faces, face, false, cx);
                    }
                    if fresh {
                        this.hall_changed(cx);
                    }
                    true
                });
                if !going.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    fn open_hall_window(&mut self, cx: &mut Context<Self>) {
        if let Some(opened) = &self.hall.window {
            let window = opened.window;
            cx.defer(move |cx| {
                window.update(cx, |_, window, _| window.activate_window()).ok();
            });
            return;
        }
        if std::mem::replace(&mut self.hall.opening, true) {
            return;
        }
        self.hall.put_away = 0;
        let host = cx.weak_entity();
        cx.defer(move |cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx))),
                window_min_size: Some(size(px(340.), px(420.))),
                titlebar: Some(TitlebarOptions { title: Some("CielGram".into()), appears_transparent: true, ..Default::default() }),
                focus: !crate::desktop::demo() || std::env::var_os("CIEL_DEMO_FOCUS").is_some(),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                super::pip::cover(window);
                let here = window.window_handle();
                let view = cx.new(|_| HallWindow { host: host.clone(), picked: None, volume: None, ending: false, devices: None });
                let closing = host.clone();
                window.on_window_should_close(cx, move |_, cx| {
                    closing
                        .update(cx, |this, cx| {
                            this.hall.window = None;
                            this.hall.put_away = this.hall.room.as_ref().map_or(0, |r| r.call);
                            cx.notify();
                        })
                        .ok();
                    true
                });
                let opened = Opened { view: view.downgrade(), window: here };
                host.update(cx, |this, cx| {
                    this.hall.opening = false;
                    this.hall.window = Some(opened);
                    // Пока окно открывалось, чат мог закончиться.
                    if this.hall.room.is_none() {
                        this.drop_hall_window(cx);
                    }
                    cx.notify();
                })
                .ok();
                view
            })
            .detach_and_log_err(cx);
        });
    }

    fn drop_hall_window(&mut self, cx: &mut Context<Self>) {
        let Some(opened) = self.hall.window.take() else { return };
        cx.defer(move |cx| {
            opened.window.update(cx, |_, window, _| window.remove_window()).ok();
        });
    }

    fn hall_title(&self, r: &Room) -> String {
        if r.title.is_empty() || privacy::on() { self.call_name(r.chat) } else { r.title.clone() }
    }

    /// Карточка в главном окне: окно закрыли, а мы всё ещё в чате.
    pub(super) fn hall_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.hall.window.is_some() || self.hall.opening {
            return None;
        }
        let r = self.hall.room.clone()?;
        let name = self.hall_title(&r);
        let picture = self.avatars.get(&r.chat).filter(|_| !privacy::on()).cloned();
        let muted = r.muted;
        let buttons = running(&r).then(|| {
            let (mic, bg, ink) = if muted { (IconName::MicOff, theme::DIALOG_ACTIVE, theme::FG) } else { (IconName::Mic, GREEN, 0xffffff) };
            div()
                .flex()
                .justify_center()
                .gap_4()
                .child(round("hall-open", IconName::Maximize2, theme::DIALOG_ACTIVE, theme::FG).on_click(cx.listener(|this, _, _, cx| this.open_hall_window(cx))))
                .children(r.can_speak.then(|| round("hall-mute", mic, bg, ink).on_click(cx.listener(move |this, _, _, _| this.hall_ask(Ask::Mute(!muted))))))
                .child(round("hall-leave", IconName::PhoneOff, theme::RED, 0xffffff).on_click(cx.listener(|this, _, _, _| this.hall_ask(Ask::Leave))))
        });
        let card = mac::sheet(300.)
            .shadow_lg()
            .occlude()
            .child(
                div().flex().items_center().gap_3().child(mac::avatar(r.chat, &name, picture, 44.)).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(name.clone()))
                        .child(div().text_sm().text_color(c(theme::SUB)).child(state(&r))),
                ),
            )
            .children(r.trouble.clone().filter(|_| running(&r)).map(|t| div().text_xs().text_color(c(theme::RED)).child(t)))
            .children(buttons);
        let card = div().absolute().top(px(64.)).right(px(12.)).child(card);
        Some(motion::enter(card, ("hall", r.call as usize), theme::BOX, |el, t| el.opacity(t)).into_any_element())
    }
}

pub(super) struct HallWindow {
    host: WeakEntity<Cielgram>,
    /// Чья строка раскрыта.
    picked: Option<i64>,
    /// Громкость, пока ползунок держат.
    volume: Option<(i64, i32)>,
    /// Спрашиваем, закончить ли для всех.
    ending: bool,
    devices: Option<[Vec<String>; 3]>,
}

impl HallWindow {
    fn ask(&self, cx: &mut Context<Self>, ask: Ask) {
        self.host.update(cx, |host, _| host.hall_ask(ask)).ok();
    }

    fn pill(id: &'static str, text: &'static str, color: u32) -> Stateful<Div> {
        div()
            .id(id)
            .h(px(28.))
            .px_3()
            .flex()
            .items_center()
            .rounded_full()
            .cursor_pointer()
            .text_sm()
            .bg(white(0.1))
            .text_color(rgb(color))
            .wash(white(0.08).into())
            .child(text)
    }

    /// Раскрытая строка участника: громкость у нас и заглушить.
    fn actions(&self, s: &Seat, manage: bool, cx: &mut Context<Self>) -> Div {
        let user = s.id;
        let volume = self.volume.filter(|(id, _)| *id == user).map_or(s.volume, |(_, v)| v);
        let (weak, done) = (cx.weak_entity(), cx.weak_entity());
        let slider = mac::slider(
            ("hall-volume", user as usize),
            volume as f32 / (2 * FULL) as f32,
            move |at, _, cx| {
                // Шагом в пять процентов: ровно в обычную громкость иначе не попасть.
                let v = ((at * 40.).round() as i32 * (FULL / 20)).max(1);
                weak.update(cx, |this, cx| {
                    this.volume = Some((user, v));
                    cx.notify();
                })
                .ok();
            },
            move |_, cx| {
                done.update(cx, |this, cx| {
                    if let Some((user, volume)) = this.volume.take() {
                        this.ask(cx, Ask::Volume { user, volume });
                    }
                })
                .ok();
            },
        );
        let (text, on) = match (manage, s.silenced, s.forced) {
            (true, _, true) => (tr("Разрешить говорить", "Allow to speak"), false),
            (true, ..) => (tr("Заглушить для всех", "Mute for everyone"), true),
            (false, true, _) => (tr("Вернуть звук", "Unmute for me"), false),
            (false, false, _) => (tr("Заглушить у себя", "Mute for me"), true),
        };
        div()
            .pl(px(60.))
            .pr_3()
            .pb_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().flex().text_xs().text_color(white(0.6)).child(div().flex_1().child(tr("Громкость у вас", "Volume for you"))).child(format!("{}%", volume / 100)))
            .child(slider)
            .child(div().flex().child(Self::pill("hall-silence", text, if on { 0xff6961 } else { 0xffffff }).on_click(cx.listener(move |this, _, _, cx| this.ask(cx, Ask::Silence { user, on })))))
    }

    fn labelled(button: Stateful<Div>, label: &'static str) -> Div {
        div().w(px(84.)).flex().flex_col().items_center().gap(px(6.)).child(button).child(div().text_xs().text_center().text_color(white(0.85)).child(label))
    }

    fn controls(&self, r: &Room, cx: &mut Context<Self>) -> Div {
        let (muted, camera, hand) = (r.muted, r.camera, r.hand);
        let (icon, bg, ink) = if camera { (IconName::Video, 0xffffff, 0x000000) } else { (IconName::VideoOff, 0x3a3a3c, 0xffffff) };
        let eye = round("hall-camera", icon, bg, ink).on_click(cx.listener(move |this, _, _, cx| this.ask(cx, Ask::Camera(!camera))));
        let middle = if r.can_speak {
            let (icon, bg) = if muted { (IconName::MicOff, 0x3a3a3c) } else { (IconName::Mic, GREEN) };
            let button = round("hall-mic", icon, bg, 0xffffff).on_click(cx.listener(move |this, _, _, cx| this.ask(cx, Ask::Mute(!muted))));
            Self::labelled(button, if muted { tr("Включить", "Unmute") } else { tr("Вас слышно", "You are live") })
        } else {
            let button = round("hall-hand", IconName::Hand, if hand { 0x5ac8fa } else { 0x3a3a3c }, 0xffffff).on_click(cx.listener(move |this, _, _, cx| this.ask(cx, Ask::Hand(!hand))));
            Self::labelled(button, if hand { tr("Рука поднята", "Hand raised") } else { tr("Попросить слова", "Raise hand") })
        };
        let devices = round("hall-devices", IconName::Settings2, 0x3a3a3c, 0xffffff).on_click(cx.listener(|this, _, _, cx| {
            this.devices = match this.devices {
                Some(_) => None,
                None => Some(super::call::devices()),
            };
            cx.notify();
        }));
        let leave = round("hall-out", IconName::PhoneOff, theme::RED, 0xffffff).on_click(cx.listener(|this, _, _, cx| this.ask(cx, Ask::Leave)));
        div()
            .flex()
            .justify_center()
            .child(Self::labelled(eye, tr("Камера", "Camera")))
            .child(middle)
            .child(Self::labelled(devices, tr("Устройства", "Devices")))
            .child(Self::labelled(leave, tr("Выйти", "Leave")))
    }
}

/// Плитки с видео: одно во всю ширину, несколько — в два столбца.
fn tiles(list: Vec<(String, std::sync::Arc<RenderImage>)>, wide: f32) -> Option<Div> {
    if list.is_empty() {
        return None;
    }
    let one = list.len() == 1;
    let side = if one { wide } else { (wide - 8.) / 2. };
    Some(div().flex().flex_wrap().gap_2().children(list.into_iter().map(|(name, image)| {
        div()
            .relative()
            .w(px(side))
            .h(px(side * 9. / 16.))
            .rounded(px(12.))
            .overflow_hidden()
            .bg(black())
            .child(super::viewer::whole(image, size(px(side), px(side * 9. / 16.))))
            .child(div().absolute().left(px(8.)).bottom(px(6.)).px_2().rounded_full().bg(black().opacity(0.5)).text_xs().child(name))
    })))
}

impl Render for HallWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(entity) = self.host.upgrade() else {
            window.remove_window();
            return div().into_any_element();
        };
        let host = entity.read(cx);
        let Some(r) = host.hall.room.clone() else { return div().size_full().bg(rgb(0x1c1c1e)).into_any_element() };
        // Приложение закрыто паролем: видно только, что чат идёт, и можно выйти.
        let locked = crate::passcode::locked();
        let hide = privacy::on() || locked;
        let live = running(&r);
        let title = if locked { tr("Голосовой чат", "Voice chat").to_string() } else { host.hall_title(&r) };
        let name = |s: &Seat| if hide { tr("Участник", "Participant").to_string() } else { s.name.clone() };
        let wide = f32::from(window.viewport_size().width) - 24.;
        let mut shown = Vec::new();
        if !hide {
            for v in &r.videos {
                let who = r.seats.iter().find(|s| s.id == v.user).map(name).unwrap_or_default();
                let who = if v.screen { tf!("{who}: экран", "{who}: screen") } else { who };
                shown.extend(host.hall.images.get(&v.face).map(|i| (who, i.clone())));
            }
            shown.extend(host.hall.images.get(&Face::Near).map(|i| (tr("Вы", "You").to_string(), i.clone())));
        }
        let pictures: Vec<_> = r.seats.iter().map(|s| host.avatars.get(&s.id).filter(|_| !hide).cloned()).collect();
        let devices = self.devices.clone().filter(|_| live && !locked);
        let devices = devices.map(|lists| theme::at_night(|| entity.update(cx, |host, cx| host.device_list(lists, cx))));

        theme::at_night(|| {
            let mut rows: Vec<AnyElement> = Vec::new();
            if live && !locked {
                for (s, picture) in r.seats.iter().zip(pictures) {
                    let (user, open) = (s.id, self.picked == Some(s.id) && !s.me);
                    let (text, color) = doing(s);
                    let (mic, ink) = match (s.muted, s.forced) {
                        (true, true) => (IconName::MicOff, theme::RED),
                        (true, false) => (IconName::MicOff, theme::SUB),
                        _ => (IconName::Mic, if s.speaking { GREEN } else { theme::SUB }),
                    };
                    let mic = if s.hand { mac::icon(IconName::Hand, 18., 0x5ac8fa) } else { mac::icon(mic, 18., ink) };
                    let face = mac::avatar(s.id, &name(s), picture, 40.);
                    let face = div().p(px(2.)).rounded_full().border_2().border_color(if s.speaking && !s.muted { rgb(GREEN).into() } else { transparent_black() }).child(face);
                    let row = div()
                        .id(("hall-seat", user as usize))
                        .px_2()
                        .py(px(5.))
                        .flex()
                        .items_center()
                        .gap_3()
                        .rounded(px(12.))
                        .when(!s.me, |d| {
                            d.cursor_pointer().wash(white(0.06).into()).on_click(cx.listener(move |this, _, _, cx| {
                                this.picked = (this.picked != Some(user)).then_some(user);
                                this.volume = None;
                                cx.notify();
                            }))
                        })
                        .child(face)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(name(s)))
                                .child(div().truncate().text_sm().text_color(rgb(color)).child(text)),
                        )
                        .child(mic);
                    rows.push(row.into_any_element());
                    if open {
                        rows.push(self.actions(s, r.manage, cx).into_any_element());
                    }
                }
            }
            let ending = (live && r.manage && !locked).then(|| {
                let row = div().flex().items_center().justify_center().gap_2();
                if self.ending {
                    row.child(div().text_sm().child(tr("Закончить для всех?", "End it for everyone?")))
                        .child(Self::pill("hall-end-yes", tr("Закончить", "End"), 0xff6961).on_click(cx.listener(|this, _, _, cx| {
                            this.ending = false;
                            this.ask(cx, Ask::End);
                        })))
                        .child(Self::pill("hall-end-no", tr("Отмена", "Cancel"), 0xffffff).on_click(cx.listener(|this, _, _, cx| {
                            this.ending = false;
                            cx.notify();
                        })))
                } else {
                    row.child(Self::pill("hall-end", tr("Закончить для всех", "End for everyone"), 0xff6961).on_click(cx.listener(|this, _, _, cx| {
                        this.ending = true;
                        cx.notify();
                    })))
                }
            });
            div()
                .id("hall-window")
                .size_full()
                .flex()
                .flex_col()
                .bg(rgb(0x1c1c1e))
                .text_color(white(0.95))
                .child(
                    div()
                        .relative()
                        .h(px(56.))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .child(div().absolute().inset_0().window_control_area(WindowControlArea::Drag))
                        .child(div().max_w(px((wide - 140.).max(80.))).truncate().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(div().text_xs().text_color(white(0.6)).child(state(&r)))
                        .child(div().absolute().top(px(12.)).left(px(12.)).child(mac::traffic_lights())),
                )
                .children(r.trouble.clone().filter(|_| live).map(|t| div().px_4().pb_2().text_xs().text_center().text_color(rgb(0xff6961)).child(t)))
                .child(
                    div()
                        .id("hall-people")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px_3()
                        .flex()
                        .flex_col()
                        .children(tiles(shown, wide).map(|t| t.pb_2()))
                        .children(rows),
                )
                .children(devices.map(|list| div().mx_3().mt_2().p_2().rounded(px(14.)).bg(white(0.06)).child(list)))
                .child(div().flex_none().pt_3().pb_4().flex().flex_col().gap_3().children(live.then(|| self.controls(&r, cx))).children(ending))
                .into_any_element()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Seat, doing, people};
    use crate::calls::group::FULL;

    #[test]
    fn a_line_says_what_the_person_is_doing() {
        let s = Seat { id: 1, name: String::new(), me: false, muted: false, forced: false, hand: false, speaking: true, silenced: false, volume: FULL };
        assert_eq!(doing(&s).0, "говорит");
        assert_eq!(doing(&Seat { volume: 5000, ..s.clone() }).0, "говорит · 50%");
        // Просьба важнее того, кто выключил микрофон.
        assert_eq!(doing(&Seat { muted: true, forced: true, hand: true, ..s.clone() }).0, "просит слова");
        assert_eq!(doing(&Seat { muted: true, ..s }).0, "микрофон выключен");
        assert_eq!((people(1), people(3), people(11)), ("1 участник".into(), "3 участника".into(), "11 участников".into()));
    }
}
