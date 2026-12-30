//! Окно видеозвонка, как в Telegram для macOS: собеседник во весь экран, своя камера в углу,
//! кнопки снизу. Закрыть окно — не положить трубку: разговор остаётся карточкой в главном окне.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{assets::IconName, *};

use super::call::{GREEN, round};
use super::viewer::{self, white};
use super::{Cielgram, mac};
use crate::calls::engine::far_face;
use crate::calls::picture::{Face, Faces};
use crate::calls::{Request, Stage, View};
use crate::lang::tr;
use crate::{privacy, theme};

/// Как часто забираем кадры: чаще камеры не снимают.
const STEP: Duration = Duration::from_millis(30);
const WIDTH: f32 = 760.;
const HEIGHT: f32 = 560.;
/// Ширина своей камеры в углу.
const OWN: f32 = 180.;

/// Последние кадры: своя камера и собеседники.
pub(super) type Images = std::collections::HashMap<Face, Arc<RenderImage>>;

pub(super) struct Opened {
    view: WeakEntity<CallWindow>,
    window: AnyWindowHandle,
}

pub(super) struct CallWindow {
    host: WeakEntity<Cielgram>,
    over: bool,
}

/// Забирает у ядра свежий кадр, а выключенное убирает: последний кадр не должен висеть.
/// Отвечает, изменилась ли картинка.
pub(super) fn next_frame(images: &mut Images, faces: &Faces, face: Face, on: bool, cx: &mut App) -> bool {
    let image = faces.take(face).filter(|_| on).and_then(|p| image::RgbaImage::from_raw(p.w, p.h, p.data));
    let old = match image {
        Some(image) => images.insert(face, Arc::new(RenderImage::new(vec![image::Frame::new(image)]))),
        None if on => return false,
        None => images.remove(&face),
    };
    let changed = on || old.is_some();
    if let Some(old) = old {
        cx.drop_image(old, None);
    }
    changed
}

/// Есть что показывать.
fn seeing(v: &View) -> bool {
    (v.camera || v.seen) && !matches!(v.stage, Stage::Ended(_))
}

impl Cielgram {
    /// Звонок изменился: открыть окно, если появилось видео, и начать забирать кадры.
    pub(super) fn call_window_event(&mut self, cx: &mut Context<Self>) {
        let Some(v) = self.call.view.clone() else { return self.drop_call_window(cx) };
        if let Some(opened) = &self.call.window {
            opened.view.update(cx, |_, cx| cx.notify()).ok();
        }
        if !seeing(&v) {
            return;
        }
        if self.call.window.is_none() && self.call.put_away != v.call {
            self.open_call_window(cx);
        }
        if !self.call.watching {
            self.call.watching = true;
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(STEP).await;
                    let Ok(true) = this.update(cx, |this, cx| this.call_frames(cx)) else { break };
                }
            })
            .detach();
        }
    }

    /// Забирает свежие кадры; `false` — видео больше нет.
    fn call_frames(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(v) = self.call.view.clone().filter(seeing) else {
            for (_, old) in self.call.images.drain() {
                cx.drop_image(old, None);
            }
            self.call.watching = false;
            return false;
        };
        // Окна нет: кадры лежат у ядра, и лишних оно не готовит.
        let Some(opened) = &self.call.window else { return true };
        let mut fresh = false;
        for face in [Face::Near, far_face(false), far_face(true)] {
            let on = match face {
                Face::Near => v.camera,
                _ => v.seen,
            };
            fresh |= next_frame(&mut self.call.images, &v.faces, face, on && (face != far_face(true) || v.screen), cx);
        }
        if fresh {
            opened.view.update(cx, |_, cx| cx.notify()).ok();
        }
        true
    }

    pub(super) fn open_call_window(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.call.opening, true) {
            return;
        }
        self.call.put_away = 0;
        let host = cx.weak_entity();
        cx.defer(move |cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx))),
                window_min_size: Some(size(px(420.), px(340.))),
                titlebar: Some(TitlebarOptions { title: Some("CielGram".into()), appears_transparent: true, ..Default::default() }),
                focus: !crate::desktop::demo() || std::env::var_os("CIEL_DEMO_FOCUS").is_some(),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                super::pip::cover(window);
                let here = window.window_handle();
                let view = cx.new(|_| CallWindow { host: host.clone(), over: false });
                let closing = host.clone();
                window.on_window_should_close(cx, move |_, cx| {
                    closing
                        .update(cx, |this, cx| {
                            this.call.window = None;
                            this.call.put_away = this.call.view.as_ref().map_or(0, |v| v.call);
                            cx.notify();
                        })
                        .ok();
                    true
                });
                let opened = Opened { view: view.downgrade(), window: here };
                host.update(cx, |this, cx| {
                    this.call.opening = false;
                    this.call.window = Some(opened);
                    // Пока окно открывалось, трубку могли положить.
                    if this.call.view.is_none() {
                        this.drop_call_window(cx);
                    }
                    cx.notify();
                })
                .ok();
                view
            })
            .detach_and_log_err(cx);
        });
    }

    pub(super) fn drop_call_window(&mut self, cx: &mut Context<Self>) {
        let Some(opened) = self.call.window.take() else { return };
        cx.defer(move |cx| {
            opened.window.update(cx, |_, window, _| window.remove_window()).ok();
        });
        cx.notify();
    }

    /// Звонок сейчас в своём окне: карточка в главном не нужна.
    pub(super) fn call_moved_out(&self) -> bool {
        self.call.window.is_some()
    }
}

