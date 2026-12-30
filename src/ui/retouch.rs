//! Окно правки фото перед отправкой: обрезка, поворот и рисунок поверх.

use std::{collections::HashMap, path::PathBuf, sync::Arc};

use gpui_kit::{assets::IconName, prelude::FluentBuilder as _, *};
use image::DynamicImage;

use super::{Cielgram, mac, motion, touch::Touch as _, viewer::white};
use crate::{
    lang::tr,
    outgoing,
    retouch::{self, Edit, Grip, Rect, Stroke, Tool, WHOLE},
    theme,
};

/// Длинная сторона снимка в окне: полный размер нужен только готовому файлу.
const PREVIEW: u32 = 1800;
/// Поля вокруг снимка и место под кнопки внизу.
const MARGIN: f32 = 44.;
const BARS: f32 = 124.;
/// С какого расстояния мышь цепляет край рамки.
const NEAR: f32 = 14.;
const COLORS: [u32; 8] = [0xffffff, 0x000000, 0xff3b30, 0xff9500, 0xffcc00, 0x34c759, 0x0a84ff, 0xaf52de];
/// Самая тонкая и самая толстая линия, в долях длинной стороны.
const WIDTHS: (f32, f32) = (0.002, 0.04);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Crop,
    Draw,
}

/// Правленые снимки в очереди отправки: из какого файла сделан и что с ним сделали.
#[derive(Default)]
pub(super) struct Retouch {
    done: HashMap<PathBuf, (PathBuf, Edit)>,
    pub(super) open: Option<Editor>,
}

pub(super) struct Editor {
    /// Файл в очереди и исходный снимок, с которого всё начинается заново.
    staged: PathBuf,
    source: PathBuf,
    edit: Edit,
    mode: Mode,
    /// Уменьшенный исходный снимок и он же, повёрнутый для показа.
    base: Option<DynamicImage>,
    shown: Option<Arc<RenderImage>>,
    ratio: Option<(u32, u32)>,
    /// За что тянут рамку, откуда и какой она была.
    pull: Option<(Grip, Point<Pixels>, Rect)>,
    drawing: bool,
    tool: Tool,
    color: u32,
    width: f32,
    /// Снимок разобрать не вышло.
    broken: bool,
    saving: bool,
}

/// Где на экране лежит повёрнутый снимок целиком и какая его часть видна.
#[derive(Clone, Copy)]
struct Place {
    whole: Bounds<Pixels>,
    seen: Bounds<Pixels>,
}

impl Editor {
    /// Размер исходного снимка (уменьшенного): важны только пропорции.
    fn size(&self) -> (f32, f32) {
        self.base.as_ref().map_or((1., 1.), |p| (p.width() as f32, p.height() as f32))
    }

    fn place(&self, view: Size<Pixels>) -> Place {
        let (w, h) = self.edit.turned(self.size());
        let room = (f32::from(view.width) - 2. * MARGIN, f32::from(view.height) - MARGIN - BARS);
        // Обрезая, видят весь снимок, а рисуют уже на том, что останется.
        let part = if self.mode == Mode::Crop { WHOLE } else { self.edit.crop };
        let k = (room.0 / (w * part.w)).min(room.1 / (h * part.h)).max(0.001);
        let (sw, sh) = (w * part.w * k, h * part.h * k);
        let origin = point(px(MARGIN + (room.0 - sw) / 2.), px(MARGIN + (room.1 - sh) / 2.));
        let whole = Bounds { origin: origin - point(px(part.x * w * k), px(part.y * h * k)), size: size(px(w * k), px(h * k)) };
        Place { whole, seen: Bounds { origin, size: size(px(sw), px(sh)) } }
    }

    /// Пропорции рамки в долях снимка.
    fn shape(&self) -> Option<f32> {
        let (a, b) = self.ratio?;
        let (w, h) = self.edit.turned(self.size());
        // «Как у снимка»: ноль вместо чисел.
        Some(if a == 0 { 1. } else { a as f32 / b as f32 * h / w })
    }

    fn frame(&self, place: Place) -> Bounds<Pixels> {
        let r = self.edit.crop;
        Bounds {
            origin: place.whole.origin + point(place.whole.size.width * r.x, place.whole.size.height * r.y),
            size: size(place.whole.size.width * r.w, place.whole.size.height * r.h),
        }
    }

