#![windows_subsystem = "windows"]
// Первым: макрос `tf!` нужен всем модулям ниже.
#[macro_use]
mod lang;
mod accounts;
mod miniapp;
mod account;
mod me;
mod atomic;
mod audio;
mod badges;
mod bots;
mod calc;
mod apart;
mod call_log;
mod calls;
mod camera;
mod cards;
mod contact;
mod clipboard_image;
mod comments;
mod datadir;
mod desktop;
mod emoji;
mod errors;
mod export;
mod files;
mod find;
mod folders;
mod inline;
mod lookup;
mod extras;
mod rates;
mod reactions;
mod replies;
mod secret;
mod seen;
mod alerts;
mod chime;
mod ghost;
mod web;
mod whereami;
mod groups;
mod history_cache;
mod icons;
mod filters;
mod privacy;
mod translate;
mod kept;
mod manage;
mod migrated;
mod mtproxy;
mod markup;
mod days;
mod model;
mod msg_search;
mod news;
mod notify;
mod options;
mod appicon;
mod snapshot;
mod passcode;
mod outgoing;
mod phone;
mod photo;
mod poll;
mod safety;
mod schedule;
mod settings;
mod shared;
mod shell_link;
mod shortcuts;
mod retouch;
mod sticker;
mod stretch;
mod sticker_check;
mod sticker_fix;
mod sticker_lottie;
mod stories;
mod stream;
mod tg;
mod themes;
mod translators;
mod tray;
mod tunes;
mod tweaks;
mod taskbar;
mod theme;
mod todo;
mod ui;
mod update;
mod update_view;
mod vault;
mod version;
mod video;
mod voice;
mod vp9;

use gpui_kit::*;

/// Папка данных. Демо живёт во временной, чтобы не читать и не менять настоящие настройки и фильтры.
fn data_dir() -> std::path::PathBuf {
    if std::env::var_os("CIEL_DEMO").is_some() {
        return std::env::temp_dir().join("CielGram-demo-data");
    }
    static DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let appdata = std::env::var_os("APPDATA").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("."));
        // Тесты настоящую папку не переносят.
        if cfg!(test) { appdata.join("CielGram") } else { datadir::settle(&appdata) }
    })
    .clone()
}

/// Просили перезапуститься (например, после смены прокси).
pub static RESTART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Размер шрифта из настроек: от него считаются и буквы, и отступы.
/// Поля ввода и полосы прокрутки красит библиотека: её тема должна совпадать с нашей.
pub fn apply_look(cx: &mut App) {
    use gpui_kit::component::{Theme, ThemeMode};
    theme::system_is(matches!(cx.window_appearance(), WindowAppearance::Light | WindowAppearance::VibrantLight));
    let mode = if theme::light() { ThemeMode::Light } else { ThemeMode::Dark };
    Theme::change(mode, None, cx);
    apply_font(cx);
    if TOLD.load(std::sync::atomic::Ordering::Relaxed) {
        Theme::update(cx, |theme| theme.font_family = "Inter".into());
    }
}

/// Шрифт уже встроен.
static TOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn apply_font(cx: &mut App) {
    gpui_kit::component::Theme::global_mut(cx).font_size = px(settings::font_size());
}

/// Шрифт интерфейса — Inter (SIL OFL, лицензия рядом с файлами). Встроен в программу;
/// не загрузился — остаётся системный.
fn embed_font(cx: &mut App) {
    macro_rules! faces {
        ($($name:literal),*) => {
            vec![$(std::borrow::Cow::Borrowed(include_bytes!(concat!("../assets/fonts/Inter-", $name, ".ttf")).as_slice())),*]
        };
    }
    if cx.text_system().add_fonts(faces!("Regular", "Italic", "Medium", "SemiBold", "Bold", "BoldItalic")).is_ok() {
        TOLD.store(true, std::sync::atomic::Ordering::Relaxed);
        gpui_kit::component::Theme::update(cx, |theme| theme.font_family = "Inter".into());
    }
}