impl CallWindow {
    fn act(&self, cx: &mut Context<Self>, request: Request) {
        self.host.update(cx, |host, _| host.call_request(request)).ok();
    }

    /// Кнопка с подписью под ней.
    fn labelled(button: Stateful<Div>, label: &'static str) -> Div {
        div().w(px(84.)).flex().flex_col().items_center().gap(px(6.)).child(button.occlude()).child(div().text_xs().text_color(white(0.85)).child(label))
    }

    fn controls(&self, v: &View, cx: &mut Context<Self>) -> Div {
        let row = div().flex().justify_center().gap_2();
        if matches!(v.stage, Stage::Ended(_)) {
            return row;
        }
        let (muted, camera) = (v.muted, v.camera);
        // Включённое выключают, поэтому «выключено» светлое, как в macOS.
        let plain = |id, on: bool, icon: IconName, off: IconName| {
            let (icon, bg, ink) = if on { (icon, 0x3a3a3c, 0xffffff) } else { (off, 0xffffff, 0x000000) };
            round(id, icon, bg, ink)
        };
        if v.stage == Stage::Incoming {
            return row
                .child(Self::labelled(round("call-decline", IconName::PhoneOff, theme::RED, 0xffffff).on_click(cx.listener(|this, _, _, cx| this.act(cx, Request::Hangup))), tr("Отклонить", "Decline")))
                .child(Self::labelled(round("call-accept", IconName::Phone, GREEN, 0xffffff).on_click(cx.listener(|this, _, _, cx| this.act(cx, Request::Accept { video: false }))), tr("Ответить", "Accept")));
        }
        row.child(Self::labelled(
            plain("call-camera", camera, IconName::Video, IconName::VideoOff).on_click(cx.listener(move |this, _, _, cx| this.act(cx, Request::Camera(!camera)))),
            tr("Камера", "Camera"),
        ))
        .child(Self::labelled(
            plain("call-mute", !muted, IconName::Mic, IconName::MicOff).on_click(cx.listener(move |this, _, _, cx| this.act(cx, Request::Mute(!muted)))),
            tr("Микрофон", "Microphone"),
        ))
        .child(Self::labelled(round("call-hangup", IconName::PhoneOff, theme::RED, 0xffffff).on_click(cx.listener(|this, _, _, cx| this.act(cx, Request::Hangup))), tr("Завершить", "End")))
    }
}

