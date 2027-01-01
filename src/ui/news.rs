//! Окно «Что нового»: значок прилетает бумажным самолётиком, вокруг него летают самолётики
//! поменьше, а у каждой новости галочка «отправлено» сменяется двумя «прочитано».

use std::f32::consts::{PI, TAU};
use std::time::Instant;

use gpui_kit::*;

use super::{Cielgram, mac, ticks};
use crate::{
    lang::tr,
    news::{self, ITEMS},
    theme::{self, c},
};

const WIDTH: f32 = 420.;
const HERO: f32 = 168.;
/// Сторона значка, как в `mac::logo`.
const LOGO: f32 = 88.;
/// Где середина значка по высоте.
const MIDDLE: f32 = 84.;
/// Когда прилетел значок и когда пошли новости, секунды.
const ARRIVES: f32 = 1.1;
const FIRST_ROW: f32 = 0.7;
const NEXT_ROW: f32 = 0.16;
/// Через сколько после появления новости её «прочитали».
const READ_AFTER: f32 = 0.6;

/// Доля пути от `from` за `time` секунд.
fn part(t: f32, from: f32, time: f32) -> f32 {
    ((t - from) / time).clamp(0., 1.)
}

/// Какая часть полёта значка пройдена: разгон, торможение и в конце чуть дальше цели.
fn landing(p: f32) -> f32 {
    p * p * (3. - 2. * p) + 0.07 * (part(p, 0.6, 0.4) * PI).sin()
}

/// Где самолётик на своём пути: `side` — влево или вправо, `p` от 0 до 1.
fn flight(side: f32, lane: usize, p: f32) -> (f32, f32) {
    let x = WIDTH / 2. + side * (56. + p * (WIDTH / 2. - 70.));
    let height = [-34., 6., 40.][lane % 3];
    let y = MIDDLE + height * (0.35 + 0.65 * p) + 9. * (p * TAU + lane as f32 * 2.1).sin();
    (x, y)
}

/// Бумажный самолётик носом по `angle`; нижнее крыло темнее — это сгиб.
fn plane(window: &mut Window, at: Point<Pixels>, angle: f32, size: f32, color: Hsla) {
    let (sin, cos) = angle.sin_cos();
    let spot = |x: f32, y: f32| at + point(px(size * (x * cos - y * sin)), px(size * (x * sin + y * cos)));
    for (wing, shade) in [(-0.82, 1.), (0.72, 0.6)] {
        let mut path = PathBuilder::fill();
        path.move_to(spot(1., 0.));
        path.line_to(spot(-1., wing));
        path.line_to(spot(-0.45, 0.));
        path.close();
        if let Ok(path) = path.build() {
            window.paint_path(path, color.opacity(shade));
        }
    }
}

fn dot(window: &mut Window, at: Point<Pixels>, r: f32, color: Hsla) {
    let bounds = Bounds::centered_at(at, size(px(r * 2.), px(r * 2.)));
    window.paint_quad(fill(bounds, color).corner_radii(px(r)));
}

/// Всё, что вокруг значка. `t` — секунды с открытия.
fn sky(t: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let at = |(x, y): (f32, f32)| bounds.origin + point(px(x), px(y));
            // Цвет выбранного значка, заметный на фоне окна.
            let back = Rgba::from(c(theme::BACKDROP));
            let back = 255. * (0.299 * back.r + 0.587 * back.g + 0.114 * back.b);
            let tint: Hsla = rgb(crate::appicon::color(crate::appicon::chosen(), back)).into();
            // Круги расходятся от значка, когда он долетел.
            for ring in 0..2 {
                let p = part(t, ARRIVES - 0.15 + ring as f32 * 0.18, 0.9);
                if p > 0. && p < 1. {
                    let r = LOGO / 2. + 44. * (1. - (1. - p) * (1. - p));
                    let circle = Bounds::centered_at(at((WIDTH / 2., MIDDLE)), size(px(r * 2.), px(r * 2.)));
                    window.paint_quad(quad(circle, px(r), gpui_kit::transparent_black(), px(1.5), tint.opacity(0.55 * (1. - p)), BorderStyle::default()));
                }
            }
            // Самолётики по три в каждую сторону, с пунктиром следа.
            for (n, side) in [-1., 1.].into_iter().enumerate() {
                for lane in 0..3 {
                    let p = (t * 0.2 + lane as f32 / 3. + n as f32 * 0.17).fract();
                    let seen = (p * PI).sin() * part(t, 0.3, 0.6);
                    if seen <= 0.01 {
                        continue;
                    }
                    for step in 1..7 {
                        let back = p - step as f32 * 0.045;
                        if back > 0. {
                            dot(window, at(flight(side, lane, back)), 1.3, tint.opacity(seen * 0.5 * (1. - step as f32 / 7.)));
                        }
                    }
                    let (x, y) = flight(side, lane, p);
                    let (nx, ny) = flight(side, lane, p + 0.01);
                    plane(window, at((x, y)), (ny - y).atan2(nx - x), 6. + 3. * p, tint.opacity(seen));
                }
            }
            // След прилетающего значка.
            let p = part(t, 0., ARRIVES);
            for step in 1..10 {
                let back = p - step as f32 * 0.06;
                if back > 0. && p < 1. {
                    let (x, y) = arrival(back);
                    dot(window, at((WIDTH / 2. + x, MIDDLE + y)), 3. - step as f32 * 0.25, tint.opacity((1. - p) * 0.9));
                }
            }
        },
    )
    .absolute()
    .size_full()
}

