//! Отклик на мышь: едва заметная подсветка под курсором и мягкое нажатие.
//!
//! `div().id(..).wash(цвет)` кладёт первым ребёнком слой, который следит за мышью и рисует
//! подсветку; `live` перестраивает соседа этого слоя (значок, ручку переключателя) по тому же
//! состоянию. Само действие ничего не ждёт: щелчок срабатывает сразу, анимация идёт следом.
//! Кадры просит только пока что-то движется; при выключенных в Windows «эффектах анимации»
//! всё встаёт на место сразу.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{prelude::FluentBuilder as _, *};

use super::motion;
use crate::theme::{self, c};

/// Подсветка проявляется быстрее, чем гаснет: курсор, пробежавший по списку, оставляет мягкий след.
const HOVER_IN: Duration = Duration::from_millis(130);
const HOVER_OUT: Duration = Duration::from_millis(240);
const PRESS_IN: Duration = Duration::from_millis(90);
const PRESS_OUT: Duration = Duration::from_millis(260);

/// На сколько пикселей с каждой стороны поджимается нажатое.
const SINK: f32 = 2.0;
/// Строка от края до края карточки: подсветка с отступом и своим скруглением,
/// иначе у крайних строк её углы торчат из скруглённой карточки.
const INSET: f32 = 4.0;
const R_INSET: f32 = 12.0;
/// Кадры реже этого: наведение встаёт сразу, чтобы не добавлять работы и без того занятой машине.
const SLOW_FRAME: f32 = 0.045;

/// Насколько элемент под курсором и насколько нажат, 0..1. С пружиной чуть выходит за края.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Look {
    pub hover: f32,
    pub press: f32,
}

impl Look {
    /// Размер значка: под курсором чуть больше, под пальцем чуть меньше.
    pub(super) fn scale(self) -> f32 {
        1. + 0.05 * self.hover - 0.13 * self.press
    }
}

/// Состояние одного элемента. Всё считается от времени, кадры ничего не накапливают.
#[derive(Default)]
struct Feel {
    /// Уже рисовали: выбранное с самого начала не проявляется, а сразу стоит.
    seen: bool,
    over: bool,
    hover: Option<(f32, Instant)>,
    press: Option<Press>,
}

struct Press {
    from: f32,
    at: Instant,
    up: Option<Instant>,
}

fn part(at: Instant, now: Instant, time: Duration) -> f32 {
    (now.saturating_duration_since(at).as_secs_f32() / time.as_secs_f32()).min(1.)
}

impl Feel {
    fn hover_at(&self, now: Instant) -> f32 {
        let to = f32::from(u8::from(self.over));
        let time = if self.over { HOVER_IN } else { HOVER_OUT };
        self.hover.map_or(to, |(from, at)| from + (to - from) * theme::ease_out_cubic(part(at, now, time)))
    }

    fn press_at(&self, now: Instant) -> f32 {
        let Some(p) = &self.press else { return 0. };
        match p.up {
            Some(up) if now >= up => 1. - motion::ease(part(up, now, PRESS_OUT)),
            _ => p.from + (1. - p.from) * theme::ease_out_cubic(part(p.at, now, PRESS_IN)),
        }
    }

    fn look(&self, now: Instant) -> Look {
        Look { hover: self.hover_at(now), press: self.press_at(now) }
    }

    fn set_over(&mut self, over: bool, now: Instant, still: bool) {
        if self.over != over {
            let from = self.hover_at(now);
            self.over = over;
            self.hover = (!still).then_some((from, now));
        }
    }

    fn down(&mut self, now: Instant) {
        self.press = Some(Press { from: self.press_at(now).clamp(0., 1.), at: now, up: None });
    }

    /// Короткий щелчок всё равно виден целиком: отпускание ждёт, пока нажатие дойдёт до конца.
    fn up(&mut self, now: Instant) -> bool {
        match &mut self.press {
            Some(p) if p.up.is_none() => {
                p.up = Some(now.max(p.at + PRESS_IN));
                true
            }
            _ => false,
        }
    }

    /// Забывает законченное; `true` — ещё движется.
    fn settle(&mut self, now: Instant) -> bool {
        let time = if self.over { HOVER_IN } else { HOVER_OUT };
        self.hover = self.hover.filter(|(_, at)| part(*at, now, time) < 1.);
        let moving = match &self.press {
            Some(Press { up: Some(up), .. }) if part(*up, now, PRESS_OUT) >= 1. => {
                self.press = None;
                false
            }
            Some(Press { up: None, at, .. }) => part(*at, now, PRESS_IN) < 1.,
            Some(_) => true,
            None => false,
        };
        moving || self.hover.is_some()
    }
}

/// Слои с одинаковым путём имён (строки без своего `id`) различаются по порядку в кадре.
#[derive(Default)]
struct Group {
    next: usize,
    feels: Vec<Rc<RefCell<Feel>>>,
}

