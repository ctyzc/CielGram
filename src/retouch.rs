//! Правка фото перед отправкой: поворот, отражение, обрезка и рисунок поверх.
//! Всё считается в долях снимка, поэтому на экране и в готовом файле выходит одно и то же.

use image::{DynamicImage, RgbaImage, imageops};

/// Рамка обрезки в долях повёрнутого снимка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const WHOLE: Rect = Rect { x: 0., y: 0., w: 1., h: 1. };
/// Меньше этой доли снимка рамку не сжать.
const LEAST: f32 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Pen,
    /// Полупрозрачный: под ним видно снимок.
    Marker,
    Arrow,
}

/// Линия в долях исходного снимка: поворот её не портит.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub tool: Tool,
    pub color: u32,
    /// Толщина в долях длинной стороны.
    pub width: f32,
    pub points: Vec<(f32, f32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    /// Повороты по четверти против часовой стрелки, затем отражение слева направо.
    pub turns: u8,
    pub flip: bool,
    pub crop: Rect,
    pub strokes: Vec<Stroke>,
}

impl Default for Edit {
    fn default() -> Self {
        Self { turns: 0, flip: false, crop: WHOLE, strokes: Vec::new() }
    }
}

impl Edit {
    /// Размер снимка после поворота.
    pub fn turned(&self, (w, h): (f32, f32)) -> (f32, f32) {
        if self.turns % 2 == 1 { (h, w) } else { (w, h) }
    }

    /// Точка исходного снимка → точка повёрнутого.
    pub fn there(&self, (mut x, mut y): (f32, f32)) -> (f32, f32) {
        for _ in 0..self.turns % 4 {
            (x, y) = (y, 1. - x);
        }
        (if self.flip { 1. - x } else { x }, y)
    }

    /// Обратно: точка на экране → точка исходного снимка.
    pub fn back(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let (mut x, mut y) = (if self.flip { 1. - x } else { x }, y);
        for _ in 0..self.turns % 4 {
            (x, y) = (1. - y, x);
        }
        (x, y)
    }

    /// Ещё четверть против часовой стрелки вместе с рамкой.
    pub fn turn(&mut self) {
        // Отражённое изображение крутится навстречу исходному.
        self.turns = (self.turns + if self.flip { 3 } else { 1 }) % 4;
        let r = self.crop;
        self.crop = Rect { x: r.y, y: 1. - r.x - r.w, w: r.h, h: r.w };
    }

    pub fn mirror(&mut self) {
        self.flip = !self.flip;
        self.crop.x = 1. - self.crop.x - self.crop.w;
    }

    pub fn orient(&self, pic: &DynamicImage) -> DynamicImage {
        let pic = match self.turns % 4 {
            1 => pic.rotate270(),
            2 => pic.rotate180(),
            3 => pic.rotate90(),
            _ => pic.clone(),
        };
        if self.flip { pic.fliph() } else { pic }
    }

    /// Готовая картинка.
    pub fn apply(&self, pic: DynamicImage) -> DynamicImage {
        let pic = if self.strokes.is_empty() {
            pic
        } else {
            let clear = pic.color().has_alpha();
            let mut out = pic.into_rgba8();
            self.strokes.iter().for_each(|s| draw(&mut out, s));
            let out = DynamicImage::from(out);
            if clear { out } else { out.into_rgb8().into() }
        };
        let pic = self.orient(&pic);
        if self.crop == WHOLE {
            return pic;
        }
        let (w, h) = (pic.width() as f32, pic.height() as f32);
        let r = self.crop;
        let (x, y) = ((r.x * w).round() as u32, (r.y * h).round() as u32);
        let (cw, ch) = (((r.w * w).round() as u32).max(1), ((r.h * h).round() as u32).max(1));
        pic.crop_imm(x.min(pic.width() - 1), y.min(pic.height() - 1), cw, ch)
    }
}

