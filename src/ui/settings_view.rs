//! Настройки, как в macOS: разделы в боковой панели, карточки с переключателями справа.

use super::touch::Touch as _;
use gpui_kit::{assets::IconName, prelude::FluentBuilder as _, *};

use super::{Cielgram, account, mac, motion};
use crate::{
    alerts::Whose,
    lang::tr,
    notify::Scope,
    privacy, settings,
    theme::{self, c},
};

/// Плитки значков серые, как в macOS.
const TILE: u32 = 0x8e8e93;

/// Разделы настроек: значок, цвет плитки, названия.
pub(super) const SECTIONS: [(IconName, u32, &str, &str); 9] = [
    (IconName::Settings, TILE, "Основные", "General"),
    (IconName::Bell, TILE, "Уведомления", "Notifications"),
    (IconName::Lock, TILE, "Конфиденциальность", "Privacy"),
    (IconName::HardDrive, TILE, "Данные и память", "Data and Storage"),
    (IconName::Globe, TILE, "Прокси", "Proxy"),
    (IconName::Sparkles, TILE, "CielGram", "CielGram"),
    (IconName::Brush, TILE, "Кастомизация", "Customisation"),
    (IconName::MessageCircle, TILE, "Чаты", "Chats"),
    (IconName::Folder, TILE, "Папки", "Folders"),
];

/// Порядок разделов на экране: номера в `SECTIONS` постоянные.
const ORDER: [usize; SECTIONS.len()] = [0, 1, 2, 7, 8, 3, 4, 5, 6];


/// Подстраница раздела. Открытые лежат стопкой: «назад» возвращает на предыдущую.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Sub {
    Ghost,
    Scope(Scope),
    /// Уведомления одного чата или темы.
    Own(Whose),
    Reactions,
    /// Выбор звука; `None` — звук реакций.
    Tone(Option<Whose>),
    PickException(Scope),
    Popup,
    /// Звук уведомлений этого компьютера.
    Chime,
    Filters,
    Shadow,
    MessageMenu,
    Field,
    Quick,
    Marks,
    /// Что скачивается само.
    Auto(super::options::Kind),
    Cache,
    Reaction,
    /// Правка папки и выбор чатов в неё (`true`) или мимо неё.
    Folder,
    FolderChats(bool),
    History,
    AccountDays,
    Sites,
    Password,
    /// Код-пароль.
    Lock,
}

impl Cielgram {
    pub(super) fn open_sub(&mut self, sub: Sub, cx: &mut Context<Self>) {
        self.settings_sub.push(sub);
        // Прокрутка у подстраниц общая: новая открывается сверху.
        self.settings_scroll[1].set_offset(Point::default());
        self.sub_opened(sub);
        cx.notify();
    }

    /// Подстраница прямо из чата: «назад» закрывает настройки.
    pub(super) fn jump_to_sub(&mut self, section: usize, sub: Sub, cx: &mut Context<Self>) {
        self.settings_open = true;
        self.settings_section = section;
        self.settings_jumped = true;
        self.account.page = None;
        self.me.open = false;
        self.settings_sub.clear();
        self.open_sub(sub, cx);
    }

    /// Шаг назад. `false` — открыт сам раздел.
    pub(super) fn close_sub(&mut self, cx: &mut Context<Self>) -> bool {
        if self.settings_sub.pop().is_none() {
            return false;
        }
        self.settings_scroll[1].set_offset(Point::default());
        if self.settings_sub.is_empty() && std::mem::take(&mut self.settings_jumped) {
            self.settings_open = false;
        }
        cx.notify();
        true
    }

    /// Esc на подстранице возвращает на шаг назад.
    pub(super) fn sub_escape(&mut self, cx: &mut Context<Self>) -> bool {
        let used = self.settings_open && !self.settings_sub.is_empty();
        if used {
            self.close_sub(cx);
        }
        used
    }

    fn sub_page(&mut self, sub: Sub, cx: &mut Context<Self>) -> (String, Vec<AnyElement>) {
        match sub {
            Sub::Ghost => (tr("Режим призрака", "Ghost mode").into(), self.ghost_page(cx)),
            Sub::Filters => (tr("Фильтры сообщений", "Message filters").into(), self.filters_page(cx)),
            Sub::Shadow => (tr("Скрытые люди", "Hidden people").into(), self.shadow_page(cx)),
            Sub::MessageMenu | Sub::Field | Sub::Quick | Sub::Marks => self.tweaks_page(sub, cx),
            Sub::Auto(kind) => self.auto_page(kind, cx),
            Sub::Cache => (tr("Кэш вложений", "Media cache").into(), self.cache_page(cx)),
            Sub::Reaction => (tr("Быстрая реакция", "Quick reaction").into(), self.reaction_page(cx)),
            Sub::Folder | Sub::FolderChats(_) => self.folder_page(sub, cx),
            Sub::History | Sub::AccountDays | Sub::Sites | Sub::Password | Sub::Lock => self.safety_page(sub, cx),
            _ => self.alerts_page(sub, cx),
        }
    }

