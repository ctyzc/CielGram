//! Значок программы: один серый рисунок, раскрашенный в выбранные цвета, — в окне, на панели задач,
//! в трее, на экранах входа и на ярлыках.
//!
//! Чтобы заменить рисунок: положить новый серым (круг #c8c8c8, знак #0a0a0a, все размеры) в
//! `assets/icon-gray.ico`, новые значки трея — в `assets/tray`, и пересобрать значок файла:
//! `cargo test write_icon -- --ignored`.

use std::sync::atomic::{AtomicIsize, Ordering};

use image::{ImageEncoder, RgbaImage};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetSystemMetrics, ICON_BIG, ICON_SMALL, SM_CXICON, SM_CXSMICON, SendMessageW, WM_SETICON};

pub struct Look {
    pub ru: &'static str,
    pub en: &'static str,
    /// Круг сверху вниз.
    body: (u32, u32),
    /// Знак от левого нижнего края к носу самолётика.
    ink: (u32, u32),
}

const fn look(ru: &'static str, en: &'static str, body: (u32, u32), ink: (u32, u32)) -> Look {
    Look { ru, en, body, ink }
}

/// Те же палитры, что в CielMusic. Первая — обычная: ей нарисован значок самого файла.
pub const LOOKS: [Look; 12] = [
    look("Ciel", "Ciel", (0xd2d2d6, 0xa9a9ae), (0x0c0c0d, 0x0c0c0d)),
    look("Тёмная", "Dark", (0x343436, 0x141416), (0xf4f2ff, 0xff8f6b)),
    look("Графит", "Graphite", (0x4c4c4e, 0x2a2a2c), (0xffffff, 0xb9b9bd)),
    look("Серебро", "Silver", (0xa3a3a8, 0x77777c), (0xffffff, 0xffffff)),
    look("Полночь", "Midnight", (0x15123f, 0x07051a), (0x8c86ff, 0xb43fd0)),
    look("Классика", "Classic", (0x1b1b1b, 0x121212), (0xffffff, 0x1ed760)),
    look("Небо", "Sky", (0x58b4ff, 0x1f5fd6), (0xffffff, 0xd3f1ff)),
    look("Рассвет", "Dawn", (0xff9a76, 0xa3459f), (0xfff6ee, 0xffe08a)),
    look("Пламя", "Ember", (0x2a1410, 0x0d0606), (0xffc24d, 0xff3d1f)),
    look("Сияние", "Aurora", (0x0d3b45, 0x0a1230), (0xd9fff2, 0xa88bff)),
    look("Багрянец", "Crimson", (0x240a10, 0x0a0406), (0xff3b52, 0xffd9dc)),
    look("Айвори", "Ivory", (0xf7f1e6, 0xd9cdb9), (0x1d1a18, 0xb4472f)),
];

/// Серый рисунок: свой на каждый размер.
const GRAY: &[u8] = include_bytes!("../assets/icon-gray.ico");

/// Цвет значка, видный на фоне яркостью `back` (0–255). Круг, а если он сливается
/// с фоном — самый яркий цвет знака.
pub fn color(look: usize, back: f32) -> u32 {
    let Look { body, ink, .. } = &LOOKS[look.min(LOOKS.len() - 1)];
    let channels = |color: u32| [16, 8, 0].map(|at| ((color >> at) & 0xff) as f32);
    let far = |color: &u32| {
        let [r, g, b] = channels(*color);
        (0.299 * r + 0.587 * g + 0.114 * b - back).abs() >= 70.
    };
    let chroma = |color: &u32| {
        let [r, g, b] = channels(*color);
        (r.max(g).max(b) - r.min(g).min(b)) as u32
    };
    [body.0, body.1].into_iter().find(far).or_else(|| [ink.0, ink.1].into_iter().filter(far).max_by_key(chroma)).unwrap_or(body.0)
}

pub fn chosen() -> usize {
    usize::from(crate::extras::tweak(|t| t.icon_look)).min(LOOKS.len() - 1)
}

/// Раскрашивает серый круг и чёрный знак. Цветное (красный кружок) не трогает.
pub fn paint(picture: &mut RgbaImage, look: usize) {
    let Some(Look { body, ink, .. }) = LOOKS.get(look) else { return };
    let mix = |(from, to): (u32, u32), at: f32, i: usize| {
        let part = |color: u32| ((color >> (16 - 8 * i)) & 0xff) as f32;
        part(from) + (part(to) - part(from)) * at.clamp(0., 1.)
    };
    let (w, h) = (picture.width() as f32, picture.height() as f32);
    for (x, y, p) in picture.enumerate_pixels_mut() {
        let [r, g, b, _] = p.0;
        if r.max(g).max(b) - r.min(g).min(b) > 24 {
            continue;
        }
        let (u, v) = ((x as f32 + 0.5) / w, (y as f32 + 0.5) / h);
        let (down, along) = (((u - 0.2) * 0.6 + v) / 1.36, u - v + 0.5);
        // От чёрного знака к серому кругу: сглаженные края остаются гладкими.
        let t = (u32::from(g).clamp(10, 200) - 10) as f32 / 190.;
        for i in 0..3 {
            let (ink, body) = (mix(*ink, along, i), mix(*body, down, i));
            p.0[i] = (ink + (body - ink) * t).round() as u8;
        }
    }
}

/// Картинки из файла `.ico` (все в PNG): сторона и данные, от меньшей к большей.
fn entries(ico: &'static [u8]) -> impl Iterator<Item = (u32, &'static [u8])> {
    let int = move |at: usize, len: usize| ico[at..at + len].iter().rev().fold(0usize, |n, b| n << 8 | usize::from(*b));
    (0..int(4, 2)).map(move |n| {
        let entry = 6 + n * 16;
        let from = int(entry + 12, 4);
        // 256 в байт не помещается и записано нулём.
        ((u32::from(ico[entry]) + 255) % 256 + 1, &ico[from..from + int(entry + 8, 4)])
    })
}

