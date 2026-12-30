//! Видео «картинка в картинке»: маленькое окно поверх всех, пока переписка свободна.
//!
//! Декодер остаётся у экрана, открывшего видео; это окно только рисует его кадры и передаёт нажатия.

use gpui_kit::{assets::IconName, *};

use super::touch::Touch as _;
use super::{Cielgram, viewer::{self, white}};

const WIDTH: f32 = 360.;
const MARGIN: f32 = 24.;

/// Окно с видео, пока оно открыто.
pub(super) struct Pip {
    view: WeakEntity<PipView>,
    window: AnyWindowHandle,
}

pub(super) struct PipView {
    host: WeakEntity<Cielgram>,
    /// Окно с самим чатом: туда видео возвращается.
    home: AnyWindowHandle,
    over: bool,
}

/// Размер окна под кадр: длинная сторона одна и та же, узкое видео не становится полоской.
fn fit((w, h): (f32, f32)) -> (f32, f32) {
    let ratio = (w.max(1.) / h.max(1.)).clamp(0.5, 2.4);
    if ratio >= 1. { (WIDTH, WIDTH / ratio) } else { (WIDTH * ratio, WIDTH) }
}

impl Cielgram {
    /// Видео открыто во всё окно и закрывает переписку.
    pub(super) fn video_covers(&self) -> bool {
        self.video.is_some() && self.pip.is_none()
    }

    /// Новый кадр: пока видео в маленьком окне, переписка не перерисовывается.
    pub(super) fn video_frame(&self, cx: &mut Context<Self>) {
        match &self.pip {
            Some(pip) => {
                pip.view.update(cx, |_, cx| cx.notify()).ok();
            }
            None => cx.notify(),
        }
    }

    pub(super) fn open_pip(&mut self, natural: (f32, f32), window: &mut Window, cx: &mut Context<Self>) {
        if self.video.is_none() || self.pip.is_some() {
            return;
        }
        if std::mem::take(&mut self.video_fullscreen) && window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        let (w, h) = fit(natural);
        let area = window.display(cx).or_else(|| cx.primary_display()).map_or_else(|| window.bounds(), |d| d.visible_bounds());
        let corner = point(area.right() - px(w + MARGIN), area.bottom() - px(h + MARGIN));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(corner, size(px(w), px(h))))),
            window_min_size: Some(size(px(200.), px(112.))),
            titlebar: Some(TitlebarOptions { title: Some("CielGram".into()), appears_transparent: true, ..Default::default() }),
            focus: false,
            is_minimizable: false,
            ..Default::default()
        };
        let (host, home) = (cx.weak_entity(), window.window_handle());
        cx.defer(move |cx| {
            gpui_kit::open_window(options, cx, move |window, cx| {
                keep_above(window);
                let here = window.window_handle();
                let owner = host.clone();
                let view = cx.new(|_| PipView { host, home, over: false });
                let ending = owner.clone();
                window.on_window_should_close(cx, move |_, cx| {
                    ending.update(cx, |this, cx| this.close_video(cx)).ok();
                    true
                });
                let pip = Pip { view: view.downgrade(), window: here };
                owner
                    .update(cx, |this, cx| {
                        this.pip = Some(pip);
                        cx.notify();
                    })
                    .ok();
                view
            })
            .detach_and_log_err(cx);
        });
    }

    /// Убирает маленькое окно; что дальше с видео, решает вызвавший.
    pub(super) fn drop_pip(&mut self, cx: &mut Context<Self>) {
        let Some(pip) = self.pip.take() else { return };
        cx.defer(move |cx| {
            pip.window.update(cx, |_, window, _| window.remove_window()).ok();
        });
        cx.notify();
    }

    /// Видео возвращается в просмотр во всё окно.
    fn back_from_pip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_pip(cx);
        if let Some(key) = self.video_key {
            self.video_screen = Some(self.video_screen_for(key));
            window.focus(&self.video_focus, cx);
        }
        window.activate_window();
    }
}

impl PipView {
    fn act(&self, cx: &mut Context<Self>, run: impl FnOnce(&mut Cielgram, &mut Context<Cielgram>)) {
        self.host.update(cx, run).ok();
        cx.notify();
    }
}

