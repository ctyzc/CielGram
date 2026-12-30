//! Картинки видеозвонка: последний кадр каждого лица и перевод кадров в тот вид, что нужен
//! библиотеке (I420) и окну (BGRA).

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

/// Чья картинка.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    /// Своя камера.
    Near,
    /// Собеседник; в групповом звонке их много, и каждого библиотека зовёт своим номером потока.
    Far(i64),
}

/// Кадр в BGRA без отступов между строками.
#[derive(Clone, PartialEq)]
pub struct Picture {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

/// Кадры, которых окно ещё не видело. Окно забирает их само, когда ему удобно: через событие
/// на каждый кадр очередь забивалась бы, пока окно занято или свёрнуто.
#[derive(Default)]
pub struct Faces(Mutex<HashMap<Face, Picture>>);

impl std::fmt::Debug for Faces {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Faces")
    }
}

/// Кадры не делают один вид звонка отличным от другого.
impl PartialEq for Faces {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Faces {
    fn all(&self) -> MutexGuard<'_, HashMap<Face, Picture>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Прошлый кадр ещё не забрали: новый можно и не готовить.
    pub fn waiting(&self, face: Face) -> bool {
        self.all().contains_key(&face)
    }

    pub fn put(&self, face: Face, picture: Picture) {
        self.all().insert(face, picture);
    }

    pub fn take(&self, face: Face) -> Option<Picture> {
        self.all().remove(&face)
    }
}

/// Себя человек привык видеть как в зеркале. `w` — ширина кадра.
pub fn mirrored(bgra: &[u8], w: u32) -> Vec<u8> {
    bgra.chunks_exact(w as usize * 4).flat_map(|row| row.chunks_exact(4).rev().flatten().copied()).collect()
}

/// BGRA в I420 (BT.601): в таком виде кадр ждёт библиотека.
pub fn to_i420(w: u32, h: u32, bgra: &[u8]) -> Vec<u8> {
    let (w, h) = (w as usize, h as usize);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let mut out = Vec::with_capacity(w * h + 2 * cw * ch);
    out.extend(bgra[..w * h * 4].chunks_exact(4).map(|p| (((66 * i32::from(p[2]) + 129 * i32::from(p[1]) + 25 * i32::from(p[0]) + 128) >> 8) + 16) as u8));
    // Цвет берётся с одной точки из четырёх: на глаз разницы нет, а считать вчетверо меньше.
    let color = |out: &mut Vec<u8>, r: i32, g: i32, b: i32| {
        for row in bgra.chunks_exact(w * 4).step_by(2).take(ch) {
            out.extend(row.chunks_exact(4).step_by(2).map(|p| (((r * i32::from(p[2]) + g * i32::from(p[1]) + b * i32::from(p[0]) + 128) >> 8) + 128) as u8));
        }
    };
    color(&mut out, -38, -74, 112);
    color(&mut out, 112, -94, -18);
    out
}

/// I420 в BGRA. `turns` — сколько раз повернуть на четверть по часовой стрелке: телефоны шлют
/// кадр как снял датчик и отдельно говорят, как его держали. `None` — кадр обрезан.
pub fn from_i420(w: u32, h: u32, data: &[u8], turns: u8) -> Option<Picture> {
    let (w, h) = (w as usize, h as usize);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    if w == 0 || h == 0 || data.len() < w * h + 2 * cw * ch {
        return None;
    }
    let (luma, rest) = data.split_at(w * h);
    let (us, vs) = rest.split_at(cw * ch);
    let mut out = vec![255u8; w * h * 4];
    let (wide, high) = if turns % 2 == 1 { (h, w) } else { (w, h) };
    for y in 0..h {
        let (line, us, vs) = (&luma[y * w..][..w], &us[y / 2 * cw..][..cw], &vs[y / 2 * cw..][..cw]);
        // Где в готовом кадре стоит первая точка строки и куда идти к следующей.
        let (start, step) = match turns % 4 {
            0 => (y * w, 1),
            1 => (h - 1 - y, wide as isize),
            2 => ((h - 1 - y) * w + w - 1, -1),
            _ => ((w - 1) * wide + y, -(wide as isize)),
        };
        let mut at = start as isize;
        for x in 0..w {
            let l = 298 * (i32::from(line[x]) - 16) + 128;
            let (u, v) = (i32::from(us[x / 2]) - 128, i32::from(vs[x / 2]) - 128);
            let p = &mut out[at as usize * 4..][..3];
            p[0] = ((l + 516 * u) >> 8).clamp(0, 255) as u8;
            p[1] = ((l - 100 * u - 208 * v) >> 8).clamp(0, 255) as u8;
            p[2] = ((l + 409 * v) >> 8).clamp(0, 255) as u8;
            at += step;
        }
    }
    Some(Picture { w: wide as u32, h: high as u32, data: out })
}

#[cfg(test)]
mod tests {
    use super::{Face, Faces, Picture, from_i420, to_i420};

