//! Тема «Аврора» — Liquid Glass из CielMusic с её цветами: панели из прозрачного стекла над цветным фоном.
//!
//! Цвета перенесены из <https://github.com/ctyzc/CielMusic> (папка `themes` и `crates/imusic`), MIT:
//! Copyright (c) 2026 Rustify contributors, Copyright (c) 2026 imusic contributors.
//! Полный текст лицензии — `assets/themes/LICENSE-CielMusic.txt`.

use std::collections::HashMap;

use super::{Card, Theme, ink, mix};
use crate::theme as t;

/// Перед номером цвета в имени включённой темы: `glass:nord`.
pub const PREFIX: &str = "glass:";

pub struct Variant {
    pub id: &'static str,
    pub name: &'static str,
    pub accent: u32,
    top: u32,
    bottom: u32,
    /// Цвет свечения в углу и его сила.
    glow: (u32, f32),
    text: u32,
    muted: u32,
    faint: u32,
    ink: u32,
}

macro_rules! variant {
    ($id:literal, $name:literal, $top:literal $bottom:literal, $glow:literal $strength:literal, $accent:literal $text:literal $muted:literal $faint:literal $ink:literal) => {
        Variant { id: $id, name: $name, top: $top, bottom: $bottom, glow: ($glow, $strength), accent: $accent, text: $text, muted: $muted, faint: $faint, ink: $ink }
    };
}

/// Первый — собственные цвета Liquid Glass, остальные — цветовые темы CielMusic.
pub const VARIANTS: [Variant; 13] = [
    variant!("default", "Аврора", 0x211c38 0x090911, 0xc0adff 0.22, 0xc0adff 0xffffff 0xb9b7cb 0x9896af 0x1b1033),
    variant!("catppuccin-mocha", "Catppuccin Mocha", 0x181825 0x11111b, 0xcba6f7 0.2, 0xcba6f7 0xcdd6f4 0xa6adc8 0x7f849c 0x11111b),
    variant!("deep-sea", "Deep Sea", 0x062a3c 0x030f1a, 0x3cdcd2 0.2, 0x4fe0d0 0xe6fbff 0x9cc3cd 0x6d949f 0x04202c),
    variant!("dracula", "Dracula", 0x282a36 0x1b1c25, 0xbd93f9 0.2, 0xbd93f9 0xf8f8f2 0xb4b9d2 0x8088b0 0x1b1c25),
    variant!("ember", "Ember", 0x2b1512 0x120808, 0xff6e3c 0.3, 0xff9b6a 0xfff1ea 0xd1aea1 0x9c7b70 0x1d0d0a),
    variant!("everforest", "Everforest", 0x2d353b 0x232a2e, 0xa7c080 0.14, 0xa7c080 0xd3c6aa 0xa9b1a4 0x859289 0x232a2e),
    variant!("gruvbox", "Gruvbox", 0x282828 0x1d2021, 0xfe8019 0.16, 0xfabd2f 0xebdbb2 0xbdae93 0x928374 0x1d2021),
    variant!("nord", "Nord", 0x2e3440 0x242933, 0x88c0d0 0.16, 0x88c0d0 0xeceff4 0xb8c2d3 0x8b97ab 0x2e3440),
    variant!("rose-pine", "Rosé Pine", 0x1f1d2e 0x191724, 0xeb6f92 0.16, 0xebbcba 0xe0def4 0xa5a1bf 0x7c7894 0x191724),
    variant!("sakura", "Sakura", 0x3a1d33 0x180c18, 0xff96c3 0.26, 0xffa6c9 0xfff0f6 0xd6aec2 0xa07c90 0x2a1024),
    variant!("synthwave-84", "Synthwave '84", 0x262335 0x171520, 0xff7edb 0.22, 0xff7edb 0xffffff 0xb6b1d6 0x848bbd 0x171520),
    variant!("tokyo-night", "Tokyo Night", 0x1a1b26 0x13141c, 0x7aa2f7 0.2, 0x7aa2f7 0xc0caf5 0x9aa5ce 0x737aa2 0x13141c),
    variant!("true-black", "True Black", 0x000000 0x000000, 0x000000 0.0, 0xffffff 0xf4f4f4 0xa6a6a6 0x7d7d7d 0x000000),
];

/// Фон окна под стеклом.
#[derive(Clone, Copy, PartialEq)]
pub struct Paper {
    pub top: u32,
    pub bottom: u32,
    pub glow: u32,
    pub strength: f32,
}

impl Paper {
    /// Цвет фона в точке окна; `x` и `y` — доли ширины и высоты.
    pub fn at(&self, x: f32, y: f32) -> [u8; 3] {
        let base = mix(self.top, self.bottom, y);
        // Свечение из левого верхнего угла и послабее из правого нижнего.
        let along = 0.4 * x + 0.6 * y;
        let fade = |t: f32, reach: f32| (1. - t / reach).clamp(0., 1.);
        let lit = mix(base, self.glow, self.strength * fade(along, 0.65));
        let lit = mix(lit, self.glow, self.strength * 0.6 * fade(1. - along, 0.5));
        [(lit >> 16) as u8, (lit >> 8) as u8, lit as u8]
    }
}