    fn spot(&self, at: Point<Pixels>, place: Place) -> (f32, f32) {
        let local = at - place.whole.origin;
        self.edit.back(((local.x / place.whole.size.width).clamp(0., 1.), (local.y / place.whole.size.height).clamp(0., 1.)))
    }

    fn render(&mut self, cx: &mut App) {
        if let Some(old) = self.shown.take() {
            cx.drop_image(old, None);
        }
        let Some(base) = &self.base else { return };
        let mut out = self.edit.orient(base).into_rgba8();
        // GPUI ждёт порядок BGRA.
        out.pixels_mut().for_each(|p| p.0.swap(0, 2));
        self.shown = Some(Arc::new(RenderImage::new([image::Frame::new(out)])));
    }
}

/// К каким сторонам рамки прилипла мышь. `None` — мимо рамки.
fn grip(frame: Bounds<Pixels>, at: Point<Pixels>) -> Option<Grip> {
    let near = px(NEAR);
    if !frame.dilate(near).contains(&at) {
        return None;
    }
    let close = |a: Pixels, b: Pixels| (a - b).abs() <= near;
    let (left, top) = (close(at.x, frame.left()), close(at.y, frame.top()));
    // У крошечной рамки обе стороны рядом: тянется правая и нижняя.
    let (right, bottom) = (close(at.x, frame.right()), close(at.y, frame.bottom()));
    Some(Grip { left: left && !right, right, top: top && !bottom, bottom })
}

fn cursor(g: Option<Grip>) -> CursorStyle {
    let Some(g) = g else { return CursorStyle::Arrow };
    match (g.left || g.right, g.top || g.bottom) {
        (true, true) if (g.left && g.top) || (g.right && g.bottom) => CursorStyle::ResizeUpLeftDownRight,
        (true, true) => CursorStyle::ResizeUpRightDownLeft,
        (true, false) => CursorStyle::ResizeLeftRight,
        (false, true) => CursorStyle::ResizeUpDown,
        (false, false) => CursorStyle::OpenHand,
    }
}

