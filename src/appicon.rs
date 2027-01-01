//! Значок программы на панели задач, в Alt+Tab и в трее: тот же рисунок в других цветах.
//! Значок самого файла в Проводнике зашит в программу и не меняется.

use std::sync::atomic::{AtomicIsize, Ordering};

use image::RgbaImage;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetSystemMetrics, ICON_BIG, ICON_SMALL, SM_CXICON, SM_CXSMICON, SendMessageW, WM_SETICON};

/// Название, круг и надпись. Первый — рисунок как есть.
pub const LOOKS: [(&str, &str, u32, u32); 8] = [
    ("Обычный", "Default", 0xc8c8c8, 0x0a0a0a),
    ("Тёмный", "Dark", 0x1c1c1e, 0xf2f2f2),
    ("Синий", "Blue", 0x2a8bf2, 0xffffff),
    ("Зелёный", "Green", 0x34a853, 0xffffff),
    ("Фиолетовый", "Violet", 0x8b5cf6, 0xffffff),
    ("Розовый", "Pink", 0xf0629a, 0xffffff),
    ("Оранжевый", "Orange", 0xf28c28, 0x1a1208),
    ("Красный", "Red", 0xd93a3a, 0xffffff),
];

pub const PICTURE: &[u8] = include_bytes!("../assets/icon.png");

pub fn chosen() -> usize {
    usize::from(crate::extras::tweak(|t| t.app_icon)).min(LOOKS.len() - 1)
}

/// Перекрашивает серый круг и чёрную надпись. Цветное (красный кружок) не трогает.
pub fn paint(picture: &mut RgbaImage, look: usize) {
    if look == 0 {
        return;
    }
    let Some((.., disc, ink)) = LOOKS.get(look) else { return };
    let part = |color: u32, i: usize| (color >> (16 - 8 * i)) & 0xff;
    for p in picture.pixels_mut() {
        let [r, g, b, _] = p.0;
        if r.max(g).max(b) - r.min(g).min(b) > 24 {
            continue;
        }
        // От чёрной надписи к серому кругу: сглаженные края остаются гладкими.
        let t = u32::from(g).clamp(10, 200) - 10;
        for i in 0..3 {
            p.0[i] = ((part(*ink, i) * (190 - t) + part(*disc, i) * t) / 190) as u8;
        }
    }
}

/// Рисунок `look` со стороной `side`.
pub fn picture(look: usize, side: u32) -> Option<RgbaImage> {
    let mut picture = image::load_from_memory(PICTURE).ok()?.into_rgba8();
    paint(&mut picture, look);
    Some(image::imageops::resize(&picture, side, side, image::imageops::FilterType::Lanczos3))
}

/// Ставит выбранный значок главному окну. Обычный — тот, что зашит в программу.
pub fn apply() {
    static NOW: [AtomicIsize; 2] = [const { AtomicIsize::new(0) }; 2];
    let Some(window) = crate::tray::own_window() else { return };
    let look = chosen();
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
        let before = p.clone();
        paint(&mut p, 0);
        assert_eq!(p, before);
        paint(&mut p, 2);
        assert_eq!(p.get_pixel(0, 0).0, [0x2a, 0x8b, 0xf2, 255]);
        assert_eq!(p.get_pixel(1, 0).0, [255, 255, 255, 128]);
        assert_eq!(p.get_pixel(2, 0).0, [250, 60, 60, 255]);
    }

    #[test]
    fn every_look_has_a_picture() {
        for look in 0..LOOKS.len() {
            assert_eq!(picture(look, 32).unwrap().dimensions(), (32, 32));
        }
    }
}