/// Ломаные линии рисунка в точках снимка `w`×`h`.
pub fn lines(s: &Stroke, w: f32, h: f32) -> Vec<Vec<(f32, f32)>> {
    let at = |p: &(f32, f32)| (p.0 * w, p.1 * h);
    let (Some(first), Some(last)) = (s.points.first().map(at), s.points.last().map(at)) else { return Vec::new() };
    if s.tool != Tool::Arrow {
        return vec![s.points.iter().map(at).collect()];
    }
    let (dx, dy) = (last.0 - first.0, last.1 - first.1);
    let long = dx.hypot(dy);
    if long < 1. {
        return vec![vec![first, last]];
    }
    let head = (s.width * w.max(h) * 4.5).min(long * 0.6);
    let barb = |turn: f32| {
        let angle = dy.atan2(dx) + turn;
        (last.0 - head * angle.cos(), last.1 - head * angle.sin())
    };
    vec![vec![first, last], vec![barb(0.5), last, barb(-0.5)]]
}

fn draw(pic: &mut RgbaImage, s: &Stroke) {
    let (w, h) = (pic.width() as f32, pic.height() as f32);
    let radius = (s.width * w.max(h) / 2.).max(0.5);
    let lines = lines(s, w, h);
    let all = || lines.iter().flatten();
    let edge = |v: f32, max: f32| v.clamp(0., max) as usize;
    let left = edge(all().map(|p| p.0).fold(f32::MAX, f32::min) - radius - 1., w);
    let top = edge(all().map(|p| p.1).fold(f32::MAX, f32::min) - radius - 1., h);
    let right = edge(all().map(|p| p.0).fold(0., f32::max) + radius + 2., w);
    let bottom = edge(all().map(|p| p.1).fold(0., f32::max) + radius + 2., h);
    if right <= left || bottom <= top {
        return;
    }
    // Сначала покрытие всей линии, потом краска: маркер на изгибах не темнеет.
    let wide = right - left;
    let mut cover = vec![0u8; wide * (bottom - top)];
    let mut segment = |a: (f32, f32), b: (f32, f32)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx * dx + dy * dy;
        let (x0, x1) = (edge(a.0.min(b.0) - radius - 1., w).max(left), edge(a.0.max(b.0) + radius + 2., w).min(right));
        let (y0, y1) = (edge(a.1.min(b.1) - radius - 1., h).max(top), edge(a.1.max(b.1) + radius + 2., h).min(bottom));
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f32 + 0.5 - a.0, y as f32 + 0.5 - a.1);
                let t = if len > 0. { ((px * dx + py * dy) / len).clamp(0., 1.) } else { 0. };
                let far = (px - t * dx).hypot(py - t * dy);
                let c = ((radius + 0.5 - far).clamp(0., 1.) * 255.) as u8;
                let cell = &mut cover[(y - top) * wide + x - left];
                *cell = (*cell).max(c);
            }
        }
    };
    for line in &lines {
        if let [only] = line[..] {
            segment(only, only);
        }
        line.windows(2).for_each(|p| segment(p[0], p[1]));
    }
    let ink = [(s.color >> 16) as u8, (s.color >> 8) as u8, s.color as u8].map(f32::from);
    let strong = alpha(s.tool);
    for (i, c) in cover.into_iter().enumerate().filter(|(_, c)| *c > 0) {
        let p = pic.get_pixel_mut((left + i % wide) as u32, (top + i / wide) as u32);
        let a = f32::from(c) / 255. * strong;
        (0..3).for_each(|k| p.0[k] = (f32::from(p.0[k]) * (1. - a) + ink[k] * a).round() as u8);
        p.0[3] = p.0[3].max((a * 255.) as u8);
    }
}

pub fn alpha(tool: Tool) -> f32 {
    if tool == Tool::Marker { 0.45 } else { 1. }
}

/// За что тянут рамку: стороны, к которым прилипла мышь. Ни одной — тянут всю рамку.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Grip {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