fn main() {
    // Ссылку `tg://` открывает уже работающая программа, вторая не нужна.
    let link = shell_link::link_in(std::env::args().skip(1));
    if let Some(link) = link {
        if !desktop::demo() && shell_link::hand_over(&link) {
            return;
        }
        shell_link::ask(link);
    }
    ui::launched();
    // «Что нового»: до того, как в папку данных что-то запишут.
    if std::env::var_os("CIEL_DEMO").is_none() {
        news::launched(&data_dir());
    } else if std::env::var_os("CIEL_DEMO_NEWS").is_some() {
        news::demo();
    }
    // Настройки нужны раньше сети: режим призрака должен действовать с первого запроса.
    settings::load(&data_dir());
    extras::load(&data_dir());
    themes::load(&data_dir(), &extras::get().theme);
    passcode::load();
    alerts::load(&data_dir());
    // Кэш картинок и видео зашифрован; всё, что лежит открытым (от прошлых сборок), стирается.
    // Демо берёт случайный ключ и чужое не трогает.
    if std::env::var_os("CIEL_DEMO").is_none() {
        vault::init(&data_dir());
        vault::sweep(&outgoing::temp_media());
        vault::sweep(&data_dir().join("avatars"));
        vault::sweep(&data_dir().join(accounts::PHOTO));
        history_cache::seal_old(&data_dir());
        kept::seal_old(&data_dir());
        // Аватарки и переписки других аккаунтов. Файлы входа в их папках не трогаем.
        for account in std::fs::read_dir(data_dir().join("accounts")).into_iter().flatten().flatten() {
            vault::sweep(&account.path().join("avatars"));
            vault::sweep(&account.path().join(accounts::PHOTO));
            history_cache::seal_old(&account.path());
            kept::seal_old(&account.path());
        }
    }
    vault::clear_opened();
    // Временная папка под прежним именем: в ней только кэш и открытые копии.
    if std::env::var_os("CIEL_DEMO").is_none() {
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join("cielgram-rs"));
    }
    // Кэш переписок. В демо только по просьбе и в своей временной папке.
    // Настоящим аккаунтам папку задаёт `ui::accounts::Shell`, у каждого свою.
    if std::env::var_os("CIEL_DEMO").is_some() && std::env::var_os("CIEL_DEMO_CACHE").is_some() {
        history_cache::init(std::env::temp_dir().join("CielGram-demo-cache"));
    }
    // CIEL_DEMO_LIGHT=1: светлая тема в демо, на диск не пишется.
    if std::env::var_os("CIEL_DEMO").is_some() && std::env::var_os("CIEL_DEMO_LIGHT").is_some() {
        extras::demo_light();
    }
    // CIEL_DEMO_LOOK=1: английский и голубой акцент в демо, на диск не пишется.
    if std::env::var_os("CIEL_DEMO").is_some() && std::env::var_os("CIEL_DEMO_LOOK").is_some() {
        settings::set_english(true);
        settings::set_accent(1);
        settings::set_font_size(18);
    }
    // CIEL_DEMO_THEME=файл: тема из файла в демо.
    if let Some(path) = std::env::var_os("CIEL_DEMO_THEME").filter(|_| std::env::var_os("CIEL_DEMO").is_some()) {
        let path = std::path::PathBuf::from(path);
        if let (Some(name), Ok(bytes)) = (path.file_name().and_then(|n| n.to_str()), std::fs::read(&path))
            && let Some(file) = themes::import(name, &bytes)
        {
            themes::activate(&file);
        }
    }
    let accounts = if std::env::var_os("CIEL_DEMO").is_some() {
        accounts::Accounts::demo()
    } else {
        accounts::Accounts::load(data_dir())
    };
    tray::start();
    // Без набора значков кнопки компонентов (например «вниз») выходят пустыми кружками.
    gpui_kit::application().with_assets(icons::Icons).run(move |cx| {
        gpui_kit::init(cx);
        apply_look(cx);
        apply_font(cx);
        cx.set_reduce_motion(!extras::option(|o| o.animations));
        embed_font(cx);
        ui::bind_keys(cx);
        // Демо-окна открываются на втором мониторе и не забирают фокус, чтобы не мешать.
        // CIEL_ASIDE=1 — то же самое для проверки обычного запуска на выдуманной папке данных.
        let aside = std::env::var_os("CIEL_DEMO").or_else(|| std::env::var_os("CIEL_ASIDE")).and_then(|_| {
            let main = cx.primary_display()?.id();
            cx.displays().into_iter().find(|d| d.id() != main)
        });
        // Запустила сама Windows: окно ждёт в трее. Без значка его было бы не открыть.
        let in_tray = std::env::args().any(|a| a == shell_link::AUTOSTART) && extras::option(|o| o.start_hidden && o.tray_icon);
        if aside.is_none() && !in_tray {
            cx.activate(true);
        }
        let bounds = match &aside {
            Some(screen) => {
                let area = screen.bounds();
                let want = size(px(1060.).min(area.size.width), px(720.).min(area.size.height));
                Bounds::centered_at(area.center(), want)
            }
            None => Bounds::centered(None, size(px(1100.), px(720.)), cx),
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id: aside.as_ref().map(|d| d.id()),
            // Уже этого карточки опросов, фото и кнопки ботов обрезаются по краю.
            window_min_size: Some(size(px(800.), px(480.))),
            focus: aside.is_none() && !in_tray,
            show: !in_tray,
            titlebar: Some(TitlebarOptions {
                title: Some("CielGram".into()),
                // Шапки Windows нет: вместо неё кнопки-«светофор», как в macOS.
                appears_transparent: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| ui::accounts::Shell::new(accounts, window, cx));
            let asked = view.downgrade();
            // Windows сменила вид, а мы следуем за ней.
            window
                .observe_window_appearance(|_, cx| {
                    apply_look(cx);
                    cx.refresh_windows();
                })
                .detach();
            // Окошки уведомлений — отдельные окна: без этого они держали бы программу после закрытия.
            let main_window = window.window_handle().window_id();
            cx.on_window_closed(move |cx, closed| {
                if closed == main_window {
                    cx.quit();
                }
            })
            .detach();
            window.on_window_should_close(cx, move |_, cx| {
                if settings::close_to_tray() {
                    tray::hide_main();
                    false
                } else if tg::unsent::count() == 0 {
                    true
                } else {
                    asked.update(cx, |view, cx| view.may_close(cx)).unwrap_or(true)
                }
            });
            view
        })
        .detach_and_log_err(cx);
    });
    tray::stop();
    tg::end_calls();
    // Открытые копии для других программ не переживают выход.
    vault::clear_opened();
    if RESTART.load(std::sync::atomic::Ordering::Relaxed) {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).spawn();
        }
    }
}