fn painted(png: &[u8], look: usize) -> Option<RgbaImage> {
    let mut picture = image::load_from_memory(png).ok()?.into_rgba8();
    paint(&mut picture, look);
    Some(picture)
}

/// Рисунок `look` со стороной `side`.
pub fn picture(look: usize, side: u32) -> Option<RgbaImage> {
    let (size, png) = entries(GRAY).find(|e| e.0 >= side).or_else(|| entries(GRAY).last())?;
    let picture = painted(png, look)?;
    Some(if size == side { picture } else { image::imageops::resize(&picture, side, side, image::imageops::FilterType::Lanczos3) })
}

/// Он же в PNG, для показа в окне.
pub fn png(picture: &RgbaImage) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out).write_image(picture, picture.width(), picture.height(), image::ExtendedColorType::Rgba8).ok()?;
    Some(out)
}

/// Файл `.ico` со всеми размерами в цветах `look`: для ярлыков.
pub fn ico(look: usize) -> Option<Vec<u8>> {
    let pictures = entries(GRAY).map(|(size, gray)| Some((size, png(&painted(gray, look)?)?))).collect::<Option<Vec<_>>>()?;
    let mut out = [0u16, 1, pictures.len() as u16].iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<_>>();
    let mut at = out.len() + 16 * pictures.len();
    for (size, data) in &pictures {
        out.extend_from_slice(&[(size % 256) as u8, (size % 256) as u8, 0, 0, 1, 0, 32, 0]);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(at as u32).to_le_bytes());
        at += data.len();
    }
    pictures.iter().for_each(|(_, data)| out.extend_from_slice(data));
    Some(out)
}

/// Ставит выбранный значок главному окну и ярлыкам. Обычный — тот, что зашит в программу.
pub fn apply() {
    static NOW: [AtomicIsize; 2] = [const { AtomicIsize::new(0) }; 2];
    let look = chosen();
    crate::shortcuts::dress(look);
    let Some(window) = crate::tray::own_window() else { return };
    for (at, (kind, metric)) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)].into_iter().enumerate() {
        let icon = if look == 0 {
            std::ptr::null_mut()
        } else {
            let side = unsafe { GetSystemMetrics(metric) }.max(16) as u32;
            let Some(icon) = picture(look, side).and_then(|p| unsafe { crate::tray::icon_of(&p) }) else { continue };
            icon
        };
        // Прежний значок окну больше не нужен только после замены.
        unsafe {
            SendMessageW(window as HWND, WM_SETICON, kind as usize, icon as isize);
            let old = NOW[at].swap(icon as isize, Ordering::SeqCst);
            if old != 0 {
                DestroyIcon(old as _);
            }
        }
    }
    crate::tray::redraw();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_grey_drawing_is_repainted() {
        let mut p = RgbaImage::new(3, 1);
        p.put_pixel(0, 0, image::Rgba([200, 200, 200, 255]));
        p.put_pixel(1, 0, image::Rgba([10, 10, 10, 128]));
        p.put_pixel(2, 0, image::Rgba([250, 60, 60, 255]));
        // «Серебро»: знак белый.
        paint(&mut p, 3);
        assert_ne!(p.get_pixel(0, 0).0, [200, 200, 200, 255]);
        assert_eq!(p.get_pixel(1, 0).0, [255, 255, 255, 128]);
        assert_eq!(p.get_pixel(2, 0).0, [250, 60, 60, 255]);
    }

    #[test]
    fn the_colour_of_a_look_stands_out_on_both_themes() {
        // Обычный: серебро круга на тёмном и его тёмный край на светлом.
        assert_eq!((color(0, 17.), color(0, 255.)), (0xd2d2d6, 0xa9a9ae));
        // «Тёмная» и «Классика»: круг не виден на тёмном, берётся цвет знака.
        assert_eq!((color(1, 17.), color(5, 17.)), (0xff8f6b, 0x1ed760));
        assert_eq!(color(6, 17.), 0x58b4ff);
        for look in 0..LOOKS.len() {
            for back in [17., 255.] {
                let c = color(look, back);
                let y = 0.299 * ((c >> 16) & 0xff) as f32 + 0.587 * ((c >> 8) & 0xff) as f32 + 0.114 * (c & 0xff) as f32;
                assert!((y - back).abs() >= 70., "{look} на {back}: {c:06x}");
            }
        }
    }

    #[test]
    fn every_look_has_every_size() {
        let sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256];
        assert_eq!(entries(GRAY).map(|e| e.0).collect::<Vec<_>>(), sizes);
        for look in 0..LOOKS.len() {
            assert_eq!(picture(look, 18).unwrap().dimensions(), (18, 18));
            let file: &'static [u8] = ico(look).unwrap().leak();
            for (size, data) in entries(file) {
                assert_eq!(image::load_from_memory(data).unwrap().into_rgba8(), picture(look, size).unwrap());
            }
        }
    }

    /// Значок файла и установщика — обычные цвета того же рисунка.
    #[test]
    fn the_file_icon_is_the_usual_look() {
        for (size, data) in entries(include_bytes!("../assets/icon.ico")) {
            assert_eq!(image::load_from_memory(data).unwrap().into_rgba8(), picture(0, size).unwrap(), "{size}: cargo test write_icon -- --ignored");
        }
    }

    #[test]
    #[ignore = "пишет assets/icon.ico"]
    fn write_icon() {
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icon.ico"), ico(0).unwrap()).unwrap();
    }
}