    /// Список разделов вместо списка чатов.
    pub(super) fn settings_sidebar(&mut self, room: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let input = self.finder.input.clone();
        let query = input.read(cx).value().to_string();
        let search = self.search_pill(&input, tr("Поиск настроек", "Search settings"), room, window, cx).mt(px(4.)).mb(px(4.));
        let list = if query.trim().is_empty() {
            self.section_list(cx)
        } else {
            div().id("settings-found").pt_1().children(self.setting_rows(&query, cx))
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(search)
            .child(
                list.flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col(),
            )
            // Список кончается над номером сборки и нижней панелью: под ней строки просвечивали и читались кашей.
            .child(super::fresh::build_label().pt(px(6.)).mb(px(70.)))
    }

    /// Свой профиль, аккаунты и разделы.
    fn section_list(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let me = self.me_row(cx);
        let rows = ORDER.into_iter().map(|i| (i, &SECTIONS[i])).map(|(i, (icon, tile, ru, en))| {
            let on = self.settings_section == i && !self.me.open;
            let ink = if on { theme::ON_ACCENT } else { theme::FG };
            // Цветной акцент красит плитку значка; на выбранной (светлой) строке — сам значок.
            let (tile_bg, tile_ink) = match (theme::tinted(), on) {
                (_, true) if theme::light() => (*tile, 0xffffff),
                (true, false) => (theme::ACCENT, theme::ON_ACCENT),
                (true, true) => (theme::ON_ACCENT, theme::ACCENT),
                (false, false) => (*tile, 0xffffff),
                (false, true) => (theme::OUT_FG, 0xffffff),
            };
            div()
                .id(("section", i))
                .mx(px(12.))
                .px(px(12.))
                .h(px(theme::SETTING_ROW))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(12.))
                .text_size(theme::text(theme::T_SETTING))
                .rounded_full()
                .cursor_pointer()
                .text_color(c(ink))
                .when(on, |d| d.bg(c(theme::ACCENT)).font_weight(FontWeight::MEDIUM))
                .when(!on, |d| d.wash(c(theme::DIALOG_OVER)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.settings_section = i;
                    this.settings_sub.clear();
                    this.settings_jumped = false;
                    this.account.page = None;
                    this.me.open = false;
                    this.spot = None;
                    this.settings_scroll[0].set_offset(Point::default());
                    cx.notify();
                }))
                .child(
                    div()
                        .size(px(24.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .bg(c(tile_bg))
                        .child(mac::icon(*icon, 16., tile_ink)),
                )
                .child(div().flex_1().min_w_0().truncate().child(tr(ru, en)))
                .child(mac::icon(IconName::ChevronRight, 15., if on { theme::ON_ACCENT } else { theme::SUB }))
        }).collect::<Vec<_>>();
        div()
            .id("settings-sections")
            .pt_2()
            .children(me)
            .child(self.account_profile(cx))
            // Разделы отделены от аккаунтов промежутком, как в macOS.
            .child(div().h(px(20.)).flex_none())
            .children(rows)
    }

    /// Правая часть: кнопка назад, заголовок и карточки раздела.
    pub(super) fn settings_pane(&mut self, cx: &mut Context<Self>) -> Div {
        if self.me.open {
            return self.me_pane(cx);
        }
        let section = self.settings_section.min(SECTIONS.len() - 1);
        if let Some(sub) = self.settings_sub.last().copied() {
            let page = self.settings_scroll[1].clone();
            let (title, content) = mac::looking(self.spot.clone(), &page, || self.sub_page(sub, cx));
            return div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .child(mac::page_header(
                    &title,
                    mac::back_button("sub-back").on_click(cx.listener(|this, _, _, cx| {
                        this.close_sub(cx);
                    })),
                ))
                .child(motion::slide_in(mac::settings_page("sub-page", content, &page), ElementId::Name(format!("sub-{sub:?}").into())));
        }
        if section == account::SECTION {
            if let Some(page) = self.account.page {
                return self.account_pane(page, cx);
            }
        }
        let (.., ru, en) = SECTIONS[section];
        let page = self.settings_scroll[0].clone();
        let content = mac::looking(self.spot.clone(), &page, || self.settings_cards(section, cx));
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(mac::page_header(
                tr(ru, en),
                mac::back_button("settings-close")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings_open = false;
                        cx.notify();
                    })),
            ))
            // Как в macOS: переход внутри настроек мгновенный.
            .child(mac::settings_page("settings-page", content, &page))
    }

    /// До входа главного окна нет: те же карточки всех разделов в окне поверх.
    pub(super) fn settings_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut all = Vec::new();
        for i in ORDER {
            let (.., ru, en) = SECTIONS[i];
            all.push(mac::section_title(tr(ru, en)).into_any_element());
            all.extend(self.settings_cards(i, cx));
        }
        let header = div()
            .flex()
            .justify_between()
            .items_center()
            .pb_2()
            .child(div().text_lg().child(tr("Настройки", "Settings")))
            .child(mac::close_button("settings-close").on_click(cx.listener(|this, _, _, cx| {
                this.settings_open = false;
                cx.notify();
            })));
        let panel = div()
            .w(px(480.))
            .p_4()
            .flex()
            .flex_col()
            .rounded(px(theme::R_PANEL))
            .bg(c(theme::BACKDROP))
            .border_1()
            .border_color(c(theme::BORDER))
            .min_h_0()
            .child(header)
            .child(div().id("settings-card").min_h_0().overflow_y_scroll().flex().flex_col().gap_2().children(all));
        deferred(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(hsla(0., 0., 0., 0.55))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                    this.settings_open = false;
                    cx.notify();
                }))
                .child(div().max_h_full().min_h_0().flex().flex_col().py_2().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(panel)),
        )
        .with_priority(20)
        .into_any_element()
    }

    /// Строка с переключателем.
    pub(super) fn toggle_row(&self, key: &'static str, label: &str, hint: &str, on: bool, set: fn(bool), cx: &mut Context<Self>) -> AnyElement {
        mac::row()
            .id(key)
            .cursor_pointer()
            .on_click(cx.listener(move |_, _, _, cx| {
                set(!on);
                settings::save();
                cx.notify();
            }))
            .child(mac::label(label, hint))
            .child(mac::switch(on))
            .into_any_element()
    }

    fn settings_cards(&mut self, section: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        match section {
            0 => {
                let mut list = self.window_cards(cx);
                list.extend([
                mac::card(vec![
                    self.toggle_row("set-stories", tr("Истории", "Stories"), tr("Ряд над списком чатов и кольца вокруг аватаров", "A row above the chat list and rings around avatars"), settings::stories(), settings::set_stories, cx),
                ])
                .into_any_element(),
                mac::section_title(tr("Язык интерфейса", "Interface language")).into_any_element(),
                self.interface_language(cx),
                mac::note(tr("Часть надписей сменится после перезапуска.", "Some labels change after a restart.")).into_any_element(),
                mac::section_title(tr("Переводить на", "Translate into")).into_any_element(),
                self.language_setting(cx),
                mac::section_title(tr("Обновления", "Updates")).into_any_element(),
                mac::card(vec![
                    self.toggle_row("set-updates", tr("Проверять обновления", "Check for updates"), tr("Раз в час спрашивает GitHub о новой версии, ставит только после нажатия", "Asks GitHub for a new version once an hour, installs only after you click"), settings::check_updates(), settings::set_check_updates, cx),
                    mac::row()
                        .id("check-updates")
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.updates.update(cx, |u, cx| u.check(true, cx));
                        }))
                        .child(mac::label(tr("Проверить сейчас", "Check now"), &tf!("У вас {}", "You have {}", crate::version::text())))
                        .child(mac::icon(IconName::ChevronRight, 15., theme::SUB))
                        .into_any_element(),
                ])
                .into_any_element(),
                ]);
                list.extend(self.motion_cards(cx));
                list.push(self.reset_card(cx));
                list
            }
            1 => self.alerts_cards(cx),
            2 => {
                let mut list = vec![mac::card(vec![
                    account::chevron_row("set-ghost", tr("Режим призрака", "Ghost mode"), super::ghost_view::summary())
                        .on_click(cx.listener(|this, _, _, cx| this.open_sub(Sub::Ghost, cx)))
                        .into_any_element(),
                    self.toggle_row("set-streamer", tr("Режим стримера", "Streamer mode"), tr("Окно не видно в демонстрации экрана, записи и на снимках. На самом экране всё остаётся как есть", "The window is not visible in screen sharing, recordings and screenshots. On your screen nothing changes"), settings::streamer(), settings::set_streamer, cx),
                    mac::row()
                        .id("open-filters")
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| this.open_filters(cx)))
                        .child(mac::label(tr("Фильтры сообщений", "Message filters"), ""))
                        .child(mac::icon(IconName::ChevronRight, 15., theme::SUB))
                        .into_any_element(),
                ])
                .into_any_element()];
                if !privacy::apply_capture() {
                    list.push(div().px_3().text_xs().text_color(c(theme::RED)).child(tr("Windows не дала убрать окно из захвата экрана", "Windows did not allow removing the window from screen capture")).into_any_element());
                }
                list.extend(self.security_cards(cx));
                list.extend(self.account_cards(cx));
                list.extend(self.data_cards(cx));
                list
            }
            3 => {
                if self.cache_usage.is_none() {
                    self.count_cache(false, cx);
                }
                let mut list = self.load_cards(cx);
                list.push(mac::section_title(tr("Удалённое и изменённое", "Deleted and edited")).into_any_element());
                list.extend([
                mac::card(vec![
                    self.toggle_row("set-keep", tr("Сохранять удалённые сообщения", "Keep deleted messages"), tr("Удалённые собеседником остаются у вас с пометкой корзины", "Messages deleted by others stay with you, marked with a bin"), settings::keep_deleted(), settings::set_keep_deleted, cx),
                    self.extra_toggle("x-keep-bots", tr("Сохранять и в чатах с ботами", "Keep them in chats with bots too"), "", crate::extras::tweak(|t| t.keep_bots), |e, v| e.tweaks.keep_bots = v, cx),
                    self.toggle_row("set-keep-edits", tr("Сохранять историю изменений", "Keep edit history"), tr("Прежние тексты открываются из меню изменённого сообщения", "Old texts open from the menu of an edited message"), settings::keep_edits(), settings::set_keep_edits, cx),
                    self.toggle_row("set-fade-deleted", tr("Полупрозрачные удалённые", "Translucent deleted messages"), "", settings::fade_deleted(), settings::set_fade_deleted, cx),
                ])
                .into_any_element(),
                mac::section_title(tr("Кэш переписок", "Chat cache")).into_any_element(),
                mac::card(vec![mac::row()
                    .id("cache-clear")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        crate::history_cache::clear();
                        this.synced.clear();
                        cx.notify();
                    }))
                    .child(mac::label(&tf!("Очистить ({} КБ)", "Clear ({} KB)", crate::history_cache::size().div_ceil(1024)), ""))
                    .into_any_element()])
                .into_any_element(),
                mac::note(tr(
                    "Последние сообщения открытых чатов лежат на этом компьютере зашифрованными, чтобы чат открывался сразу. Сохранённые удалённые сюда не входят.",
                    "The latest messages of opened chats are stored encrypted on this computer, so chats open at once. Kept deleted messages are not part of it.",
                ))
                .into_any_element(),
                ]);
                list
            }
            7 => self.chat_cards(cx),
            8 => self.folder_cards(cx),
            5 => self.extras_cards(cx),
            6 => self.custom_cards(cx),
            _ => {
                let mut list = vec![
                    mac::section_title("SOCKS5 · MTProxy").into_any_element(),
                    mac::card(vec![
                        mac::row_input(&self.proxy_input).into_any_element(),
                        mac::row()
                            .id("proxy-save")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.save_proxy(cx)))
                            .child(mac::label(tr("Сохранить", "Save"), ""))
                            .into_any_element(),
                        mac::row()
                            .id("proxy-restart")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.may_leave(super::leave::Leave::Restart, cx);
                            }))
                            .child(mac::label(tr("Перезапустить", "Restart"), ""))
                            .into_any_element(),
                    ])
                    .into_any_element(),
                    mac::note(tr("SOCKS5: адрес:порт или имя:пароль@адрес:порт. MTProxy: вставьте ссылку tg://proxy или t.me/proxy. Пусто — без прокси. Пароль и секрет хранятся на этом компьютере без шифрования. Через MTProxy работает только Telegram: курсы валют и обновления не проверяются.", "SOCKS5: host:port or user:password@host:port. MTProxy: paste a tg://proxy or t.me/proxy link. Empty means no proxy. The password and secret are stored on this computer unencrypted. Only Telegram works through MTProxy: exchange rates and updates are not checked.")).into_any_element(),
                ];
                if let Some(note) = self.proxy_note.clone() {
                    list.push(mac::note(&note).into_any_element());
                }
                list
            }
        }
    }
}
