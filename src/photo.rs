//! Фото в ленте: картинка заранее ужимается ровно под свой размер на экране.
//! Без этого видеокарта уменьшает снимок в несколько раз на лету, и он выходит мыльным и рваным.

use std::{path::PathBuf, sync::Arc};

use gpui_kit::*;
use image::{DynamicImage, ImageDecoder as _, ImageReader, Limits, imageops::FilterType};

/// Больше этого по стороне не разбираем: картинку прислал чужой человек.
const MAX_SIDE: u32 = 12_000;
const MAX_ALLOC: u64 = 256 << 20;

/// Что ужать и до какого размера в настоящих пикселях экрана. Нули: целиком, как есть.
#[derive(Clone, Hash, PartialEq, Eq)]
pub struct Key {
    path: PathBuf,
    w: u32,
    h: u32,
    /// Повороты по четверти против часовой стрелки.
    turn: u8,
    /// Размыта и присыпана точками: спойлер. Пустой путь — картинки ещё нет.
    veil: bool,
}

struct Fitted;

impl Asset for Fitted {
    type Source = Key;
    type Output = Option<Arc<RenderImage>>;

    fn load(key: Key, _: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        async move { render(&key) }
    }
}

/// Размер фото в пузыре. `framed`: рядом есть текст или шапка, узким пузырь не делаем.
pub fn frame(w: i32, h: i32, framed: bool) -> (f32, f32) {
    let (w, h) = if w > 0 && h > 0 { (w as f32, h as f32) } else { (320., 240.) };
    let k = (MAX_W / w).min(MAX_H / h).min(1.0);
    let min_w = if framed { 220. } else { 120. };
    ((w * k).clamp(min_w, MAX_W), (h * k).clamp(80., MAX_H))
}

const MAX_W: f32 = 400.;
const MAX_H: f32 = 420.;

/// Картинка файла, заполняющая рамку `w`×`h` (в логических пикселях).
pub fn source(path: PathBuf, w: f32, h: f32) -> ImageSource {
    ImageSource::Custom(Arc::new(move |window, cx| {
        let scale = window.scale_factor();
        let key = Key { path: path.clone(), w: (w * scale).round() as u32, h: (h * scale).round() as u32, turn: 0, veil: false };
        window.use_asset::<Fitted>(&key, cx)?.map(Ok)
    }))
}

/// То же, но закрытое спойлером: видны только пятна цвета.
pub fn veiled(path: Option<PathBuf>, w: f32, h: f32) -> ImageSource {
    let key = Key { path: path.unwrap_or_default(), w: w.round() as u32, h: h.round() as u32, turn: 0, veil: true };
    ImageSource::Custom(Arc::new(move |window, cx| window.use_asset::<Fitted>(&key, cx)?.map(Ok)))
}

/// Картинка целиком из файла кэша или пользователя. Вместо `img(путь)`: тот не читает зашифрованное.
pub fn file(path: impl Into<PathBuf>) -> ImageSource {
    let key = Key::full(path.into());
    ImageSource::Custom(Arc::new(move |window, cx| window.use_asset::<Fitted>(&key, cx)?.map(Ok)))
}

impl Key {
    pub fn full(path: PathBuf) -> Self {
        Self { path, w: 0, h: 0, turn: 0, veil: false }
    }

    pub fn fitted(path: PathBuf, w: f32, h: f32) -> Self {
        Self { path, w: (w.round() as u32).max(1), h: (h.round() as u32).max(1), turn: 0, veil: false }
    }

    pub fn turned(mut self, turn: u8) -> Self {
        self.turn = turn % 4;
        self
    }
}

/// Картинка целиком, в своём размере. `None`: ещё читается или не читается.
pub fn load_full(path: &std::path::Path, window: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
    load_fitted(&Key::full(path.to_path_buf()), window, cx)
}

pub fn load_fitted(key: &Key, window: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
    window.use_asset::<Fitted>(key, cx)?
}

/// Забывает разобранную картинку, чтобы она не занимала память.
pub fn release(key: &Key, window: &mut Window, cx: &mut App) {
    // use_asset тут нельзя: он работает только во время рисования, а отпускают по клавише или щелчку.
    if let Some(Some(image)) = cx.fetch_asset::<Fitted>(key) {
        cx.drop_image(image, Some(window));
    }
    cx.remove_asset::<Fitted>(key);
}