type Shared = Rc<RefCell<Group>>;

fn shared(id: &GlobalElementId, window: &mut Window) -> Shared {
    window.with_element_state(id, |state: Option<Shared>, _| {
        let state = state.unwrap_or_default();
        (state.clone(), state)
    })
}

thread_local! {
    /// Нажатое сейчас: у кнопки внутри строки откликается только кнопка.
    static HELD: RefCell<Option<Rc<RefCell<Feel>>>> = const { RefCell::new(None) };
    /// Когда был прошлый кадр с движением и сколько в среднем длится кадр.
    static PACE: Cell<(Option<Instant>, f32)> = const { Cell::new((None, 0.)) };
}

/// Среднее время кадра с учётом нового; перерыв между движениями кадром не считается.
fn paced(mean: f32, dt: f32) -> f32 {
    if dt > 0.25 { mean } else { mean + (dt - mean) * 0.2 }
}

fn note_frame(now: Instant) {
    PACE.with(|p| {
        let (last, mean) = p.get();
        let dt = last.map(|last| now.saturating_duration_since(last).as_secs_f32());
        // Несколько слоёв одного кадра рисуются почти разом: считается первый.
        if dt.is_none_or(|dt| dt > 0.004) {
            p.set((Some(now), dt.map_or(mean, |dt| paced(mean, dt))));
        }
    });
}

fn slow() -> bool {
    PACE.with(|p| p.get().1 > SLOW_FRAME)
}

#[derive(Clone, Copy)]
enum Paint {
    /// Под курсором проявляется этот цвет.
    Wash(Hsla),
    /// То же, но выбранное решает владелец (пункт меню, открытый чат).
    Lit(bool, Hsla),
    /// Сам ничего не рисует, только следит для `live`.
    Sense,
    /// Поверх своего фона — лёгкий слой цвета надписи.
    Ink(u32),
    /// Кнопка целиком: фон, кромка и цвет надписи. Нажатая чуть поджимается.
    Plate { bg: Hsla, edge: Option<Hsla>, ink: u32 },
}

struct Layer {
    paint: Paint,
    style: StyleRefinement,
    corners: CornersRefinement<AbsoluteLength>,
    night: bool,
}

const KEY: &str = "touch";

impl Element for Layer {
    type RequestLayoutState = ();
    type PrepaintState = (Hitbox, Rc<RefCell<Feel>>, Shared);

    fn id(&self) -> Option<ElementId> {
        Some(KEY.into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.refine(&self.style);
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, id: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, _: &mut App) -> Self::PrepaintState {
        let group = shared(id.expect("у слоя есть имя"), window);
        let feel = {
            let mut g = group.borrow_mut();
            // Кадр, который разметили, но не рисовали, порядок не обнулил.
            let at = if g.next > 4096 { 0 } else { g.next };
            g.next = at + 1;
            if g.feels.len() <= at {
                g.feels.resize_with(at + 1, Rc::default);
            }
            g.feels[at].clone()
        };
        (window.insert_hitbox(bounds, HitboxBehavior::Normal), feel, group)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (hitbox, feel, group): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        group.borrow_mut().next = 0;
        let now = Instant::now();
        let still = cx.reduce_motion();
        let lit = if let Paint::Lit(on, _) = self.paint { Some(on) } else { None };
        let over = lit.unwrap_or_else(|| hitbox.is_hovered(window) && !cx.has_active_drag());
        let (look, moving) = {
            let mut f = feel.borrow_mut();
            let first = !std::mem::replace(&mut f.seen, true);
            f.set_over(over, now, still || slow() || (first && lit.is_some()));
            if still {
                f.press = None;
            }
            (f.look(now), f.settle(now))
        };
        if moving {
            note_frame(now);
            window.request_animation_frame();
        }
        self.draw(bounds, look, window);

        let view = window.current_view();
        window.on_mouse_event({
            let (hitbox, feel) = (hitbox.clone(), feel.clone());
            move |ev: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let over = hitbox.is_hovered(window) && !cx.has_active_drag();
                // Ушли с элемента или отпустили кнопку там, где окно этого не увидело.
                let gone = !over || ev.pressed_button != Some(MouseButton::Left);
                let left = gone && feel.borrow_mut().up(Instant::now());
                if left || lit.is_none() && over != feel.borrow().over {
                    cx.notify(view);
                }
            }
        });
        if still {
            return;
        }
        window.on_mouse_event({
            let (hitbox, feel) = (hitbox.clone(), feel.clone());
            move |ev: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || ev.button != MouseButton::Left || !hitbox.is_hovered(window) {
                    return;
                }
                feel.borrow_mut().down(Instant::now());
                // Вложенный слой узнаёт о нажатии позже внешнего и забирает его себе.
                if let Some(outer) = HELD.with(|h| h.replace(Some(feel.clone()))).filter(|outer| !Rc::ptr_eq(outer, &feel)) {
                    let mut outer = outer.borrow_mut();
                    if outer.press.as_ref().is_some_and(|p| p.up.is_none()) {
                        outer.press = None;
                    }
                }
                cx.notify(view);
            }
        });
        window.on_mouse_event({
            let feel = feel.clone();
            move |ev: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && ev.button == MouseButton::Left && feel.borrow_mut().up(Instant::now()) {
                    HELD.with(|h| h.take());
                    cx.notify(view);
                }
            }
        });
    }
}

