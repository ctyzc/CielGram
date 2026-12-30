//! Снимок своего окна: из него вырезается сообщение для пункта меню «Снимок сообщения».

use image::{Rgba, RgbaImage};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::Xps::PrintWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetClientRect, GetForegroundWindow};

/// Рисовать и то, что выводит видеокарта; `PW_CLIENTONLY` вместе с `PW_RENDERFULLCONTENT`.
const WHOLE: u32 = 1 | 2;

/// Содержимое окна в точках экрана. `None`: Windows не дала.
pub fn window(hwnd: HWND) -> Option<RgbaImage> {
    unsafe {
        let mut area: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut area);
        let (w, h) = (area.right, area.bottom);
        if w <= 0 || h <= 0 {
            return None;
        }
        let screen = GetDC(std::ptr::null_mut());
        let dc = CreateCompatibleDC(screen);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        (info.bmiHeader.biWidth, info.bmiHeader.biHeight) = (w, -h);
        (info.bmiHeader.biPlanes, info.bmiHeader.biBitCount) = (1, 32);
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        let mut out = None;
        if !bitmap.is_null() && !bits.is_null() {
            let old = SelectObject(dc, bitmap);
            let read = || {
                GdiFlush();
                let bytes = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize);
                let pixels = bytes.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
                // Сплошной цвет: окно спрятано от захвата или видеокарта кадр не отдала.
                RgbaImage::from_raw(w as u32, h as u32, pixels).filter(|p| p.pixels().any(|x| x != p.get_pixel(0, 0)))
            };
            if PrintWindow(hwnd, dc, WHOLE) != 0 {
                out = read();
            }
            // Запасной путь — точки с экрана, пока окно впереди и его ничто не закрывает.
            if out.is_none() && GetForegroundWindow() == hwnd {
                let mut corner: POINT = std::mem::zeroed();
                ClientToScreen(hwnd, &mut corner);
                if BitBlt(dc, 0, 0, w, h, screen, corner.x, corner.y, SRCCOPY) != 0 {
                    out = read();
                }
            }
            SelectObject(dc, old);
            DeleteObject(bitmap);
        }
        DeleteDC(dc);
        ReleaseDC(std::ptr::null_mut(), screen);
        out
    }
}

/// Вырезает место `x, y, w, h` и убирает пустые поля по бокам, оставляя `margin`.
/// Фон узнаётся по левому верхнему углу; на обоях полей не найдётся, и строка останется целой.
pub fn crop(picture: &RgbaImage, x: u32, y: u32, w: u32, h: u32, margin: u32) -> Option<RgbaImage> {
    let (x, y) = (x.min(picture.width()), y.min(picture.height()));
    let (w, h) = (w.min(picture.width() - x), h.min(picture.height() - y));
    if w == 0 || h == 0 {
        return None;
    }
    let back = *picture.get_pixel(x, y);
    let same = |p: &Rgba<u8>| p.0.iter().zip(back.0).all(|(a, b)| a.abs_diff(b) <= 3);
    let empty = |col: u32| (y..y + h).all(|row| same(picture.get_pixel(col, row)));
    let left = (x..x + w).find(|c| !empty(*c))?;
    let right = (x..x + w).rev().find(|c| !empty(*c))?;
    let from = left.saturating_sub(margin).max(x);
    let to = (right + 1 + margin).min(x + w);
    Some(image::imageops::crop_imm(picture, from, y, to - from, h).to_image())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_sides_are_cut_and_the_margin_stays() {
        let mut p = RgbaImage::from_pixel(100, 20, Rgba([16, 16, 16, 255]));
        for x in 40..60 {
            p.put_pixel(x, 10, Rgba([200, 200, 200, 255]));
        }
        assert_eq!(crop(&p, 0, 5, 100, 10, 8).unwrap().dimensions(), (36, 10));
        assert!(crop(&p, 0, 0, 100, 5, 8).is_none());
        // Место за краем окна не роняет программу.
        assert!(crop(&p, 300, 300, 10, 10, 8).is_none());
        assert_eq!(crop(&p, 50, 5, 500, 500, 8).unwrap().dimensions(), (18, 15));
    }
}