impl Render for CallWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(host) = self.host.upgrade() else {
            window.remove_window();
            return div().into_any_element();
        };
        let host = host.read(cx);
        let Some(v) = host.call.view.clone() else { return div().size_full().bg(black()).into_any_element() };
        // При закрытом паролем приложении лица и имя не видны, а трубку положить можно.
        let locked = crate::passcode::locked();
        let hide = privacy::on() || locked;
        let name = if locked { tr("Звонок", "Call").to_string() } else { host.call_name(v.user) };
        let picture = host.avatars.get(&v.user).filter(|_| !hide).cloned();
        let image = |face| host.call.images.get(&face).filter(|_| !hide).cloned();
        let far = image(far_face(true)).or_else(|| image(far_face(false)));
        let near = image(Face::Near);
        let status = super::call::status(&v);
        let shown = self.over || far.is_none();
        let title = div()
            .flex()
            .flex_col()
            .items_center()
            .child(div().max_w(px(360.)).truncate().font_weight(FontWeight::SEMIBOLD).child(name.clone()))
            .child(div().text_sm().text_color(white(0.7)).child(status))
            .children(v.trouble.clone().map(|t| div().pt_1().max_w(px(420.)).text_xs().text_center().text_color(rgb(theme::RED)).child(t)));
        let title = if far.is_some() {
            div().absolute().top(px(10.)).left_0().right_0().flex().justify_center().child(title)
        } else {
            let face = mac::avatar(v.user, &name, picture, 128.);
            div().absolute().top_0().left_0().right_0().bottom(px(110.)).flex().flex_col().items_center().justify_center().gap_4().child(face).child(title)
        };
        let own = near.map(|image| {
            let natural = image.size(0);
            let ratio = (natural.width.0 as f32 / natural.height.0.max(1) as f32).clamp(0.5, 2.);
            div()
                .absolute()
                .right(px(16.))
                .bottom(px(if shown { 116. } else { 16. }))
                .w(px(OWN))
                .h(px(OWN / ratio))
                .rounded(px(12.))
                .overflow_hidden()
                .shadow_lg()
                .child(img(ImageSource::from(image)).size_full().rounded(px(12.)).object_fit(ObjectFit::Cover))
        });
        let emojis = (!v.emojis.is_empty() && shown).then(|| {
            div().absolute().top(px(10.)).right(px(14.)).flex().flex_col().items_end().child(div().text_lg().child(v.emojis.clone())).child(div().text_xs().text_color(white(0.6)).child(tr("ключ: сверьте вслух", "key: compare aloud")))
        });
        let dim = |top: bool| {
            let (from, to) = (linear_color_stop(hsla(0., 0., 0., 0.65), 0.), linear_color_stop(hsla(0., 0., 0., 0.), 1.));
            let band = div().absolute().left_0().right_0().bg(linear_gradient(if top { 180. } else { 0. }, from, to));
            if top { band.top_0().h(px(90.)) } else { band.bottom_0().h(px(150.)) }
        };
        let all = window.viewport_size();
        let over_picture = shown && far.is_some();
        theme::at_night(|| {
            div()
                .id("call-window")
                .relative()
                .size_full()
                .overflow_hidden()
                .bg(rgb(0x1c1c1e))
                .text_color(white(0.95))
                .on_hover(cx.listener(|this, over: &bool, _, cx| {
                    this.over = *over;
                    cx.notify();
                }))
                .children(far.map(|image| div().absolute().inset_0().bg(black()).child(viewer::whole(image, all))))
                .child(div().id("call-drag").absolute().inset_0().window_control_area(WindowControlArea::Drag))
                .children(over_picture.then(|| dim(true)))
                .children(over_picture.then(|| dim(false)))
                .children(shown.then_some(title))
                .children(emojis)
                .children(own)
                // Всегда на виду: над кнопками окна Windows считает, что указатель ушёл, и они исчезали бы под ним.
                .child(div().absolute().top(px(12.)).left(px(12.)).child(mac::traffic_lights()))
                .children(shown.then(|| div().absolute().left_0().right_0().bottom(px(20.)).child(self.controls(&v, cx))))
                .into_any_element()
        })
    }
}