impl Cielgram {
    /// Открывает правку снимка из очереди отправки.
    pub(super) fn open_retouch(&mut self, index: usize, draw: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(staged) = self.staged.get(index).cloned() else { return };
        let (source, edit) = self.retouch.done.get(&staged).cloned().unwrap_or_else(|| (staged.clone(), Edit::default()));
        self.retouch.open = Some(Editor {
            staged,
            source: source.clone(),
            edit,
            mode: if draw { Mode::Draw } else { Mode::Crop },
            base: None,
            shown: None,
            ratio: None,
            pull: None,
            drawing: false,
            tool: Tool::Pen,
            color: COLORS[2],
            width: 0.008,
            broken: false,
            saving: false,
        });
        // Клавиши не должны доставаться подписи под окном.
        window.focus(&self.photo_focus, cx);
        let from = source.clone();
        let work = cx.background_executor().spawn(async move { crate::photo::decode(&from).map(|p| retouch::preview(&p, PREVIEW)) });
        cx.spawn(async move |this, cx| {
            let base = work.await;
            this.update(cx, |this, cx| {
                let Some(e) = this.retouch.open.as_mut().filter(|e| e.source == source && e.base.is_none()) else { return };
                e.broken = base.is_none();
                e.base = base;
                e.render(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn close_retouch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(image) = self.retouch.open.take().and_then(|e| e.shown) {
            cx.drop_image(image, Some(window));
        }
        self.compose.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    pub(super) fn retouch_key(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        match key.key.as_str() {
            "escape" => self.close_retouch(window, cx),
            "enter" => self.save_retouch(window, cx),
            "z" | "я" if key.modifiers.control => self.undo_stroke(cx),
            _ => {}
        }
    }

    fn undo_stroke(&mut self, cx: &mut Context<Self>) {
        if let Some(e) = self.retouch.open.as_mut().filter(|e| !e.drawing && !e.saving) {
            e.edit.strokes.pop();
            cx.notify();
        }
    }

    /// Снимок ушёл из очереди: исходная картинка из буфера больше не нужна.
    pub(super) fn retouch_gone(&mut self, path: &std::path::Path) {
        if let Some((source, _)) = self.retouch.done.remove(path) {
            outgoing::forget_pasted([source]);
        }
    }

    /// «Готово»: рисует правки в полном размере и ставит новый файл на место прежнего.
    fn save_retouch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.retouch.open.as_mut().filter(|e| !e.saving && e.base.is_some()) else { return };
        let (staged, source, edit) = (e.staged.clone(), e.source.clone(), e.edit.clone());
        if edit == Edit::default() {
            // Всё вернули как было: в очереди снова сам исходный файл.
            self.put_retouched(&staged, source, None);
            return self.close_retouch(window, cx);
        }
        if self.retouch.done.get(&staged).is_some_and(|(_, old)| *old == edit) {
            return self.close_retouch(window, cx);
        }
        e.saving = true;
        cx.notify();
        let (from, how) = (source.clone(), edit.clone());
        let work = cx.background_executor().spawn(async move {
            let (bytes, ext) = retouch::encode(&how.apply(crate::photo::decode(&from)?)).ok()?;
            let dir = outgoing::temp_media();
            std::fs::create_dir_all(&dir).ok()?;
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
            let path = dir.join(format!("paste-{stamp}-edit.{ext}"));
            crate::vault::write(&path, &bytes).ok()?;
            Some(path)
        });
        cx.spawn_in(window, async move |this, cx| {
            let path = work.await;
            this.update_in(cx, |this, window, cx| {
                // Пока сохраняли, окно могли закрыть.
                let open = this.retouch.open.as_ref().is_some_and(|e| e.staged == staged && e.saving);
                match path {
                    Some(path) if open => {
                        this.put_retouched(&staged, path, Some((source, edit)));
                        this.close_retouch(window, cx);
                    }
                    Some(path) => outgoing::forget_pasted([path]),
                    None => {
                        if let Some(e) = this.retouch.open.as_mut().filter(|_| open) {
                            e.saving = false;
                        }
                        this.toast(tr("Не удалось сохранить правку", "Could not save the changes").into(), cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn put_retouched(&mut self, staged: &std::path::Path, path: PathBuf, from: Option<(PathBuf, Edit)>) {
        let Some(slot) = self.staged.iter_mut().find(|p| *p == staged) else { return outgoing::forget_pasted(from.map(|_| path)) };
        *slot = path.clone();
        // Прошлая правка этого же снимка никому не нужна, а исходный файл остаётся.
        if self.retouch.done.remove(staged).is_some() && *staged != path {
            outgoing::forget_pasted([staged.to_path_buf()]);
        }
        if let Some(from) = from {
            self.retouch.done.insert(path, from);
        }
    }

    pub(super) fn retouch_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        theme::at_night(|| self.retouch_layer_dark(window, cx))
    }

    fn retouch_layer_dark(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let view = window.viewport_size();
        // Снимок убрали из очереди вместе с чатом: править больше нечего.
        if self.retouch.open.as_ref().is_some_and(|e| !self.staged.contains(&e.staged)) {
            self.retouch.open = None;
        }
        let e = self.retouch.open.as_ref()?;
        let place = e.place(view);
        let crop = e.mode == Mode::Crop;
        let picture = match &e.shown {
            Some(image) => {
                let local = place.whole.origin - place.seen.origin;
                div()
                    .absolute()
                    .left(place.seen.origin.x)
                    .top(place.seen.origin.y)
                    .w(place.seen.size.width)
                    .h(place.seen.size.height)
                    .overflow_hidden()
                    .child(img(image.clone()).absolute().left(local.x).top(local.y).w(place.whole.size.width).h(place.whole.size.height).object_fit(ObjectFit::Fill))
                    .child(strokes(&e.edit, e.size(), local, place.whole.size))
                    .into_any_element()
            }
            None => {
                let text = if e.broken { tr("Не удалось открыть снимок", "Could not open the picture") } else { tr("Загрузка…", "Loading…") };
                div().absolute().top(px(MARGIN)).left_0().right_0().bottom(px(BARS)).flex().items_center().justify_center().child(text).into_any_element()
            }
        };
        let frame = (crop && e.shown.is_some()).then(|| frame_view(e.frame(place), place.whole));
        let pointer = match (e.mode, e.pull) {
            (Mode::Draw, _) if place.seen.contains(&window.mouse_position()) => CursorStyle::Crosshair,
            (Mode::Draw, _) => CursorStyle::Arrow,
            (_, Some((g, ..))) => cursor(Some(g)),
            _ => cursor(grip(e.frame(place), window.mouse_position())),
        };
        let bars = self.retouch_bars(cx);
        let screen = div()
            .id("retouch")
            .track_focus(&self.photo_focus)
            .absolute()
            .inset_0()
            .occlude()
            .bg(hsla(0., 0., 0.04, 0.97))
            .text_color(white(0.95))
            .cursor(pointer)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                window.prevent_default();
                let view = window.viewport_size();
                let Some(e) = this.retouch.open.as_mut().filter(|e| e.shown.is_some() && !e.saving) else { return };
                let place = e.place(view);
                if e.mode == Mode::Crop {
                    e.pull = grip(e.frame(place), ev.position).map(|g| (g, ev.position, e.edit.crop));
                } else if place.seen.contains(&ev.position) {
                    let at = e.spot(ev.position, place);
                    // Толщину видят на экране: у обрезанного до мелочи снимка линия не должна расползаться.
                    let width = e.width * e.edit.crop.w.max(e.edit.crop.h);
                    e.edit.strokes.push(Stroke { tool: e.tool, color: e.color, width, points: vec![at] });
                    e.drawing = true;
                }
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                let view = window.viewport_size();
                let Some(e) = this.retouch.open.as_mut().filter(|e| e.shown.is_some() && !e.saving) else { return };
                if ev.pressed_button != Some(MouseButton::Left) {
                    (e.pull, e.drawing) = (None, false);
                    return cx.notify();
                }
                let place = e.place(view);
                if let Some((grip, from, start)) = e.pull {
                    let by = ev.position - from;
                    e.edit.crop = retouch::pull(start, grip, by.x / place.whole.size.width, by.y / place.whole.size.height, e.shape());
                } else if e.drawing {
                    let at = e.spot(ev.position, place);
                    if let Some(s) = e.edit.strokes.last_mut() {
                        if s.tool == Tool::Arrow {
                            s.points.truncate(1);
                        }
                        s.points.push(at);
                    }
                }
                cx.notify();
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                if let Some(e) = &mut this.retouch.open {
                    (e.pull, e.drawing) = (None, false);
                    cx.notify();
                }
            }))
            .child(picture)
            .children(frame)
            .child(bars);
        Some(deferred(motion::enter(div().absolute().inset_0().child(screen), "retouch-enter", theme::BOX, |el, t| el.opacity(t))).with_priority(25).into_any_element())
    }

    fn retouch_bars(&self, cx: &mut Context<Self>) -> Div {
        let Some(e) = &self.retouch.open else { return div() };
        let row = || div().flex().items_center().justify_center().gap_2();
        let round = |id: &'static str, icon: IconName, on: bool| {
            div()
                .id(id)
                .size(px(36.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .when(on, |d| d.bg(white(0.2)))
                .wash(white(0.12))
                .child(super::viewer::icon(icon, 18., white(if on { 1. } else { 0.75 })))
        };
        let tools = if e.mode == Mode::Crop {
            let shapes: [(&str, Option<(u32, u32)>); 6] =
                [(tr("Свободно", "Free"), None), (tr("Как у снимка", "Original"), Some((0, 0))), ("1:1", Some((1, 1))), ("4:3", Some((4, 3))), ("3:2", Some((3, 2))), ("16:9", Some((16, 9)))];
            let chips = shapes.into_iter().enumerate().map(|(i, (label, ratio))| {
                div()
                    .id(("retouch-ratio", i))
                    .px_3()
                    .py(px(5.))
                    .rounded_full()
                    .text_sm()
                    .cursor_pointer()
                    .when(e.ratio == ratio, |d| d.bg(white(0.2)))
                    .wash(white(0.12))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(e) = &mut this.retouch.open {
                            e.ratio = ratio;
                            if let Some(shape) = e.shape() {
                                e.edit.crop = retouch::shaped(e.edit.crop, shape);
                            }
                            cx.notify();
                        }
                    }))
            });
            row()
                .child(round("retouch-turn", IconName::RotateCcwSquare, false).on_click(cx.listener(|this, _, _, cx| {
                    if let Some(e) = &mut this.retouch.open {
                        e.edit.turn();
                        // «4:3» после поворота стало бы «3:4»: рамку оставляем как есть, а выбор снимаем.
                        e.ratio = e.ratio.filter(|r| r.0 == r.1);
                        e.render(cx);
                        cx.notify();
                    }
                })))
                .child(round("retouch-flip", IconName::FlipHorizontal2, e.edit.flip).on_click(cx.listener(|this, _, _, cx| {
                    if let Some(e) = &mut this.retouch.open {
                        e.edit.mirror();
                        e.render(cx);
                        cx.notify();
                    }
                })))
                .child(div().w(px(8.)))
                .children(chips)
        } else {
            let pens = [("retouch-pen", IconName::Brush, Tool::Pen), ("retouch-marker", IconName::Highlighter, Tool::Marker), ("retouch-arrow", IconName::MoveUpRight, Tool::Arrow)].map(|(id, icon, tool)| {
                round(id, icon, e.tool == tool).on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(e) = &mut this.retouch.open {
                        e.tool = tool;
                        cx.notify();
                    }
                }))
            });
            let paints = COLORS.into_iter().enumerate().map(|(i, color)| {
                let on = e.color == color;
                div()
                    .id(("retouch-color", i))
                    .size(px(26.))
                    .flex_none()
                    .p(px(3.))
                    .rounded_full()
                    .border_2()
                    .border_color(if on { white(0.95) } else { white(0.) })
                    .cursor_pointer()
                    .child(div().size_full().rounded_full().border_1().border_color(white(0.25)).bg(rgb(color)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(e) = &mut this.retouch.open {
                            e.color = color;
                            cx.notify();
                        }
                    }))
            });
            let weak = cx.entity().downgrade();
            let at = ((e.width - WIDTHS.0) / (WIDTHS.1 - WIDTHS.0)).clamp(0., 1.).sqrt();
            let slider = mac::slider(
                "retouch-width",
                at,
                move |at, _, cx| {
                    weak.update(cx, |this, cx| {
                        if let Some(e) = &mut this.retouch.open {
                            e.width = WIDTHS.0 + at * at * (WIDTHS.1 - WIDTHS.0);
                            cx.notify();
                        }
                    })
                    .ok();
                },
                |_, _| {},
            );
            row()
                .children(pens)
                .child(div().w(px(8.)))
                .children(paints)
                .child(div().w(px(110.)).mx_2().child(slider))
                .child(round("retouch-undo", IconName::Undo2, false).when(e.edit.strokes.is_empty(), |d| d.opacity(0.35)).on_click(cx.listener(|this, _, _, cx| this.undo_stroke(cx))))
        };
        let mode = |id, icon, to: Mode| {
            round(id, icon, e.mode == to).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(e) = &mut this.retouch.open {
                    e.mode = to;
                    cx.notify();
                }
            }))
        };
        let button = |id: &'static str, label: &'static str, strong: bool| {
            let (bg, ink) = if strong { theme::on_colors() } else { (0x2c2c2e, 0xffffff) };
            div().id(id).min_w(px(104.)).h(px(34.)).px_4().flex().items_center().justify_center().rounded_full().text_sm().font_weight(FontWeight::MEDIUM).text_color(rgb(ink)).cursor_pointer().plate(rgb(bg), None, ink).child(label)
        };
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(px(BARS - 12.))
            .px_4()
            .pb_3()
            .flex()
            .flex_col()
            .justify_end()
            .gap_3()
            // Нажатия на кнопки не рисуют и не двигают рамку.
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(tools)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(button("retouch-cancel", tr("Отмена", "Cancel"), false).on_click(cx.listener(|this, _, window, cx| this.close_retouch(window, cx))))
                    .child(row().child(mode("retouch-crop", IconName::Crop, Mode::Crop)).child(mode("retouch-draw", IconName::Brush, Mode::Draw)))
                    .child(button("retouch-done", if e.saving { tr("Сохраняю…", "Saving…") } else { tr("Готово", "Done") }, true).on_click(cx.listener(|this, _, window, cx| this.save_retouch(window, cx)))),
            )
    }

    /// Значки у снимка в окне отправки: обрезать, рисовать, убрать.
    pub(super) fn retouch_buttons(&self, index: usize, group: SharedString, cx: &mut Context<Self>) -> Div {
        let button = |id: &'static str, icon: IconName| {
            div()
                .id((id, index))
                .size(px(30.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .plate(hsla(0., 0., 0., 0.55), None, 0xffffff)
                .child(super::touch::icon(icon, 15., 0xffffff))
        };
        div()
            .absolute()
            .bottom(px(8.))
            .right(px(8.))
            .flex()
            .gap(px(6.))
            .invisible()
            .group_hover(group, |s| s.visible())
            .child(button("staged-crop", IconName::Crop).on_click(cx.listener(move |this, _, window, cx| this.open_retouch(index, false, window, cx))))
            .child(button("staged-draw", IconName::Brush).on_click(cx.listener(move |this, _, window, cx| this.open_retouch(index, true, window, cx))))
            .child(button("staged-drop", IconName::Trash).on_click(cx.listener(move |this, _, _, cx| {
                this.unstage(index, cx);
                if this.staged.is_empty() {
                    this.cancel_staged(cx);
                }
            })))
    }
}

