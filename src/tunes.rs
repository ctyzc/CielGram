//! Свои звуки уведомлений: считаются на месте из синусов и шума, поэтому в программе нет
//! ни одного чужого файла. Модуль не зависит от остальной программы.

use std::f32::consts::TAU;

pub const RATE: u32 = 44_100;

/// Звук из набора: под `id` он записан в настройках.
pub struct Tune {
    pub id: &'static str,
    pub ru: &'static str,
    pub en: &'static str,
    draw: fn(&mut Take),
}

pub const ALL: [Tune; 16] = [
    Tune { id: "drop", ru: "Капля", en: "Drop", draw: drop },
    Tune { id: "bubbles", ru: "Пузырьки", en: "Bubbles", draw: bubbles },
    Tune { id: "crystal", ru: "Хрусталь", en: "Crystal", draw: crystal },
    Tune { id: "doorbell", ru: "Колокольчик", en: "Doorbell", draw: doorbell },
    Tune { id: "beacon", ru: "Маяк", en: "Beacon", draw: beacon },
    Tune { id: "echo", ru: "Эхолот", en: "Echo sounder", draw: echo },
    Tune { id: "wood", ru: "Деревяшки", en: "Woodblocks", draw: wood },
    Tune { id: "harp", ru: "Арфа", en: "Harp", draw: harp },
    Tune { id: "triumph", ru: "Победа", en: "Triumph", draw: triumph },
    Tune { id: "dots", ru: "Точки-тире", en: "Dots and dashes", draw: dots },
    Tune { id: "click", ru: "Щелчок", en: "Click", draw: click },
    Tune { id: "breeze", ru: "Дуновение", en: "Breeze", draw: breeze },
    Tune { id: "thud", ru: "Бас", en: "Low note", draw: thud },
    Tune { id: "spring", ru: "Пружина", en: "Spring", draw: spring },
    Tune { id: "croak", ru: "Квак", en: "Croak", draw: croak },
    Tune { id: "cricket", ru: "Сверчок", en: "Cricket", draw: cricket },
];

pub fn find(id: &str) -> Option<&'static Tune> {
    ALL.iter().find(|t| t.id == id)
}

impl Tune {
    /// Моно, `RATE` отсчётов в секунду, самый громкий отсчёт — 0,8.
    pub fn samples(&self) -> Vec<f32> {
        let mut take = Take(Vec::new());
        (self.draw)(&mut take);
        let mut out = take.0;
        let peak = out.iter().fold(0f32, |m, s| m.max(s.abs()));
        if peak > 0. {
            out.iter_mut().for_each(|s| *s *= 0.8 / peak);
        }
        // Обрыв на ненулевом отсчёте щёлкает.
        let tail = (RATE as usize / 100).min(out.len());
        let len = out.len();
        for i in 0..tail {
            out[len - 1 - i] *= i as f32 / tail as f32;
        }
        out
    }
}

/// Дорожка, на которую складываются голоса.
struct Take(Vec<f32>);

impl Take {
    /// Добавляет голос с `from` секунды длиной `long`; `wave` получает время от начала голоса.
    fn add(&mut self, from: f32, long: f32, mut wave: impl FnMut(f32) -> f32) {
        let start = (from * RATE as f32) as usize;
        let count = (long * RATE as f32) as usize;
        if self.0.len() < start + count {
            self.0.resize(start + count, 0.);
        }
        for i in 0..count {
            let t = i as f32 / RATE as f32;
            // Мягкий вход и выход.
            let edge = (t / 0.003).min((long - t) / 0.008).clamp(0., 1.);
            self.0[start + i] += wave(t) * edge;
        }
    }

    /// Удар по чему-то звонкому: обертоны (кратность, сила), каждый выше гаснет быстрее.
    fn strike(&mut self, from: f32, long: f32, pitch: f32, loud: f32, fade: f32, parts: &[(f32, f32)]) {
        self.add(from, long, |t| parts.iter().map(|&(k, a)| a * (TAU * pitch * k * t).sin() * (-t * fade * k.sqrt()).exp()).sum::<f32>() * loud);
    }

    /// Синус, высота которого скользит от `a` к `b`.
    fn glide(&mut self, from: f32, long: f32, a: f32, b: f32, loud: f32, fade: f32) {
        let mut phase = 0.;
        self.add(from, long, |t| {
            phase += TAU * a * (b / a).powf(t / long) / RATE as f32;
            phase.sin() * loud * (-t * fade).exp()
        });
    }
}

/// Белый шум, одинаковый при каждом запуске.
fn noise() -> impl FnMut() -> f32 {
    let mut seed = 0x2545_f491u32;
    move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32 * 2. - 1.
    }
}

const BELL: [(f32, f32); 4] = [(1., 1.), (2.76, 0.5), (5.4, 0.25), (8.9, 0.1)];
const BAR: [(f32, f32); 3] = [(1., 1.), (3.9, 0.3), (9.2, 0.08)];
const STRING: [(f32, f32); 5] = [(1., 1.), (2., 0.45), (3., 0.25), (4., 0.12), (5., 0.06)];

fn drop(t: &mut Take) {
    t.glide(0., 0.09, 420., 700., 0.6, 8.);
    t.glide(0.07, 0.22, 700., 1900., 1., 16.);
}