pub fn variant(name: &str) -> Option<&'static Variant> {
    let id = name.strip_prefix(PREFIX)?;
    VARIANTS.iter().find(|v| v.id == id)
}

impl Variant {
    pub fn card(&self) -> Card {
        Card { paper: mix(self.top, self.glow.0, self.glow.1 / 2.), incoming: mix(self.top, 0xffffff, 0.12), outgoing: mix(self.top, self.accent, 0.4), accent: self.accent }
    }

    pub fn theme(&self) -> Theme {
        // Цвет и его плотность: через стекло виден фон.
        let mut glass: HashMap<u32, (u32, f32)> = HashMap::new();
        let mut colors: HashMap<u32, u32> = HashMap::new();
        let paper = self.top;
        let (white, accent) = (0xffffff, self.accent);
        let light = mix(paper, self.text, 0.6);
        let mut solid = |key: u32, color: u32| {
            colors.insert(key, color);
        };
        solid(t::BACKDROP, paper);
        solid(t::FG, self.text);
        solid(t::ACTIVE_FG, self.text);
        solid(t::MENU_TEXT, self.text);
        solid(t::OUT_TEXT, self.text);
        solid(t::SUB, self.muted);
        solid(t::ACTIVE_SUB, mix(self.muted, self.text, 0.5));
        solid(t::DIALOG_TEXT, self.muted);
        solid(t::OUT_SUB, light);
        solid(t::SHORTCUT, self.faint);
        solid(t::MENU_HINT, self.faint);
        solid(t::IN_DATE, self.faint);
        solid(t::ACCENT, accent);
        solid(t::ACCENT_CELL, accent);
        solid(t::ON_ACCENT, self.ink);
        solid(t::SWITCH_ON, if ink(accent) == white { accent } else { mix(accent, 0, 0.3) });
        solid(t::LINK_IN, accent);
        solid(t::LINK_OUT, mix(accent, white, 0.5));
        solid(t::READ_TICK, mix(accent, white, 0.4));
        solid(t::RED, 0xff6b6b);
        solid(t::DIALOG_NEUTRAL, mix(paper, white, 0.35));

        // Всё остальное — стекло: тонированный или белый слой поверх фона.
        let mut pane = |key: u32, tone: u32, alpha: f32| {
            glass.insert(key, (tone, alpha));
        };
        let frost = |k: f32| mix(paper, white, k);
        pane(t::PANEL, white, 0.06);
        pane(t::SEARCH_BG, white, 0.08);
        // Капсулы шапки лежат поверх ленты, а размытия под ними нет: почти плотные.
        pane(t::COMPOSE, frost(0.09), 0.9);
        pane(t::BORDER, white, 0.16);
        pane(t::SEPARATOR, white, 0.07);
        pane(t::DIALOG_OVER, white, 0.08);
        pane(t::DIALOG_ACTIVE, accent, 0.24);
        pane(t::SWITCH_OFF, white, 0.14);
        pane(t::IN_BG, frost(0.14), 0.72);
        pane(t::OUT_GRAPHITE, mix(paper, accent, 0.42), 0.82);
        pane(t::OUT_QUOTE, white, 0.12);
        pane(t::BADGE_MUTED, white, 0.2);
        pane(t::RING_SEEN, white, 0.2);
        pane(t::BOT_BUTTON, white, 0.14);
        pane(t::MENU_BG, frost(0.08), 0.96);
        pane(t::MENU_OVER, white, 0.1);
        pane(t::MENU_EDGE, white, 0.18);
        pane(t::MENU_LINE, white, 0.1);
        pane(t::DIALOG_BG, frost(0.09), 0.97);
        pane(t::DIALOG_CANCEL, white, 0.1);
        // Кому нужен сплошной цвет (мини-приложения), тому — как это выглядит на фоне.
        for (&key, &(tone, alpha)) in &glass {
            colors.insert(key, mix(paper, tone, alpha));
        }
        let (glow, strength) = self.glow;
        Theme { colors, glass, light: false, background: None, paper: Some(Paper { top: self.top, bottom: self.bottom, glow, strength }) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paper_glows_from_the_corners() {
        let p = VARIANTS[0].theme().paper.unwrap();
        let sum = |c: [u8; 3]| c.iter().map(|&v| u32::from(v)).sum::<u32>();
        assert!(sum(p.at(0., 0.)) > sum(p.at(0.5, 0.5)));
        assert!(sum(p.at(0.5, 0.2)) > sum(p.at(0.5, 0.8)), "сверху светлее");
    }

    #[test]
    fn every_glass_colour_keeps_text_readable() {
        for v in &VARIANTS {
            let theme = v.theme();
            let of = |key| theme.colors[&key];
            for (text, under) in [(t::FG, t::BACKDROP), (t::FG, t::IN_BG), (t::OUT_TEXT, t::OUT_GRAPHITE), (t::ON_ACCENT, t::ACCENT), (t::SUB, t::PANEL)] {
                assert!(super::super::contrast(of(text), of(under)) > 3., "{}: {text:06x} на {under:06x}", v.id);
            }
        }
    }
}