impl Layer {
    fn draw(&self, bounds: Bounds<Pixels>, look: Look, window: &mut Window) {
        let rem = window.rem_size();
        let corner = |r: Option<AbsoluteLength>| r.map_or(px(0.), |r| r.to_pixels(rem));
        let round = Corners {
            top_left: corner(self.corners.top_left),
            top_right: corner(self.corners.top_right),
            bottom_right: corner(self.corners.bottom_right),
            bottom_left: corner(self.corners.bottom_left),
        };
        let (hover, press) = (look.hover.clamp(0., 1.), look.press.clamp(0., 1.));
        let whole = round == Corners::default();
        let (bounds, round) = match self.paint {
            Paint::Wash(_) | Paint::Lit(..) if whole => (bounds.dilate(px(-INSET)), Corners::all(px(R_INSET))),
            _ => (bounds, round),
        };
        let bounds = bounds.dilate(px(-SINK * look.press));
        let round = round.clamp_radii_for_quad_size(bounds.size);
        let tint = |hex: u32| if self.night { crate::theme::at_night(|| c(hex)) } else { c(hex) };
        let glow = if self.night { hsla(0., 0., 1., 0.05) } else { crate::theme::glow(0.05) };
        let mut put = |color: Hsla| {
            if color.a > 0. {
                window.paint_quad(fill(bounds, color).corner_radii(round));
            }
        };
        match self.paint {
            Paint::Sense => {}
            Paint::Wash(color) | Paint::Lit(_, color) => {
                put(color.opacity(hover));
                put(glow.opacity(press));
            }
            Paint::Ink(ink) => put(tint(ink).opacity(0.05 * hover + 0.09 * press)),
            Paint::Plate { bg, edge, ink } => {
                window.paint_quad(quad(bounds, round, bg, if edge.is_some() { px(1.) } else { px(0.) }, edge.unwrap_or_default(), BorderStyle::Solid));
                let ink = tint(ink).opacity(0.05 * hover + 0.09 * press);
                if ink.a > 0. {
                    window.paint_quad(fill(bounds, ink).corner_radii(round));
                }
            }
        }
    }
}

/// Отклик для нажимаемого. Вызывать после скругления и до первого `child`.
pub(crate) trait Touch: Styled + ParentElement + Sized {
    /// Под курсором проявляется цвет `over`.
    fn wash(self, over: Hsla) -> Self {
        layered(self, Paint::Wash(over))
    }

    /// Подсветка выбранного: проявляется, пока `on`, где бы ни был курсор.
    fn lit(self, on: bool, over: Hsla) -> Self {
        layered(self, Paint::Lit(on, over))
    }

    /// Без подсветки: меняется только то, что внутри положено через `live`.
    fn sense(self) -> Self {
        layered(self, Paint::Sense)
    }

    /// У элемента свой фон: поверх ложится лёгкий слой цвета его надписи.
    fn ink(self, ink: u32) -> Self {
        layered(self, Paint::Ink(ink))
    }

    /// Кнопка со своим фоном, которая под нажатием поджимается. Фон рисует слой, а не она сама.
    fn plate(self, bg: impl Into<Hsla>, edge: Option<Hsla>, ink: u32) -> Self {
        layered(self, Paint::Plate { bg: bg.into(), edge, ink })
    }
}

impl<T: Styled + ParentElement> Touch for T {}

fn layered<T: Styled + ParentElement>(mut el: T, paint: Paint) -> T {
    let corners = el.style().corner_radii.clone();
    let mut style = StyleRefinement::default();
    style = style.absolute().top_0().left_0().size_full();
    el.child(Layer { paint, style, corners, night: crate::theme::night() })
}

/// Часть нажимаемого, которая сама меняется от наведения и нажатия. Кладётся прямо в элемент
/// с `wash`, `ink` или `plate`; у элемента должен быть свой `id`.
pub(super) fn live(build: impl FnOnce(Look) -> AnyElement + 'static) -> Live {
    // Строится позже, при раскладке: палитру надо запомнить сейчас.
    let night = crate::theme::night();
    Live(Some(Box::new(move |look| if night { crate::theme::at_night(|| build(look)) } else { build(look) })))
}