/// Рамка после сдвига мыши на `dx`, `dy`. `ratio` — ширина к высоте в долях снимка.
pub fn pull(r: Rect, grip: Grip, dx: f32, dy: f32, ratio: Option<f32>) -> Rect {
    if grip == Grip::default() {
        return Rect { x: (r.x + dx).clamp(0., 1. - r.w), y: (r.y + dy).clamp(0., 1. - r.h), ..r };
    }
    let (mut l, mut t, mut rt, mut b) = (r.x, r.y, r.x + r.w, r.y + r.h);
    if grip.left {
        l = (l + dx).clamp(0., rt - LEAST);
    }
    if grip.right {
        rt = (rt + dx).clamp(l + LEAST, 1.);
    }
    if grip.top {
        t = (t + dy).clamp(0., b - LEAST);
    }
    if grip.bottom {
        b = (b + dy).clamp(t + LEAST, 1.);
    }
    let Some(ratio) = ratio else { return Rect { x: l, y: t, w: rt - l, h: b - t } };
    let side = grip.left || grip.right;
    let (mut w, mut h) = if side { (rt - l, (rt - l) / ratio) } else { ((b - t) * ratio, b - t) };
    // Неподвижная сторона остаётся на месте, свободная ось растёт от середины.
    let (cx, cy) = (r.x + r.w / 2., r.y + r.h / 2.);
    let room = |low: bool, high: bool, start: f32, size: f32, middle: f32| match (low, high) {
        (true, _) => start + size,
        (_, true) => 1. - start,
        _ => 2. * middle.min(1. - middle),
    };
    let k = (room(grip.left, grip.right, r.x, r.w, cx) / w).min(room(grip.top, grip.bottom, r.y, r.h, cy) / h).min(1.);
    (w, h) = (w * k, h * k);
    let place = |low: bool, high: bool, start: f32, size: f32, middle: f32, new: f32| match (low, high) {
        (true, _) => start + size - new,
        (_, true) => start,
        _ => middle - new / 2.,
    };
    Rect { x: place(grip.left, grip.right, r.x, r.w, cx, w), y: place(grip.top, grip.bottom, r.y, r.h, cy, h), w, h }
}

/// Самая большая рамка нужных пропорций внутри прежней, по её середине.
pub fn shaped(r: Rect, ratio: f32) -> Rect {
    let w = r.w.min(r.h * ratio);
    let h = w / ratio;
    Rect { x: r.x + (r.w - w) / 2., y: r.y + (r.h - h) / 2., w, h }
}

/// Готовый файл: PNG, если в снимке есть прозрачность, иначе JPEG.
pub fn encode(pic: &DynamicImage) -> image::ImageResult<(Vec<u8>, &'static str)> {
    let mut out = std::io::Cursor::new(Vec::new());
    let clear = pic.color().has_alpha() && pic.to_rgba8().pixels().any(|p| p.0[3] < 255);
    if clear {
        pic.write_to(&mut out, image::ImageFormat::Png)?;
        return Ok((out.into_inner(), "png"));
    }
    let rgb = pic.to_rgb8();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92).encode_image(&rgb)?;
    Ok((out.into_inner(), "jpg"))
}