/// Рисунок поверх снимка. `local` — где начинается снимок внутри видимой части.
fn strokes(edit: &Edit, (w, h): (f32, f32), local: Point<Pixels>, shown: Size<Pixels>) -> impl IntoElement {
    let k = f32::from(shown.width) / edit.turned((w, h)).0;
    let list: Vec<(Vec<Vec<Point<Pixels>>>, f32, Hsla)> = edit
        .strokes
        .iter()
        .map(|s| {
            let lines = retouch::lines(s, w, h)
                .into_iter()
                .map(|line| {
                    line.into_iter()
                        .map(|(x, y)| {
                            let (x, y) = edit.there((x / w, y / h));
                            local + point(shown.width * x, shown.height * y)
                        })
                        .collect()
                })
                .collect();
            (lines, (s.width * w.max(h) * k).max(1.), Hsla { a: retouch::alpha(s.tool), ..rgb(s.color).into() })
        })
        .collect();
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            for (lines, width, color) in &list {
                for line in lines {
                    let (Some(first), Some(last)) = (line.first(), line.last()) else { continue };
                    let mut path = PathBuilder::stroke(px(*width));
                    path.move_to(bounds.origin + *first);
                    line.iter().skip(1).for_each(|p| path.line_to(bounds.origin + *p));
                    if line.len() > 1 {
                        if let Ok(path) = path.build() {
                            window.paint_path(path, *color);
                        }
                    }
                    // Концы круглые, как в готовом файле; у маркера круг дал бы тёмное пятно.
                    if color.a >= 1. || line.len() == 1 {
                        for p in [first, last] {
                            let half = px(width / 2.);
                            let dot = Bounds { origin: bounds.origin + *p - point(half, half), size: size(px(*width), px(*width)) };
                            window.paint_quad(fill(dot, *color).corner_radii(half));
                            if first == last {
                                break;
                            }
                        }
                    }
                }
            }
        },
    )
    .absolute()
    .size_full()
}

