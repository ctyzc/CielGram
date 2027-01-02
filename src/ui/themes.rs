//! Темы в «Кастомизации»: карточки готовых и загруженных из файла, цвет акцента.
//! Расставлено как в Telegram Desktop.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use super::touch::Touch as _;
use gpui_kit::{assets::IconName, prelude::FluentBuilder as _, *};

use super::{Cielgram, mac};
use crate::{
    extras::{self, Look, Tone, Wallpaper},
    lang::tr,
    settings,
    themes::{self, glass},
    theme::{self, c},
};

/// Готовые темы.
#[derive(Clone, Copy, PartialEq)]
enum Preset {
    Classic,
    Day,
    Tinted,
    Night,
    Black,
}

const PRESETS: [Preset; 5] = [Preset::Classic, Preset::Day, Preset::Tinted, Preset::Night, Preset::Black];

impl Preset {
    fn name(self) -> &'static str {
        match self {
            Self::Classic => tr("Классика", "Classic"),
            Self::Day => tr("День", "Day"),
            Self::Tinted => tr("Синяя", "Tinted"),
            Self::Night => tr("Ночь", "Night"),
            Self::Black => tr("Чёрная", "Black"),
        }
    }

    /// Цвета карточки: они не зависят от того, что включено сейчас.
    fn card(self) -> themes::Card {
        let (paper, incoming, outgoing, accent) = match self {
            Self::Classic => (0xcbe8d3, 0xffffff, 0xd3f2d0, 0x4f9148),
            Self::Day => (0xffffff, 0xededf0, 0xcfe3ff, 0x4d82bc),
            Self::Tinted => (0x0e1621, 0x202b36, 0x2b5278, 0x4d82bc),
            Self::Night => (0x111111, 0x222223, 0x3e3e3e, 0xe3e3e3),
            Self::Black => (0x000000, 0x181818, 0x222222, 0xe3e3e3),
        };
        themes::Card { paper, incoming, outgoing, accent }
    }

    /// Какая из готовых сейчас на экране.
    fn current() -> Self {
        let now = extras::get();
        if theme::light() {
            if settings::accent() == 2 && now.wallpaper == Wallpaper::Green { Self::Classic } else { Self::Day }
        } else {
            match now.tone {
                Tone::Navy => Self::Tinted,
                Tone::Black => Self::Black,
                Tone::Graphite => Self::Night,
            }
        }
    }

    fn apply(self) {
        let classic = Self::current() == Self::Classic;
        extras::change(|e| {
            e.theme.clear();
            // Зелёный фон принадлежит «Классике», вместе с ней и уходит.
            if classic && e.wallpaper == Wallpaper::Green {
                e.wallpaper = Wallpaper::Plain;
            }
            let (look, tone) = match self {
                Self::Classic => (Look::Light, e.tone),
                Self::Day => (Look::Light, e.tone),
                Self::Tinted => (Look::Dark, Tone::Navy),
                Self::Night => (Look::Dark, Tone::Graphite),
                Self::Black => (Look::Dark, Tone::Black),
            };
            (e.look, e.tone) = (look, tone);
            if self == Self::Classic {
                e.wallpaper = Wallpaper::Green;
            }
        });
        settings::set_accent(match self {
            Self::Classic => 2,
            Self::Day => 1,
            _ => 0,
        });
        settings::save();
        themes::activate("");
    }
}

/// Карточка темы: фон, два пузыря и отметка, под ней название.
fn tile(key: SharedString, name: String, colors: themes::Card, chosen: bool) -> Stateful<Div> {
    let bubble = |color: u32| div().w(px(38.)).h(px(13.)).rounded(px(4.)).bg(rgb(color));
    let ring = themes::ink(colors.paper);
    div()
        .id(key)
        .w(px(84.))
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        .gap_1()
        .cursor_pointer()
        .child(
            div()
                .w_full()
                .h(px(92.))
                .p(px(7.))
                .rounded(px(10.))
                .bg(rgb(colors.paper))
                .border_2()
                .border_color(c(if chosen { theme::link(false) } else { theme::BORDER }))
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(bubble(colors.incoming))
                .child(div().flex().justify_end().child(bubble(colors.outgoing)))
                .child(
                    div().flex_1().flex().items_end().justify_center().child(
                        div()
                            .size(px(18.))
                            .rounded_full()
                            .border_2()
                            .border_color(if chosen { Hsla::from(rgb(colors.accent)) } else { Hsla::from(rgb(ring)).opacity(0.45) })
                            .flex()
                            .items_center()
                            .justify_center()
                            .children(chosen.then(|| div().size(px(8.)).rounded_full().bg(rgb(colors.accent)))),
                    ),
                ),
        )
        .child(div().max_w_full().truncate().text_size(theme::text(theme::T_BODY)).text_color(c(if chosen { theme::link(false) } else { theme::SUB })).child(name))
}