    /// Четыре цветных угла 4 на 2 точки каждый.
    fn corners() -> Picture {
        let (w, h) = (8u32, 4u32);
        let data = (0..h)
            .flat_map(|y| (0..w).flat_map(move |x| match (x < 4, y < 2) {
                (true, true) => [0u8, 0, 255, 255],
                (false, true) => [0, 255, 0, 255],
                (true, false) => [255, 0, 0, 255],
                (false, false) => [255, 255, 255, 255],
            }))
            .collect();
        Picture { w, h, data }
    }

    fn near(p: &Picture, x: u32, y: u32, bgr: [u8; 3]) -> bool {
        let at = ((y * p.w + x) * 4) as usize;
        p.data[at..at + 3].iter().zip(bgr).all(|(a, b)| a.abs_diff(b) < 6)
    }

    #[test]
    fn colours_survive_the_way_there_and_back() {
        let p = corners();
        let back = from_i420(p.w, p.h, &to_i420(p.w, p.h, &p.data), 0).unwrap();
        assert_eq!((back.w, back.h), (8, 4));
        assert!(near(&back, 1, 0, [0, 0, 255]) && near(&back, 6, 1, [0, 255, 0]) && near(&back, 0, 3, [255, 0, 0]) && near(&back, 7, 3, [255, 255, 255]));
    }

    #[test]
    fn a_phone_held_upright_is_shown_upright() {
        let p = corners();
        let raw = to_i420(p.w, p.h, &p.data);
        // Четверть по часовой: левый верхний угол уезжает в правый верхний.
        let once = from_i420(p.w, p.h, &raw, 1).unwrap();
        assert_eq!((once.w, once.h), (4, 8));
        assert!(near(&once, 3, 0, [0, 0, 255]) && near(&once, 3, 7, [0, 255, 0]) && near(&once, 0, 0, [255, 0, 0]));
        let half = from_i420(p.w, p.h, &raw, 2).unwrap();
        assert!(near(&half, 7, 3, [0, 0, 255]) && near(&half, 0, 0, [255, 255, 255]));
        let thrice = from_i420(p.w, p.h, &raw, 3).unwrap();
        assert!(near(&thrice, 0, 7, [0, 0, 255]) && near(&thrice, 0, 0, [0, 255, 0]));
    }

    #[test]
    fn odd_sizes_and_short_frames_do_not_break() {
        let data = [10, 20, 30, 255].repeat(15);
        let raw = to_i420(5, 3, &data);
        assert_eq!(raw.len(), 15 + 2 * 6);
        assert!(from_i420(5, 3, &raw, 1).is_some());
        assert!(from_i420(5, 3, &raw[..20], 0).is_none() && from_i420(0, 0, &[], 0).is_none());
    }

    #[test]
    fn the_window_gets_each_frame_once() {
        let faces = Faces::default();
        faces.put(Face::Far(0), corners());
        assert!(faces.waiting(Face::Far(0)) && !faces.waiting(Face::Near));
        assert!(faces.take(Face::Far(0)).is_some() && faces.take(Face::Far(0)).is_none());
    }
}