/// Рамка обрезки: снаружи темнее, внутри сетка третей, уголки толще.
fn frame_view(frame: Bounds<Pixels>, whole: Bounds<Pixels>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let o = bounds.origin;
            let mut rect = |x: Pixels, y: Pixels, w: Pixels, h: Pixels, color: Hsla| {
                if w > px(0.) && h > px(0.) {
                    window.paint_quad(fill(Bounds { origin: o + point(x, y), size: size(w, h) }, color));
                }
            };
            let dim = hsla(0., 0., 0., 0.6);
            let (l, t, r, b) = (frame.left(), frame.top(), frame.right(), frame.bottom());
            rect(whole.left(), whole.top(), whole.size.width, t - whole.top(), dim);
            rect(whole.left(), b, whole.size.width, whole.bottom() - b, dim);
            rect(whole.left(), t, l - whole.left(), b - t, dim);
            rect(r, t, whole.right() - r, b - t, dim);
            let (line, thin) = (white(0.35), px(1.));
            for i in 1..3 {
                let k = i as f32 / 3.;
                rect(l + frame.size.width * k, t, thin, b - t, line);
                rect(l, t + frame.size.height * k, r - l, thin, line);
            }
            let edge = white(0.9);
            rect(l, t, r - l, thin, edge);
            rect(l, b - thin, r - l, thin, edge);
            rect(l, t, thin, b - t, edge);
            rect(r - thin, t, thin, b - t, edge);
            let (long, thick) = (px(20.).min(frame.size.width / 2.).min(frame.size.height / 2.), px(3.));
            for (x, w) in [(l - thick, long), (r + thick - long, long)] {
                rect(x, t - thick, w, thick, edge);
                rect(x, b, w, thick, edge);
            }
            for (y, h) in [(t - thick, long), (b + thick - long, long)] {
                rect(l - thick, y, thick, h, edge);
                rect(r, y, thick, h, edge);
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}