/// Пятна от снимка в полтора десятка точек и россыпь искр поверх: разглядеть ничего нельзя.
fn veil(pic: Option<DynamicImage>, w: u32, h: u32) -> DynamicImage {
    let (w, h) = (w.clamp(1, 1000), h.clamp(1, 1000));
    let mut out = match pic {
        Some(pic) => {
            let small = fit(pic, w, h).resize_exact(14, (14 * h / w).clamp(2, 40), FilterType::Triangle).blur(1.2);
            small.resize_exact(w, h, FilterType::CatmullRom).into_rgba8()
        }
        None => image::RgbaImage::from_pixel(w, h, image::Rgba([58, 58, 62, 255])),
    };
    out.pixels_mut().for_each(|p| (0..3).for_each(|i| p.0[i] = (u32::from(p.0[i]) * 3 / 4) as u8));
    let mut seed = 0x9e37_79b9u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for _ in 0..w * h / 70 {
        let (x, y, light) = (next() % w, next() % h, 60 + next() % 150);
        let p = out.get_pixel_mut(x, y);
        (0..3).for_each(|i| p.0[i] = (u32::from(p.0[i]) + (255 - u32::from(p.0[i])) * light / 255) as u8);
    }
    out.into()
}

fn render(key: &Key) -> Option<Arc<RenderImage>> {
    if key.veil {
        let mut out = veil(decode(&key.path), key.w, key.h).into_rgba8();
        out.pixels_mut().for_each(|p| p.0.swap(0, 2));
        return Some(Arc::new(RenderImage::new([image::Frame::new(out)])));
    }
    let pic = decode(&key.path)?;
    let pic = if key.w == 0 { pic } else { fit(pic, key.w, key.h) };
    let pic = match key.turn {
        1 => pic.rotate270(),
        2 => pic.rotate180(),
        3 => pic.rotate90(),
        _ => pic,
    };
    let mut out = pic.into_rgba8();
    // GPUI ждёт порядок BGRA.
    out.pixels_mut().for_each(|p| p.0.swap(0, 2));
    Some(Arc::new(RenderImage::new([image::Frame::new(out)])))
}

pub fn decode(path: &std::path::Path) -> Option<DynamicImage> {
    // Формат определяем по содержимому: расширение у присланного файла может врать.
    let file = std::io::BufReader::new(crate::vault::open(path).ok()?);
    let mut reader = ImageReader::new(file).with_guessed_format().ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let turn = decoder.orientation().ok();
    let mut pic = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(turn) = turn {
        pic.apply_orientation(turn);
    }
    Some(pic)
}

/// Ширина и высота, как снимок увидят: с учётом поворота из камеры. Читается только начало файла.
pub fn dimensions(path: &std::path::Path) -> Option<(u32, u32)> {
    let file = std::io::BufReader::new(crate::vault::open(path).ok()?);
    let mut decoder = ImageReader::new(file).with_guessed_format().ok()?.into_decoder().ok()?;
    let sideways = decoder.orientation().is_ok_and(|o| o.to_exif() >= 5);
    let (w, h) = decoder.dimensions();
    Some(if sideways { (h, w) } else { (w, h) })
}

/// Обрезает по центру до пропорций рамки и уменьшает. Увеличивать незачем: это сделает видеокарта.
fn fit(pic: DynamicImage, w: u32, h: u32) -> DynamicImage {
    let (w, h) = (w.max(1), h.max(1));
    let (sw, sh) = (pic.width(), pic.height());
    let (cw, ch) = if u64::from(sw) * u64::from(h) > u64::from(sh) * u64::from(w) {
        ((u64::from(sh) * u64::from(w) / u64::from(h)).max(1) as u32, sh)
    } else {
        (sw, (u64::from(sw) * u64::from(h) / u64::from(w)).max(1) as u32)
    };
    let cut = pic.crop_imm((sw - cw) / 2, (sh - ch) / 2, cw, ch);
    if cw <= w {
        return cut;
    }
    cut.resize_exact(w, h, FilterType::Lanczos3)
}

#[cfg(test)]
mod tests {
    use super::{fit, veil, DynamicImage};

    #[test]
    fn a_veil_hides_the_details() {
        // Чёрно-белая клетка в четыре точки под спойлером превращается в ровное серое.
        let pic = image::RgbImage::from_fn(400, 300, |x, y| image::Rgb([if (x / 4 + y / 4) % 2 == 0 { 0 } else { 255 }; 3]));
        let out = veil(Some(pic.into()), 400, 300).into_rgba8();
        assert_eq!(out.dimensions(), (400, 300));
        let mut values: Vec<u8> = out.pixels().map(|p| p.0[0]).collect();
        values.sort_unstable();
        assert!(values[values.len() * 9 / 10] - values[values.len() / 10] < 40);
        assert_eq!(veil(None, 0, 0).width(), 1);
    }

    #[test]
    fn fit_crops_to_the_box_and_never_upscales() {
        let pic = DynamicImage::new_rgb8(1280, 960);
        let out = fit(pic.clone(), 500, 500);
        assert_eq!((out.width(), out.height()), (500, 500));
        let out = fit(pic.clone(), 500, 375);
        assert_eq!((out.width(), out.height()), (500, 375));
        let out = fit(DynamicImage::new_rgb8(100, 80), 400, 400);
        assert_eq!((out.width(), out.height()), (80, 80));
    }
}