/// Смещение значка от своего места: прилетает по дуге слева снизу.
fn arrival(p: f32) -> (f32, f32) {
    let left = 1. - landing(p);
    (-170. * left, 72. * left * left.abs().sqrt())
}

fn hero(t: f32) -> Div {
    let p = part(t, 0., ARRIVES);
    let (x, y) = arrival(p);
    // Прилетев, чуть покачивается.
    let bob = 2.5 * ((t - ARRIVES).max(0.) * 1.9).sin();
    div().relative().h(px(HERO)).w_full().overflow_hidden().child(sky(t)).child(
        div()
            .absolute()
            .left(px(WIDTH / 2. - LOGO / 2. + x))
            .top(px(MIDDLE - LOGO / 2. + y + bob))
            .opacity(part(t, 0., 0.25))
            .child(mac::logo()),
    )
}

fn row(n: usize, item: &news::Item, t: f32) -> Div {
    let from = FIRST_ROW + n as f32 * NEXT_ROW;
    let shown = theme::ease_out_cubic(part(t, from, 0.35));
    let read = t >= from + READ_AFTER;
    div()
        .relative()
        .left(px(18. * (1. - shown)))
        .opacity(shown)
        .px(px(12.))
        .py(px(9.))
        .rounded(px(theme::R_BUTTON))
        .bg(c(theme::DIALOG_OVER))
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD).child(tr(item.title.0, item.title.1)))
                // Ширина двух галочек занята сразу: заголовок не дёргается.
                .child(div().w(rems(17. / 16.)).flex_none().flex().justify_end().child(ticks::ticks(read, theme::SUB, theme::read_tick()))),
        )
        .child(div().text_size(theme::text(theme::T_SECTION)).text_color(c(theme::SUB)).child(tr(item.text.0, item.text.1)))
}

impl Cielgram {
    pub(super) fn news_view(&mut self, shown: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let since = *self.news_since.get_or_insert_with(Instant::now);
        // Без анимаций Windows — сразу всё на местах.
        let t = if cx.reduce_motion() {
            60.
        } else {
            window.request_animation_frame();
            since.elapsed().as_secs_f32()
        };
        let card = mac::sheet(WIDTH + 32.)
            .child(hero(t))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .opacity(part(t, 0.25, 0.4))
                    .child(div().text_size(theme::text(theme::T_TITLE * 1.25)).font_weight(FontWeight::BOLD).child(tr("Что нового", "What's new")))
                    .child(div().text_size(theme::text(theme::T_SECTION)).text_color(c(theme::SUB)).child(format!("CielGram {}", crate::version::text()))),
            )
            .child(div().flex().flex_col().gap_2().children(ITEMS.iter().enumerate().map(|(n, item)| row(n, item, t))))
            .child(mac::primary("news-ok", tr("Отлично", "Great")).on_click(cx.listener(|this, _, _, cx| this.close_news(cx))));
        mac::overlay_at(card, shown).into_any_element()
    }

    pub(super) fn close_news(&mut self, cx: &mut Context<Self>) {
        news::seen();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{WIDTH, arrival, flight, landing};

    #[test]
    fn the_icon_lands_in_its_place() {
        assert_eq!(landing(0.), 0.);
        assert!((landing(1.) - 1.).abs() < 1e-5);
        // Половину пути — на половине времени: полёт виден, а не только посадка.
        assert!((landing(0.5) - 0.5).abs() < 0.01);
        assert!(arrival(1.).0.abs() < 1e-3 && arrival(1.).1.abs() < 1e-3);
    }

    #[test]
    fn planes_stay_inside_the_window() {
        for side in [-1., 1.] {
            for lane in 0..3 {
                for step in 0..=20 {
                    let (x, y) = flight(side, lane, step as f32 / 20.);
                    assert!((0.0..=WIDTH).contains(&x) && (0.0..=super::HERO).contains(&y), "{x} {y}");
                }
            }
        }
    }
}