/// Значок, который под курсором чуть подрастает, а нажатый поджимается.
pub(super) fn icon(name: assets::IconName, size: f32, color: u32) -> Live {
    live(move |look| {
        let k = look.scale();
        super::mac::icon(name, size, color).when(k != 1., |i| i.transform(Transformation::scale(gpui_kit::size(k, k)))).into_any_element()
    })
}

/// Надпись, которая под курсором плавно меняет цвет.
pub(super) fn tinted(from: u32, to: u32, content: impl IntoElement) -> Live {
    let content = content.into_any_element();
    live(move |look| div().text_color(mix(from, to, look.hover)).child(content).into_any_element())
}

fn mix(from: u32, to: u32, t: f32) -> Hsla {
    let (a, b, t) = (Rgba::from(c(from)), Rgba::from(c(to)), t.clamp(0., 1.));
    let at = |a: f32, b: f32| a + (b - a) * t;
    Rgba { r: at(a.r, b.r), g: at(a.g, b.g), b: at(a.b, b.b), a: at(a.a, b.a) }.into()
}

pub(super) struct Live(Option<Box<dyn FnOnce(Look) -> AnyElement>>);

impl Element for Live {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(KEY.into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, id: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, AnyElement) {
        let group = shared(id.expect("у слоя есть имя"), window);
        let look = group.borrow().feels.first().map_or(Look::default(), |f| f.borrow().look(Instant::now()));
        let mut el = self.0.take().expect("размечается один раз")(look);
        (el.request_layout(window, cx), el)
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, el: &mut AnyElement, window: &mut Window, cx: &mut App) {
        el.prepaint(window, cx);
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, el: &mut AnyElement, _: &mut (), window: &mut Window, cx: &mut App) {
        el.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn a_quick_click_still_shows_the_whole_press() {
        let t0 = Instant::now();
        let mut f = Feel::default();
        f.down(t0);
        assert!(f.up(t0 + Duration::from_millis(5)));
        // Отпустили сразу, но нажатие дошло до конца и только потом пошло назад.
        assert!((f.press_at(t0 + PRESS_IN) - 1.).abs() < 1e-3);
        assert!(f.settle(t0 + PRESS_IN));
        assert!(!f.settle(t0 + PRESS_IN + PRESS_OUT));
        assert_eq!(f.look(t0 + PRESS_IN + PRESS_OUT), Look::default());
    }

    #[::core::prelude::v1::test]
    fn hover_turns_back_from_where_it_is_and_then_rests() {
        let t0 = Instant::now();
        let mut f = Feel::default();
        f.set_over(true, t0, false);
        let half = t0 + HOVER_IN / 2;
        let was = f.hover_at(half);
        assert!(was > 0. && was < 1.);
        f.set_over(false, half, false);
        assert!((f.hover_at(half) - was).abs() < 1e-5);
        assert!(!f.settle(half + HOVER_OUT));
        assert_eq!(f.hover_at(half + HOVER_OUT), 0.);
    }

    #[::core::prelude::v1::test]
    fn without_animations_hover_is_instant_and_asks_no_frames() {
        let t0 = Instant::now();
        let mut f = Feel::default();
        f.set_over(true, t0, true);
        assert_eq!(f.hover_at(t0), 1.);
        assert!(!f.settle(t0));
    }

    #[::core::prelude::v1::test]
    fn a_held_button_stays_down_without_frames() {
        let t0 = Instant::now();
        let mut f = Feel::default();
        f.down(t0);
        assert!(!f.settle(t0 + PRESS_IN));
        assert_eq!(f.press_at(t0 + PRESS_IN * 20), 1.);
    }

    #[::core::prelude::v1::test]
    fn only_a_steadily_slow_machine_loses_the_hover_fade() {
        let mean = (0..30).fold(0., |m, _| paced(m, 0.016));
        assert!(mean < SLOW_FRAME);
        // Один долгий кадр и перерыв между движениями ничего не решают.
        assert!(paced(paced(mean, 0.1), 5.) < SLOW_FRAME);
        assert!((0..30).fold(mean, |m, _| paced(m, 0.08)) > SLOW_FRAME);
    }

    /// Мгновенная подсветка рядом с плавной заметна: новое нажимаемое берёт `wash`, `ink` или `plate`.
    #[::core::prelude::v1::test]
    fn nothing_lights_up_with_a_jump() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![src.join("ui.rs"), src.join("emoji.rs")];
        files.extend(std::fs::read_dir(src.join("ui")).unwrap().map(|e| e.unwrap().path()));
        for path in files.iter().filter(|p| p.file_name().is_some_and(|n| n != "touch.rs")) {
            let text = std::fs::read_to_string(path).unwrap();
            assert!(!text.contains(".hover("), "{}", path.display());
        }
    }
}