fn swatch(key: (&'static str, usize), color: Hsla, chosen: bool) -> Stateful<Div> {
    div()
        .id(key)
        .size(px(24.))
        .flex_none()
        .rounded_full()
        .cursor_pointer()
        .bg(color)
        .border_2()
        .border_color(c(if chosen { theme::link(false) } else { theme::PANEL }))
        .ink(0x000000)
}

fn row(title: &str, body: impl IntoElement) -> AnyElement {
    div()
        .px_3()
        .py_2()
        .text_size(theme::text(theme::T_SETTING))
        .child(mac::spotted(title, div().child(title.to_string())))
        .child(div().mt_1().child(body))
        .into_any_element()
}

/// Фон окна под стеклом Liquid Glass: градиент и свечение в углах.
///
/// Заранее нарисованная маленькая картинка, растянутая на окно. Слоями градиентов это считалось
/// бы заново в каждом кадре для каждой точки: без видеокарты (виртуалка) процессор не успевал.
pub(super) fn paper() -> Option<Div> {
    let p = themes::paper().filter(|_| !theme::night())?;
    Some(div().absolute().top_0().left_0().size_full().child(img(painted(p)).size_full().object_fit(ObjectFit::Fill)))
}

/// Картинка фона; рисуется один раз на каждый набор цветов.
fn painted(p: glass::Paper) -> Arc<RenderImage> {
    static DRAWN: Mutex<Vec<(glass::Paper, Arc<RenderImage>)>> = Mutex::new(Vec::new());
    let mut drawn = DRAWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, picture)) = drawn.iter().find(|(of, _)| *of == p) {
        return picture.clone();
    }
    let pixels = image::RgbaImage::from_fn(PAPER.0, PAPER.1, |x, y| {
        let [r, g, b] = p.at((x as f32 + 0.5) / PAPER.0 as f32, (y as f32 + 0.5) / PAPER.1 as f32);
        // GPUI ждёт байты в порядке BGRA.
        image::Rgba([b, g, r, 255])
    });
    let picture = Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]));
    drawn.push((p, picture.clone()));
    picture
}

const PAPER: (u32, u32) = (256, 160);

/// Читает файл темы, не принимая слишком большой.
fn read_theme(path: &Path) -> Option<Vec<u8>> {
    // Файл из кэша переписки может быть зашифрован.
    let plain;
    let path = if crate::vault::is_sealed(path) {
        plain = crate::vault::plain_copy(path).ok()?;
        &plain
    } else {
        path
    };
    let size = std::fs::metadata(path).ok()?.len();
    (size <= themes::MAX_FILE).then(|| std::fs::read(path).ok())?
}

impl Cielgram {
    /// Перекрашивает всё окно после смены темы или акцента.
    pub(super) fn repaint(&mut self, cx: &mut Context<Self>) {
        crate::apply_look(cx);
        cx.refresh_windows();
        self.extras_changed(cx);
    }

    fn choose_theme(&mut self, file: &str, cx: &mut Context<Self>) {
        if !themes::activate(file) {
            self.toast(tr("Не удалось прочитать файл темы", "Could not read the theme file").into(), cx);
            return;
        }
        let background = themes::background().is_some();
        extras::change(|e| {
            e.theme = file.to_string();
            if background {
                e.wallpaper = Wallpaper::Plain;
            }
        });
        self.repaint(cx);
    }