/// Уменьшенная копия для окна правки.
pub fn preview(pic: &DynamicImage, side: u32) -> DynamicImage {
    if pic.width().max(pic.height()) <= side { pic.clone() } else { pic.resize(side, side, imageops::FilterType::Triangle) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4
    }

    /// Белый снимок 40×20 с красной точкой в левом верхнем углу.
    fn pic() -> DynamicImage {
        let mut p = image::RgbImage::from_pixel(40, 20, image::Rgb([255; 3]));
        p.put_pixel(0, 0, image::Rgb([255, 0, 0]));
        p.into()
    }

    #[test]
    fn points_follow_the_picture_when_it_turns() {
        for turns in 0..4 {
            for flip in [false, true] {
                let e = Edit { turns, flip, ..Edit::default() };
                assert!(close(e.back(e.there((0.2, 0.7))), (0.2, 0.7)));
                let out = e.orient(&pic()).into_rgb8();
                // Где красная точка на картинке, там её и ждут.
                let (x, y) = e.there((0.5 / 40., 0.5 / 20.));
                let at = ((x * out.width() as f32) as u32, (y * out.height() as f32) as u32);
                assert_eq!(out.get_pixel(at.0, at.1).0, [255, 0, 0], "{turns} {flip}");
            }
        }
    }

    #[test]
    fn four_turns_bring_the_frame_back() {
        for flip in [false, true] {
            let start = Edit { flip, crop: Rect { x: 0.1, y: 0.2, w: 0.3, h: 0.4 }, ..Edit::default() };
            let mut e = start.clone();
            let corner = e.back((0.1, 0.2));
            e.turn();
            // Угол рамки стоит на том же месте снимка: левый верхний стал левым нижним.
            assert!(close(e.back((e.crop.x, e.crop.y + e.crop.h)), corner));
            (0..3).for_each(|_| e.turn());
            assert_eq!(e.turns, start.turns);
            assert!(close((e.crop.x, e.crop.y), (0.1, 0.2)) && close((e.crop.w, e.crop.h), (0.3, 0.4)));
        }
    }

    #[test]
    fn the_frame_stays_inside_and_keeps_its_shape() {
        let r = Rect { x: 0.2, y: 0.2, w: 0.4, h: 0.4 };
        assert_eq!(pull(r, Grip::default(), 9., -9., None), Rect { x: 0.6, y: 0., ..r });
        let corner = Grip { right: true, bottom: true, ..Grip::default() };
        let out = pull(r, corner, 9., 0., Some(2.));
        assert!((out.w / out.h - 2.).abs() < 1e-4 && out.x == 0.2 && out.x + out.w <= 1.0001);
        let thin = pull(r, Grip { left: true, ..Grip::default() }, 9., 0., None);
        assert!((thin.w - LEAST).abs() < 1e-4 && (thin.x + thin.w - 0.6).abs() < 1e-4);
        let square = shaped(WHOLE, 0.5);
        assert!(close((square.w, square.h), (0.5, 1.)) && close((square.x, square.y), (0.25, 0.)));
    }

    #[test]
    fn a_line_is_drawn_and_the_picture_is_cut() {
        let line = Stroke { tool: Tool::Pen, color: 0x0000ff, width: 0.1, points: vec![(0., 0.5), (1., 0.5)] };
        let e = Edit { strokes: vec![line], crop: Rect { x: 0.5, y: 0., w: 0.5, h: 1. }, ..Edit::default() };
        let out = e.apply(pic());
        assert_eq!((out.width(), out.height(), out.color().has_alpha()), (20, 20, false));
        let out = out.into_rgb8();
        assert_eq!((out.get_pixel(10, 10).0, out.get_pixel(10, 2).0), ([0, 0, 255], [255; 3]));
    }

    #[test]
    fn a_marker_does_not_get_darker_where_it_crosses_itself() {
        let zigzag = Stroke { tool: Tool::Marker, color: 0, width: 0.1, points: vec![(0.1, 0.5), (0.9, 0.5), (0.1, 0.5)] };
        let out = Edit { strokes: vec![zigzag], ..Edit::default() }.apply(pic()).into_rgb8();
        assert!((i32::from(out.get_pixel(20, 10).0[0]) - 140).abs() <= 2);
    }

    #[test]
    fn transparency_decides_the_format() {
        assert_eq!(encode(&pic()).unwrap().1, "jpg");
        assert_eq!(encode(&RgbaImage::from_pixel(4, 4, image::Rgba([1, 2, 3, 9])).into()).unwrap().1, "png");
    }
}