fn bubbles(t: &mut Take) {
    for (i, (at, pitch)) in [(0., 320.), (0.09, 440.), (0.17, 610.)].into_iter().enumerate() {
        t.glide(at, 0.1, pitch, pitch * 2.4, 0.6 + i as f32 * 0.2, 22.);
    }
}

fn crystal(t: &mut Take) {
    t.strike(0., 1.3, 1568., 1., 3.5, &BELL);
    t.strike(0.01, 1.3, 1575., 0.5, 3.5, &BELL);
}

fn doorbell(t: &mut Take) {
    t.strike(0., 0.9, 659.3, 1., 4., &STRING);
    t.strike(0.28, 1.1, 523.3, 1., 3.5, &STRING);
}

fn beacon(t: &mut Take) {
    t.strike(0., 1.2, 1318.5, 1., 4., &[(1., 1.), (2., 0.15)]);
}

fn echo(t: &mut Take) {
    for (i, loud) in [1., 0.4, 0.16, 0.06].into_iter().enumerate() {
        t.strike(i as f32 * 0.24, 0.45, 932., loud, 9., &[(1., 1.), (1.5, 0.2)]);
    }
}

fn wood(t: &mut Take) {
    t.strike(0., 0.25, 587.3, 1., 22., &BAR);
    t.strike(0.11, 0.35, 880., 0.9, 18., &BAR);
}

fn harp(t: &mut Take) {
    for (i, pitch) in [523.3, 659.3, 784., 1046.5, 1318.5].into_iter().enumerate() {
        t.strike(i as f32 * 0.065, 0.8, pitch, 0.7, 5., &STRING);
    }
}

fn triumph(t: &mut Take) {
    const BRASS: [(f32, f32); 5] = [(1., 1.), (2., 0.7), (3., 0.5), (4., 0.3), (5., 0.2)];
    t.strike(0., 0.14, 392., 0.7, 3., &BRASS);
    t.strike(0.13, 0.14, 523.3, 0.8, 3., &BRASS);
    for pitch in [523.3, 659.3, 784.] {
        t.strike(0.26, 0.8, pitch, 0.4, 2.5, &BRASS);
    }
}

fn dots(t: &mut Take) {
    for (at, long) in [(0., 0.05), (0.1, 0.05), (0.2, 0.16)] {
        t.add(at, long, |x| (TAU * 760. * x).sin());
    }
}

fn click(t: &mut Take) {
    let mut hiss = noise();
    t.add(0., 0.03, |x| hiss() * (-x * 420.).exp() * 0.7);
    t.strike(0., 0.09, 1900., 1., 70., &[(1., 1.), (1.6, 0.4)]);
}

fn breeze(t: &mut Take) {
    let mut hiss = noise();
    let (mut low, mut band) = (0., 0.);
    let long = 0.7;
    // Полосовой фильтр, полоса которого ползёт вверх.
    t.add(0., long, |x| {
        let f = 2. * (TAU / 2. * (500. + 2600. * x / long) / RATE as f32).sin();
        low += f * band;
        let high = hiss() - low - 0.25 * band;
        band += f * high;
        band * (x / long * TAU / 2.).sin().powi(2)
    });
}

fn thud(t: &mut Take) {
    t.strike(0., 0.55, 98., 1., 6., &[(1., 1.), (2., 0.6), (3., 0.35), (4., 0.15)]);
    t.glide(0., 0.08, 260., 90., 0.6, 30.);
}

fn spring(t: &mut Take) {
    let mut phase = 0.;
    t.add(0., 0.6, |x| {
        let pitch = 300. + 180. * x + 120. * (TAU * 14. * x).sin() * (-x * 3.).exp();
        phase += TAU * pitch / RATE as f32;
        (phase.sin() + 0.3 * (2. * phase).sin()) * (-x * 4.5).exp()
    });
}

fn croak(t: &mut Take) {
    for (at, long, pitch) in [(0., 0.13, 190.), (0.17, 0.2, 170.)] {
        t.add(at, long, |x| {
            // Горловой треск — это тон, который часто прерывается.
            let pulse = (TAU * 38. * x).sin().max(0.);
            (1..8).map(|k| (TAU * pitch * k as f32 * x).sin() / k as f32 * if k > 2 && k < 6 { 2. } else { 1. }).sum::<f32>() * pulse
        });
    }
}

fn cricket(t: &mut Take) {
    for chirp in [0., 0.22] {
        for i in 0..4 {
            t.add(chirp + i as f32 * 0.028, 0.02, |x| (TAU * 4300. * x).sin() * (TAU / 2. * x / 0.02).sin());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tune_is_short_audible_and_has_its_own_name() {
        let mut seen = std::collections::HashSet::new();
        for tune in &ALL {
            let s = tune.samples();
            assert!(!s.is_empty() && s.len() < RATE as usize * 2, "{}", tune.id);
            assert!(s.iter().all(|x| x.is_finite() && x.abs() <= 0.801) && s.iter().any(|x| x.abs() > 0.5), "{}", tune.id);
            assert!(seen.insert(tune.id) && seen.insert(tune.en) && seen.insert(tune.ru), "{}", tune.id);
        }
        assert!(find("drop").is_some() && find("glass").is_none());
    }
}