    /// Сохраняет тему из файла у себя и включает её.
    pub(super) fn use_theme(&mut self, name: &str, bytes: &[u8], cx: &mut Context<Self>) {
        // Тема по ссылке приходит с одним названием, без расширения.
        let name = if themes::is_theme_file(name) {
            name.to_string()
        } else {
            format!("{name}.{}", if bytes.starts_with(b"PK") { "tdesktop-theme" } else { "tdesktop-palette" })
        };
        match themes::import(&name, bytes) {
            Some(file) => {
                self.choose_theme(&file, cx);
                let shown = file.rsplit_once('.').map_or(file.as_str(), |(stem, _)| stem);
                self.toast(tf!("Тема «{shown}» включена", "Theme “{shown}” applied"), cx);
            }
            None => self.toast(tr("Это не тема Telegram Desktop", "This is not a Telegram Desktop theme").into(), cx),
        }
    }

    pub(super) fn use_theme_file(&mut self, path: PathBuf, name: Option<String>, cx: &mut Context<Self>) {
        let name = name.filter(|n| themes::is_theme_file(n)).or_else(|| path.file_name().and_then(|n| n.to_str()).map(String::from));
        match (name, read_theme(&path)) {
            (Some(name), Some(bytes)) => self.use_theme(&name, &bytes, cx),
            _ => self.toast(tr("Не удалось прочитать файл темы", "Could not read the theme file").into(), cx),
        }
    }