impl Render for PipView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(host) = self.host.upgrade() else {
            window.remove_window();
            return div().into_any_element();
        };
        let host = host.read(cx);
        let locked = crate::passcode::locked();
        let Some(v) = host.video.as_ref().filter(|_| !locked) else { return div().size_full().bg(black()).into_any_element() };
        let playing = !v.paused() && !v.finished();
        let part = if v.total.is_zero() { 0. } else { (v.position().as_secs_f32() / v.total.as_secs_f32()).clamp(0., 1.) };
        let still = || host.video_key.and_then(|key| host.media.borrow().previews.get(&key).filter(|p| p.exists()).cloned()).map(|p| img(crate::photo::file(p)));
        // Окно можно растянуть не по форме кадра: размер берём прямо у окна.
        let all = window.viewport_size();
        // Пока первого кадра нет — миниатюра.
        let picture = v.frame().map(|f| viewer::whole(f, all).into_any_element()).or_else(|| still().map(|i| i.w(all.width).h(all.height).object_fit(ObjectFit::Contain).into_any_element()));
        let shown = self.over || !playing;
        let glyph = if playing { IconName::Pause } else { IconName::Play };
        div()
            .id("pip")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(black())
            .text_color(white(0.95))
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                this.over = *over;
                cx.notify();
            }))
            .children(picture.map(|p| div().absolute().inset_0().child(p)))
            // За любое место, кроме кнопок, окно таскается.
            .child(div().id("pip-drag").absolute().inset_0().window_control_area(WindowControlArea::Drag))
            .children(shown.then(|| div().absolute().inset_0().bg(hsla(0., 0., 0., 0.35))))
            .children(shown.then(|| {
                div()
                    .absolute()
                    .top(px(4.))
                    .left(px(4.))
                    .right(px(4.))
                    .flex()
                    .child(viewer::action("pip-close", IconName::X).on_click(cx.listener(|this, _, _, cx| this.act(cx, |host, cx| host.close_video(cx)))))
                    .child(div().flex_1())
                    .child(viewer::action("pip-back", IconName::Maximize2).on_click(cx.listener(|this, _, _, cx| {
                        let (host, home) = (this.host.clone(), this.home);
                        cx.defer(move |cx| {
                            home.update(cx, |_, window, cx| host.update(cx, |host, cx| host.back_from_pip(window, cx)).ok()).ok();
                        });
                    })))
            }))
            .children(shown.then(|| {
                div().absolute().inset_0().flex().items_center().justify_center().child(
                    div()
                        .id("pip-play")
                        .size(px(48.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(hsla(0., 0., 0., 0.4))
                        .cursor_pointer()
                        .occlude()
                        .wash(white(0.12))
                        .child(viewer::icon(glyph, 22., white(0.95)))
                        .on_click(cx.listener(|this, _, _, cx| this.act(cx, |host, cx| host.toggle_video(cx)))),
                )
            }))
            .children(shown.then(|| div().absolute().left_0().bottom_0().h(px(3.)).w(relative(part)).bg(white(0.9))))
            .into_any_element()
    }
}

fn hwnd_of(window: &Window) -> Option<windows_sys::Win32::Foundation::HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => Some(h.hwnd.get() as _),
        _ => None,
    }
}

/// В режиме стримера новое окно тоже не попадает в захват экрана.
pub(super) fn cover(window: &Window) {
    if let Some(hwnd) = hwnd_of(window) {
        crate::privacy::cover(hwnd);
    }
}

/// Поверх остальных окон, без кнопки на панели задач.
fn keep_above(window: &Window) {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let Some(hwnd) = hwnd_of(window) else { return };
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (style | WS_EX_TOOLWINDOW as isize) & !(WS_EX_APPWINDOW as isize));
        SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    cover(window);
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn the_window_takes_the_shape_of_the_picture() {
        assert_eq!(fit((1920., 1080.)), (360., 202.5));
        assert_eq!(fit((500., 1000.)), (180., 360.));
        // Очень узкое и пустое остаются такими, чтобы поместились кнопки.
        assert_eq!(fit((100., 1000.)), (180., 360.));
        assert_eq!(fit((0., 0.)), (360., 360.));
    }
}