    fn pick_theme(&mut self, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: true, directories: false, multiple: false, prompt: None };
        let asked = crate::desktop::pick(cx, options);
        cx.spawn(async move |this, cx| {
            let Some(path) = asked.await.and_then(|mut paths| paths.pop()) else { return };
            this.update(cx, |this, cx| this.use_theme_file(path, None, cx)).ok();
        })
        .detach();
    }

    /// Раздел «Темы».
    pub(super) fn theme_rows(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let custom = themes::current();
        let built_in = custom.is_empty().then(Preset::current);
        let glassy = glass::variant(&custom);
        let mut tiles: Vec<AnyElement> = PRESETS
            .into_iter()
            .map(|preset| {
                tile(preset.name().into(), preset.name().into(), preset.card(), built_in == Some(preset))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        preset.apply();
                        this.repaint(cx);
                    }))
                    .into_any_element()
            })
            .collect();
        let worn = glassy.unwrap_or(&glass::VARIANTS[0]);
        tiles.push(
            tile("glass".into(), "Ciel".into(), worn.card(), glassy.is_some())
                .on_click(cx.listener(|this, _, _, cx| {
                    let file = format!("{}{}", glass::PREFIX, glass::VARIANTS[0].id);
                    if glass::variant(&themes::current()).is_none() {
                        this.choose_theme(&file, cx);
                    }
                }))
                .into_any_element(),
        );
        tiles.extend(themes::list().into_iter().enumerate().map(|(i, saved)| {
            let chosen = saved.file == custom;
            let (file, gone) = (saved.file.clone(), saved.file.clone());
            let delete = div()
                .id(("theme-delete", i))
                .absolute()
                .top(px(4.))
                .right(px(4.))
                .size(px(18.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(hsla(0., 0., 0., 0.55))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    let file = gone.clone();
                    this.ask_do(
                        tr("Удалить эту тему?", "Delete this theme?").into(),
                        tr("Удалить", "Delete"),
                        move |this, _, cx| {
                            themes::remove(&file);
                            extras::change(|e| e.theme = themes::current());
                            this.repaint(cx);
                        },
                        cx,
                    );
                }))
                .child(mac::icon(IconName::Close, 11., 0xffffff));
            div()
                .relative()
                .child(tile(file.clone().into(), saved.name.clone(), saved.card, chosen).on_click(cx.listener(move |this, _, _, cx| this.choose_theme(&file, cx))))
                .child(delete)
                .into_any_element()
        }));
        let mut out = vec![div().px_3().py_2().child(mac::spotted(tr("Тема", "Theme"), div().flex().flex_wrap().gap_2().children(tiles))).into_any_element()];
        out.push(
            mac::row()
                .id("theme-load")
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| this.pick_theme(cx)))
                .child(mac::label(
                    tr("Загрузить тему из файла", "Load a theme from a file"),
                    tr("Темы Telegram Desktop: .tdesktop-theme и .tdesktop-palette", "Telegram Desktop themes: .tdesktop-theme and .tdesktop-palette"),
                ))
                .into_any_element(),
        );
        // Тема Ciel вся на стекле: выключать нечего.
        if glassy.is_none() {
            let glassy_panels = extras::glass();
            out.push(
                mac::row()
                    .id("liquid-glass")
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        extras::change(|e| e.glass = !glassy_panels);
                        this.repaint(cx);
                    }))
                    .child(mac::label("Liquid Glass", tr("Стеклянные панели, как в macOS. Работает с любой темой", "Glass panels, as in macOS. Works with any theme")))
                    .child(mac::switch(glassy_panels))
                    .into_any_element(),
            );
        }
        if custom.is_empty() {
            let follows = extras::get().look == Look::System;
            out.push(
                mac::row()
                    .id("theme-system")
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let light = theme::light();
                        extras::change(|e| e.look = if !follows { Look::System } else if light { Look::Light } else { Look::Dark });
                        this.repaint(cx);
                    }))
                    .child(mac::label(tr("Светлая и тёмная как в Windows", "Light and dark as in Windows"), ""))
                    .child(mac::switch(follows))
                    .into_any_element(),
            );
        }
        out
    }

    fn choose_accent(&mut self, accent: u8, cx: &mut Context<Self>) {
        settings::set_accent(accent);
        settings::save();
        self.repaint(cx);
    }

    /// Строки «Цвет акцента». У темы из файла цвета свои.
    pub(super) fn accent_rows(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let title = tr("Цвет акцента", "Accent colour");
        let current = themes::current();
        if let Some(worn) = glass::variant(&current) {
            let swatches = glass::VARIANTS.iter().enumerate().map(|(i, v)| {
                swatch(("glass-accent", i), rgb(v.accent).into(), v.id == worn.id)
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_theme(&format!("{}{}", glass::PREFIX, v.id), cx)))
            });
            let names = div().pt_1().text_size(theme::text(theme::T_BODY)).text_color(c(theme::SUB)).child(worn.name);
            return vec![row(title, div().child(div().flex().flex_wrap().gap_2().pt_1().children(swatches)).child(names))];
        }
        if themes::on() {
            return vec![row(title, div().text_size(theme::text(theme::T_BODY)).text_color(c(theme::SUB)).child(tr("Цвета задаёт тема из файла", "The theme from the file sets the colours")))];
        }
        let now = settings::accent();
        let system = now == theme::SYSTEM_ACCENT;
        let mut circles: Vec<AnyElement> = theme::ACCENTS
            .into_iter()
            .enumerate()
            .map(|(i, (color, ..))| swatch(("accent", i), c(color), usize::from(now) == i).on_click(cx.listener(move |this, _, _, cx| this.choose_accent(i as u8, cx))).into_any_element())
            .collect();
        // Кружок из точек, как в Telegram: открывает цвета на выбор.
        let dot = |color: u32| div().size(px(6.)).rounded_full().bg(rgb(color));
        let open = self.themes_open;
        circles.push(
            swatch(("accent-more", 0), c(theme::PANEL), now == theme::CUSTOM_ACCENT || open)
                .flex()
                .flex_wrap()
                .content_center()
                .justify_center()
                .gap(px(1.))
                .children([0x907abd, 0xd0443e, 0x3390ec, 0x4f9148].map(dot))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.themes_open = !this.themes_open;
                    cx.notify();
                }))
                .into_any_element(),
        );
        let mut body = div().child(div().flex().flex_wrap().gap_2().pt_1().children(circles));
        if open {
            let own = extras::accent_color();
            let hues = theme::HUES.into_iter().enumerate().map(|(i, color)| {
                swatch(("hue", i), rgb(color).into(), now == theme::CUSTOM_ACCENT && own == color).on_click(cx.listener(move |this, _, _, cx| {
                    extras::change(|e| e.accent_color = color);
                    this.choose_accent(theme::CUSTOM_ACCENT, cx);
                }))
            });
            body = body.child(div().flex().flex_wrap().gap_2().pt_2().children(hues));
        }
        vec![
            row(title, body),
            mac::row()
                .id("accent-system")
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    theme::read_system_accent();
                    this.choose_accent(if system { 0 } else { theme::SYSTEM_ACCENT }, cx);
                }))
                .child(mac::label(tr("Цвет акцента из Windows", "Accent colour from Windows"), ""))
                .child(mac::switch(system))
                .when(system, |d| d.child(div().size(px(14.)).rounded_full().bg(rgb(theme::system_accent()))))
                .into_any_element(),
        ]
    }
}
