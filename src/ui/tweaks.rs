//! Страницы настроек вида и поведения по образцу AyuGram и то, что они меняют: пункты меню
//! сообщения, кнопки поля ввода, общее меню, вопросы перед отправкой.

use std::time::{Duration, Instant};

use crate::theme::{self, c};
use super::touch::Touch as _;
use gpui_kit::{assets::IconName, prelude::FluentBuilder as _, *};

use super::{Cielgram, account::chevron_row, extras::{choice, pill}, mac, settings_view::Sub};
use crate::{
    extras,
    ghost,
    lang::tr,
    model::{ChatKind, Cmd, Msg},
    tweaks::{ChannelButton, PeerId, Shown, Translator, Tweaks},
};

/// Telegram гасит «печатает» через шесть секунд, если не повторить.
const TYPING: Duration = Duration::from_secs(5);

/// Команда, после которой в режиме призрака чат отмечается прочитанным.
fn acts_in(cmd: &Cmd) -> Option<i64> {
    use crate::cards::Request::{Contact, Dice, Place};
    match cmd {
        Cmd::Send { chat, .. } | Cmd::SendSticker { chat, .. } | Cmd::SendVoice { chat, .. } | Cmd::SendFiles { chat, .. } | Cmd::Card(Contact { chat, .. } | Place { chat, .. } | Dice { chat, .. }) | Cmd::Inline(crate::inline::Request::Send { chat, .. }) | Cmd::React { chat, remove: false, .. } => Some(*chat),
        _ => None,
    }
}

/// Адрес спрятан под чужой подписью: сравнение без схемы, `www.` и косой черты в конце.
pub(super) fn disguised(label: &str, url: &str) -> bool {
    fn bare(s: &str) -> String {
        let s = s.trim().to_lowercase();
        let s = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://")).map(str::to_string).unwrap_or(s);
        s.strip_prefix("www.").unwrap_or(&s).trim_end_matches('/').to_string()
    }
    bare(label) != bare(url)
}

impl Cielgram {
    // ---- действия ----

    /// Всё, что уходит в чат по воле человека, проходит здесь.
    pub(super) fn acted(&mut self, cmd: Cmd) -> Cmd {
        let cmd = match cmd {
            Cmd::Send { chat, text, reply_to, quote, plain: false } if extras::tweak(|t| t.better_previews) => {
                Cmd::Send { chat, text: crate::tweaks::better_links(&text), reply_to, quote, plain: false }
            }
            other => other,
        };
        if let Some(chat) = acts_in(&cmd).filter(|chat| Some(*chat) == self.selected && !self.comments.on(*chat)) {
            self.read_after_action(chat);
        }
        cmd
    }

    /// Прочитать чат, потому что в нём ответили: сам режим призрака этого не делает.
    fn read_after_action(&self, chat: i64) {
        if !ghost::get().reads_after_action() {
            return;
        }
        let last = self.msgs.get(&chat).into_iter().flatten().filter(|m| !m.outgoing && !m.deleted && m.id > 0).map(|m| m.id).max();
        if let Some(max_id) = last {
            let topic = self.open_topic(chat).filter(|_| self.is_forum(chat));
            self.send_cmd(Cmd::ReadNow { chat, topic, max_id });
        }
    }

    /// Набирают текст: сообщаем собеседнику, если это не скрыто.
    pub(super) fn typed(&mut self, cx: &App) {
        let Some(chat) = self.selected else { return };
        if ghost::get().typing.on || self.editing.is_some() || self.compose.read(cx).value().is_empty() || self.schedule.own.contains(&chat) {
            return;
        }
        let topic = self.topic_root();
        if self.typed_at.is_some_and(|(c, t, at)| (c, t) == (chat, topic) && at.elapsed() < TYPING) {
            return;
        }
        self.typed_at = Some((chat, topic, Instant::now()));
        self.send_cmd(Cmd::Typing { chat, topic });
    }

    /// Убирает сообщение только из этого окна: до перезапуска, у остальных оно остаётся.
    fn hide_message(&mut self, chat: i64, id: i32, cx: &mut Context<Self>) {
        self.hidden.insert((chat, id));
        self.show_fresh(cx);
        cx.notify();
    }

    fn repeat(&mut self, chat: i64, id: i32, bare: bool) {
        let ids = {
            let shown = self.shown.borrow();
            // Альбом повторяется целиком.
            match shown.iter().find(|m| m.id == id).and_then(|m| m.group) {
                Some(group) => shown.iter().filter(|m| m.group == Some(group)).map(|m| m.id).collect(),
                None => vec![id],
            }
        };
        let topic = self.topic_root();
        self.dispatch(Cmd::Repeat { chat, ids, topic, bare });
    }

    /// Все сообщения одного человека в этом чате — в окне поиска.
    fn messages_of(&mut self, chat: i64, who: i64, at: i32, cx: &mut Context<Self>) {
        self.search_open = true;
        self.lookup.pins = None;
        self.searching = true;
        self.results = None;
        self.send_cmd(Cmd::SearchFrom { chat, who, at });
        cx.notify();
    }

    /// Пункты AyuGram в меню сообщения.
    pub(super) fn extra_entries(&self, m: &Msg) -> Vec<super::menu::Entry> {
        use super::menu::{entry, submenu};
        let menu = extras::tweak(|t| t.menu);
        let held = self.menu_extended;
        let (chat, id) = (m.chat_id, m.id);
        let mut out = Vec::new();
        if m.service.is_some() {
            return out;
        }
        if menu.repeat.visible(held) && self.can_write(chat) && id > 0 {
            out.push(entry(IconName::Repeat, tr("Повторить", "Repeat"), move |this, window, _| {
                // С зажатым Shift — без «Переслано от».
                this.repeat(chat, id, window.modifiers().shift);
            }));
        }
        if ghost::reads() && !m.outgoing && id > 0 && !self.comments.on(chat) {
            out.push(entry(IconName::CheckCheck, tr("Прочитать до этого места", "Read until here"), move |this, _, _| {
                let topic = this.open_topic(chat).filter(|_| this.is_forum(chat));
                this.send_cmd(Cmd::ReadNow { chat, topic, max_id: id });
            }));
        }
        let group = self.chats.iter().any(|c| c.id == chat && c.kind == ChatKind::Group);
        if menu.sender.visible(held) && group && m.sender_id != 0 && id > 0 {
            let who = m.sender_id;
            out.push(entry(IconName::UserSearch, tr("Сообщения автора", "Messages by this sender"), move |this, _, cx| this.messages_of(chat, who, id, cx)));
        }
        if menu.filter.visible(held) && !m.text.is_empty() {
            let text = m.text.clone();
            out.push(entry(IconName::Funnel, tr("Добавить фильтр", "Add a filter"), move |this, window, cx| this.filter_from(chat, &text, window, cx)));
        }
        if menu.hide.visible(held) {
            out.push(entry(IconName::EyeOff, tr("Скрыть у себя", "Hide here"), move |this, _, cx| this.hide_message(chat, id, cx)));
        }
        if menu.details.visible(held) {
            let rows = details(m)
                .into_iter()
                .map(|(icon, label, value)| {
                    let copy = value.clone();
                    entry(icon, format!("{label}: {value}"), move |this, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                        this.toast(tr("Скопировано", "Copied").into(), cx);
                    })
                })
                .collect();
            out.push(submenu(IconName::Info, tr("Подробности", "Details"), rows));
        }
        out
    }

    pub(super) fn can_write(&self, chat: i64) -> bool {
        !self.readonly.contains(&chat) && !self.outside.contains(&chat)
    }

    /// Общее меню над списком чатов.
    pub(super) fn quick_entries(&self) -> Vec<Vec<super::menu::Entry>> {
        use super::menu::entry;
        let q = extras::tweak(|t| t.quick);
        let mut go = Vec::new();
        if q.profile {
            go.push(entry(IconName::CircleUserRound, tr("Мой профиль", "My profile"), |this, _, cx| {
                this.settings_open = true;
                this.me.open = true;
                this.settings_sub.clear();
                cx.notify();
            }));
        }
        if q.contacts {
            go.push(entry(IconName::ContactRound, tr("Контакты", "Contacts"), |this, _, cx| this.open_contacts(cx)));
        }
        if q.saved {
            go.push(entry(IconName::Bookmark, tr("Избранное", "Saved Messages"), |this, _, _| {
                this.asked = Some(this.selected);
                this.send_cmd(Cmd::OpenSaved);
            }));
        }
        let mut new = Vec::new();
        if q.group {
            new.push(entry(IconName::UsersRound, tr("Создать группу", "New group"), |this, window, cx| this.open_new_chat(window, cx)));
        }
        if q.channel {
            new.push(entry(IconName::Megaphone, tr("Создать канал", "New channel"), |this, window, cx| this.open_new_channel(window, cx)));
        }
        let mut read = Vec::new();
        if q.read_local {
            read.push(entry(IconName::Check, tr("Прочитать всё у себя", "Mark all read locally"), |this, _, cx| this.read_everything(false, cx)));
        }
        if q.read_server {
            read.push(entry(IconName::CheckCheck, tr("Прочитать всё", "Mark all as read"), |this, _, cx| {
                this.ask_do(tr("Отметить прочитанными все чаты? Собеседники увидят, что вы прочитали их сообщения", "Mark all chats as read? People will see that you have read their messages").into(), tr("Прочитать", "Mark"), |this, _, cx| this.read_everything(true, cx), cx);
            }));
        }
        let mut modes = Vec::new();
        if q.ghost {
            let on = ghost::active();
            modes.push(checked(entry(IconName::Ghost, tr("Режим призрака", "Ghost mode"), |this, _, cx| this.toggle_ghost(cx)), on));
        }
        if q.streamer {
            let on = crate::settings::streamer();
            modes.push(checked(
                entry(IconName::Cast, tr("Режим стримера", "Streamer mode"), move |_, _, cx| {
                    crate::settings::set_streamer(!on);
                    crate::settings::save();
                    crate::privacy::apply_capture();
                    cx.notify();
                }),
                on,
            ));
        }
        vec![go, new, read, modes]
    }

    /// Все чаты прочитаны: только на этом экране или и для Telegram.
    fn read_everything(&mut self, server: bool, cx: &mut Context<Self>) {
        let ids: Vec<(i64, i32, bool)> = self.chats.iter().filter(|c| c.unread > 0 || c.unread_mark).map(|c| (c.id, c.unread, c.unread_mark)).collect();
        for (chat, unread, mark) in ids {
            if server {
                if unread > 0 {
                    self.send_cmd(Cmd::ReadNow { chat, topic: None, max_id: 0 });
                }
                if mark {
                    self.send_cmd(Cmd::MarkUnread { chat, on: false });
                }
            }
            if let Some(c) = self.chats.iter_mut().find(|c| c.id == chat) {
                (c.unread, c.unread_mark) = (0, false);
            }
            self.topics_seen(chat);
        }
        self.mentions.clear();
        self.show_badge();
        cx.notify();
    }

    // ---- страницы ----

    fn tweak_toggle(&self, key: &'static str, label: &str, hint: &str, on: bool, set: fn(&mut Tweaks, bool), cx: &mut Context<Self>) -> AnyElement {
        mac::row()
            .id(key)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                extras::change(|e| set(&mut e.tweaks, !on));
                this.tweaked(window, cx);
            }))
            .child(mac::label(label, hint))
            .child(mac::switch(on))
            .into_any_element()
    }

    fn tweak_choice<T: Copy + PartialEq + 'static>(&self, key: &'static str, label: &str, now: T, list: &[(T, &str)], set: fn(&mut Tweaks, T), cx: &mut Context<Self>) -> AnyElement {
        let pills = list
            .iter()
            .enumerate()
            .map(|(i, (value, name))| {
                let value = *value;
                pill((key, i), name, now == value).on_click(cx.listener(move |this, _, window, cx| {
                    extras::change(|e| set(&mut e.tweaks, value));
                    this.tweaked(window, cx);
                }))
            })
            .collect();
        choice(label, pills)
    }

    fn tweaked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder != super::ARCHIVE {
            self.folder = self.folder.max(self.home_folder());
        }
        self.show_badge();
        self.extras_changed(cx);
        window.refresh();
    }

    /// Значки программы на выбор.
    fn icon_card(&self, cx: &mut Context<Self>) -> AnyElement {
        static PICTURES: std::sync::LazyLock<Vec<std::sync::Arc<Image>>> = std::sync::LazyLock::new(|| {
            (0..crate::appicon::LOOKS.len())
                .filter_map(|look| {
                    let png = crate::appicon::png(&crate::appicon::picture(look, 128)?)?;
                    Some(std::sync::Arc::new(Image::from_bytes(ImageFormat::Png, png)))
                })
                .collect()
        });
        let now = crate::appicon::chosen();
        let items = PICTURES.iter().zip(&crate::appicon::LOOKS).enumerate().map(|(i, (picture, look))| {
            // Обводка выбранного повторяет круг самого значка.
            let ring = if i == now { c(theme::ACCENT) } else { gpui_kit::transparent_black() };
            div()
                .id(("tw-icon", i))
                .w(px(84.))
                .py_2()
                .flex()
                .flex_col()
                .items_center()
                .gap_1p5()
                .rounded(px(12.))
                .cursor_pointer()
                .wash(c(theme::DIALOG_OVER))
                .on_click(cx.listener(move |_, _, _, cx| {
                    extras::change(|e| e.tweaks.icon_look = i as u8);
                    crate::appicon::apply();
                    cx.notify();
                }))
                .child(div().p(px(2.)).rounded_full().border_2().border_color(ring).child(img(picture.clone()).size(px(56.))))
                .child(div().text_size(theme::text(12.)).text_color(c(if i == now { theme::FG } else { theme::SUB })).child(tr(look.ru, look.en)))
        });
        mac::card(vec![div().p_2().flex().flex_wrap().justify_center().gap_1().children(items).into_any_element()]).into_any_element()
    }

    pub(super) fn page_row(&self, key: &'static str, title: &str, value: String, sub: Sub, cx: &mut Context<Self>) -> AnyElement {
        chevron_row(key, title, value).on_click(cx.listener(move |this, _, _, cx| this.open_sub(sub, cx))).into_any_element()
    }

    pub(super) fn translator_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let list = [(Translator::Telegram, "Telegram"), (Translator::Google, "Google"), (Translator::Yandex, tr("Яндекс", "Yandex"))];
        self.tweak_choice("tw-translator", tr("Кто переводит", "Translator"), extras::tweak(|t| t.translator), &list, |t, v| t.translator = v, cx)
    }

    /// Карточки AyuGram на странице «cielgram».
    pub(super) fn tweak_cards(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = extras::get().tweaks;
        vec![
            mac::section_title(tr("Чаты", "Chats")).into_any_element(),
            mac::card(vec![
                self.page_row("tw-menu", tr("Меню сообщения", "Message menu"), String::new(), Sub::MessageMenu, cx),
                self.page_row("tw-field", tr("Кнопки поля ввода", "Message field buttons"), String::new(), Sub::Field, cx),
                self.page_row("tw-quick", tr("Общее меню и трей", "Main menu and tray"), String::new(), Sub::Quick, cx),
                self.page_row("tw-marks", tr("Пометки и ширина сообщений", "Message marks and width"), String::new(), Sub::Marks, cx),
            ])
            .into_any_element(),
            mac::section_title(tr("Скрыть реакции", "Hide reactions")).into_any_element(),
            mac::card(vec![
                self.tweak_toggle("tw-re-ch", tr("В каналах", "In channels"), "", t.no_reactions_channels, |t, v| t.no_reactions_channels = v, cx),
                self.tweak_toggle("tw-re-gr", tr("В группах", "In groups"), "", t.no_reactions_groups, |t, v| t.no_reactions_groups = v, cx),
                self.tweak_toggle("tw-re-pr", tr("В личных чатах", "In private chats"), "", t.no_reactions_private, |t, v| t.no_reactions_private = v, cx),
            ])
            .into_any_element(),
            mac::section_title(tr("Спрашивать перед отправкой", "Ask before sending")).into_any_element(),
            mac::card(vec![
                self.tweak_toggle("tw-ask-st", tr("Стикера", "A sticker"), "", t.ask_sticker, |t, v| t.ask_sticker = v, cx),
                self.tweak_toggle("tw-ask-gif", "GIF", "", t.ask_gif, |t, v| t.ask_gif = v, cx),
                self.tweak_toggle("tw-ask-vo", tr("Голосового", "A voice message"), "", t.ask_voice, |t, v| t.ask_voice = v, cx),
            ])
            .into_any_element(),
            mac::section_title(tr("Ссылки и тексты", "Links and text")).into_any_element(),
            mac::card(vec![
                self.tweak_toggle("tw-links", tr("Не спрашивать перед ссылками", "Do not ask before links"), tr("Иначе ссылка, спрятанная под другой подписью, сначала показывает адрес", "Otherwise a link hidden under other text shows its address first"), t.open_links_at_once, |t, v| t.open_links_at_once = v, cx),
                self.tweak_toggle("tw-zalgo", tr("Чистить «залго»", "Filter zalgo"), tr("Убирает нагромождения знаков над буквами и перевёрнутый текст", "Removes piled-up marks and reversed text"), t.no_zalgo, |t, v| t.no_zalgo = v, cx),
                self.tweak_toggle("tw-previews", tr("Улучшать предпросмотр ссылок", "Improve link previews"), tr("При отправке X, TikTok, Reddit, Instagram и Pixiv меняются на адреса-зеркала с предпросмотром", "When sending, X, TikTok, Reddit, Instagram and Pixiv links are replaced with mirrors that have previews"), t.better_previews, |t, v| t.better_previews = v, cx),
            ])
            .into_any_element(),
            mac::card(vec![
                self.tweak_choice("tw-id", tr("ID в профиле", "ID in the profile"), extras::peer_id(), &[(PeerId::Hide, tr("Не показывать", "Hide")), (PeerId::Telegram, "Telegram API"), (PeerId::Bot, "Bot API")], |t, v| t.peer_id = Some(v), cx),
                self.tweak_choice(
                    "tw-channel",
                    tr("Кнопка внизу канала", "Button at the bottom of a channel"),
                    t.channel_button,
                    &[(ChannelButton::Hide, tr("Нет", "None")), (ChannelButton::Mute, tr("Звук", "Mute")), (ChannelButton::Discuss, tr("Обсуждение", "Discuss"))],
                    |t, v| t.channel_button = v,
                    cx,
                ),
                self.tweak_toggle("tw-admin", tr("Быстрые кнопки администратора", "Quick admin shortcuts"), tr("Кнопка управления в шапке групп и каналов, где вы администратор", "A manage button in the header of groups and channels you administer"), t.admin_shortcuts, |t, v| t.admin_shortcuts = v, cx),
                self.tweak_toggle("tw-share", tr("Убрать кнопку «Переслать» сбоку", "Hide the side share button"), "", t.hide_share, |t, v| t.hide_share = v, cx),
                self.tweak_toggle("tw-replies", tr("Ответы без цвета", "Plain replies"), tr("Цитата в сообщении серая, а не цветом автора", "The quote in a message is grey instead of the author's colour"), t.plain_replies, |t, v| t.plain_replies = v, cx),
            ])
            .into_any_element(),
            mac::section_title(tr("Мини-приложения", "Mini apps")).into_any_element(),
            mac::card(vec![
                self.tweak_toggle("tw-android", tr("Представляться Android", "Pretend to be Android"), tr("Некоторые мини-приложения работают только на телефоне", "Some mini apps work only on a phone"), t.web_android, |t, v| t.web_android = v, cx),
                self.tweak_toggle("tw-tall", tr("Окно выше", "Taller window"), "", t.web_tall, |t, v| t.web_tall = v, cx),
                self.tweak_toggle("tw-wide-web", tr("Окно шире", "Wider window"), "", t.web_wide, |t, v| t.web_wide = v, cx),
            ])
            .into_any_element(),
        ]
    }

    /// Карточки вида: папки и шрифт кода.
    pub(super) fn look_cards(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = extras::get().tweaks;
        let fonts = [("", "Consolas"), ("Cascadia Mono", "Cascadia Mono"), ("Courier New", "Courier New"), ("Lucida Console", "Lucida Console"), ("JetBrains Mono", "JetBrains Mono")];
        let mono = fonts
            .iter()
            .enumerate()
            // Шрифта, которого нет в системе, не предлагаем.
            .filter(|(i, (_, name))| *i == 0 || *t.mono_font == **name || cx.text_system().all_font_names().iter().any(|f| f == name))
            .map(|(i, (value, name))| {
                let value = *value;
                pill(("tw-mono", i), name, t.mono_font == value).font_family(*name).on_click(cx.listener(move |this, _, window, cx| {
                    extras::change(|e| e.tweaks.mono_font = value.into());
                    this.tweaked(window, cx);
                }))
            })
            .collect();
        vec![
            mac::section_title(tr("Папки и счётчики", "Folders and counters")).into_any_element(),
            mac::card(vec![
                self.tweak_toggle("tw-nocount", tr("Папки без счётчиков", "Hide folder counters"), "", t.hide_folder_counters, |t, v| t.hide_folder_counters = v, cx),
                self.tweak_toggle("tw-noall", tr("Убрать «Все чаты»", "Hide “All Chats”"), tr("Действует, когда есть хотя бы одна папка", "Works when there is at least one folder"), t.hide_all_chats, |t, v| t.hide_all_chats = v, cx),
                self.tweak_toggle("tw-nobadge", tr("Без счётчика на значке программы", "Hide the app icon badge"), "", t.hide_badge, |t, v| t.hide_badge = v, cx),
            ])
            .into_any_element(),
            mac::section_title(tr("Значок программы", "App icon")).into_any_element(),
            self.icon_card(cx),
            mac::note(tr("Меняется сразу: на панели задач, в Alt+Tab, в трее и на ярлыках CielGram. Значок самого файла в Проводнике остаётся прежним.", "Changes at once on the taskbar, in Alt+Tab, in the tray and on CielGram shortcuts. The icon of the file itself stays the same.")).into_any_element(),
            mac::section_title(tr("Детали", "Details")).into_any_element(),
            mac::card(vec![
                self.tweak_toggle("tw-same", tr("Одинаковые аватарки у групп с темами", "Same avatar corners for forums"), tr("Иначе у групп с темами квадрат со скруглением", "Otherwise forums have rounded squares"), t.same_radius, |t, v| t.same_radius = v, cx),
                self.tweak_toggle("tw-material", tr("Переключатели Material", "Material switches"), "", t.material_switch, |t, v| t.material_switch = v, cx),
                choice(tr("Шрифт кода", "Code font"), mono),
            ])
            .into_any_element(),
        ]
    }

    pub(super) fn tweaks_page(&mut self, sub: Sub, cx: &mut Context<Self>) -> (String, Vec<AnyElement>) {
        let t = extras::get().tweaks;
        match sub {
            Sub::MessageMenu => {
                let list = |label: &str| [(Shown::Hidden, tr("Нет", "Hidden")), (Shown::Always, tr("Всегда", "Always")), (Shown::Extended, tr("С Ctrl или Shift", "With Ctrl or Shift"))].map(|(v, n)| (v, n, label.to_string()));
                type Set = fn(&mut Tweaks, Shown);
                let items: [(&'static str, &str, Shown, Set); 7] = [
                    ("mm-re", tr("Полоса реакций", "Reactions panel"), t.menu.reactions, |t, v| t.menu.reactions = v),
                    ("mm-views", tr("Когда прочитано", "Read time"), t.menu.views, |t, v| t.menu.views = v),
                    ("mm-hide", tr("Скрыть у себя", "Hide here"), t.menu.hide, |t, v| t.menu.hide = v),
                    ("mm-sender", tr("Сообщения автора", "Messages by this sender"), t.menu.sender, |t, v| t.menu.sender = v),
                    ("mm-details", tr("Подробности", "Details"), t.menu.details, |t, v| t.menu.details = v),
                    ("mm-repeat", tr("Повторить", "Repeat"), t.menu.repeat, |t, v| t.menu.repeat = v),
                    ("mm-filter", tr("Добавить фильтр", "Add a filter"), t.menu.filter, |t, v| t.menu.filter = v),
                ];
                let mut rows: Vec<AnyElement> = items.into_iter().map(|(key, label, now, set)| self.tweak_choice(key, label, now, &list(label).each_ref().map(|(v, n, _)| (*v, *n)), set, cx)).collect();
                rows.push(self.tweak_toggle("mm-shot", tr("Снимок сообщения", "Message shot"), tr("Картинка с сообщением в буфер обмена или в файл", "A picture of the message to the clipboard or a file"), t.message_shot, |t, v| t.message_shot = v, cx));
                let note = tr("«С Ctrl или Shift» — пункт виден, если держать клавишу при правом щелчке. «Повторить» с зажатым Shift отправляет копию без «Переслано от».", "“With Ctrl or Shift” shows the item when the key is held during the right click. “Repeat” with Shift sends a copy without “Forwarded from”.");
                (tr("Меню сообщения", "Message menu").into(), vec![mac::card(rows).into_any_element(), mac::note(note).into_any_element()])
            }
            Sub::Field => (
                tr("Кнопки поля ввода", "Message field buttons").into(),
                vec![
                    mac::card(vec![
                        self.tweak_toggle("fb-attach", tr("Скрепка", "Attach"), "", t.field.attach, |t, v| t.field.attach = v, cx),
                        self.tweak_toggle("fb-cmd", tr("Команды бота", "Bot commands"), "", t.field.commands, |t, v| t.field.commands = v, cx),
                        self.tweak_toggle("fb-emoji", tr("Эмодзи", "Emoji"), "", t.field.emoji, |t, v| t.field.emoji = v, cx),
                        self.tweak_toggle("fb-voice", tr("Микрофон", "Microphone"), "", t.field.voice, |t, v| t.field.voice = v, cx),
                    ])
                    .into_any_element(),
                    mac::section_title(tr("Открывать при наведении", "Open on hover")).into_any_element(),
                    mac::card(vec![
                        self.tweak_toggle("fb-attach-h", tr("Меню скрепки", "Attach menu"), "", t.field.attach_hover, |t, v| t.field.attach_hover = v, cx),
                        self.tweak_toggle("fb-emoji-h", tr("Панель эмодзи", "Emoji panel"), "", t.field.emoji_hover, |t, v| t.field.emoji_hover = v, cx),
                    ])
                    .into_any_element(),
                    mac::note(tr("Файлы без скрепки отправляются перетаскиванием или через Ctrl+V.", "Without the attach button, files are sent by dragging or with Ctrl+V.")).into_any_element(),
                ],
            ),
            Sub::Quick => (
                tr("Общее меню и трей", "Main menu and tray").into(),
                vec![
                    mac::section_title(tr("Кнопка «⋯» над списком чатов", "The “⋯” button above the chat list")).into_any_element(),
                    mac::card(vec![
                        self.tweak_toggle("qm-me", tr("Мой профиль", "My profile"), "", t.quick.profile, |t, v| t.quick.profile = v, cx),
                        self.tweak_toggle("qm-con", tr("Контакты", "Contacts"), "", t.quick.contacts, |t, v| t.quick.contacts = v, cx),
                        self.tweak_toggle("qm-saved", tr("Избранное", "Saved Messages"), "", t.quick.saved, |t, v| t.quick.saved = v, cx),
                        self.tweak_toggle("qm-group", tr("Создать группу", "New group"), "", t.quick.group, |t, v| t.quick.group = v, cx),
                        self.tweak_toggle("qm-chan", tr("Создать канал", "New channel"), "", t.quick.channel, |t, v| t.quick.channel = v, cx),
                        self.tweak_toggle("qm-local", tr("Прочитать всё у себя", "Mark all read locally"), tr("Счётчики гаснут здесь, Telegram и собеседники не узнают", "Counters go away here, Telegram and other people do not learn"), t.quick.read_local, |t, v| t.quick.read_local = v, cx),
                        self.tweak_toggle("qm-server", tr("Прочитать всё", "Mark all as read"), "", t.quick.read_server, |t, v| t.quick.read_server = v, cx),
                        self.tweak_toggle("qm-ghost", tr("Режим призрака", "Ghost mode"), "", t.quick.ghost, |t, v| t.quick.ghost = v, cx),
                        self.tweak_toggle("qm-str", tr("Режим стримера", "Streamer mode"), "", t.quick.streamer, |t, v| t.quick.streamer = v, cx),
                    ])
                    .into_any_element(),
                    mac::section_title(tr("Меню значка в трее", "Tray icon menu")).into_any_element(),
                    mac::card(vec![
                        self.tweak_toggle("tr-ghost", tr("Режим призрака", "Ghost mode"), "", t.tray_ghost, |t, v| t.tray_ghost = v, cx),
                        self.tweak_toggle("tr-str", tr("Режим стримера", "Streamer mode"), "", t.tray_streamer, |t, v| t.tray_streamer = v, cx),
                    ])
                    .into_any_element(),
                ],
            ),
            _ => {
                let weak = cx.entity().downgrade();
                let low = 100.;
                let high = f32::from(crate::tweaks::MAX_WIDE);
                let wide = mac::slider(
                    "tw-wide",
                    (f32::from(t.wide) - low) / (high - low),
                    move |at, window, cx| {
                        // Шаг пять сотых, как в AyuGram.
                        let v = ((low + at * (high - low)) / 5.).round() as u16 * 5;
                        let _ = weak.update(cx, |this, cx| {
                            extras::change(|e| e.tweaks.wide = v);
                            this.extras_changed(cx);
                        });
                        window.refresh();
                    },
                    |_, _| {},
                );
                let mut marks = vec![self.tweak_toggle("mk-icons", tr("Значки вместо слов", "Icons instead of words"), tr("Корзина и карандаш вместо «удалено» и «изменено»", "A bin and a pencil instead of “deleted” and “edited”"), t.mark_icons, |t, v| t.mark_icons = v, cx)];
                if !t.mark_icons {
                    marks.push(mac::section_title(tr("Пометка удалённого и изменённого", "Marks of deleted and edited messages")).into_any_element());
                    marks.push(mac::row_input(&self.mark_inputs[0]).into_any_element());
                    marks.push(mac::row_input(&self.mark_inputs[1]).into_any_element());
                }
                (
                    tr("Пометки и ширина", "Marks and width").into(),
                    vec![
                        mac::card(marks).into_any_element(),
                        mac::card(vec![self.tweak_toggle("mk-forwards", tr("Сколько раз переслали", "Forward count"), tr("Рядом с просмотрами, у постов каналов", "Next to the views, on channel posts"), t.show_forwards, |t, v| t.show_forwards = v, cx)]).into_any_element(),
                        mac::card(vec![mac::slider_row(tr("Ширина сообщений", "Message width"), format!("×{:.2}", f32::from(t.wide) / 100.), wide)]).into_any_element(),
                    ],
                )
            }
        }
    }
}

fn checked(mut e: super::menu::Entry, on: bool) -> super::menu::Entry {
    if on {
        e.hint = "✓".into();
    }
    e
}

/// Пометка у сообщения: значок и слова.
pub(super) fn mark(icon: IconName, own: &str, word: &str, icons: bool, ink: u32) -> Div {
    let words = if own.is_empty() { word } else { own };
    div()
        .flex()
        .items_center()
        .gap(px(3.))
        .mr(px(4.))
        .when(icons, |d| d.child(mac::icon(icon, 12., ink)))
        .when(!icons, |d| d.child(words.to_string()))
}

/// Всё, что известно о сообщении: значок, название и значение.
fn details(m: &Msg) -> Vec<(IconName, &'static str, String)> {
    let mut out = vec![(IconName::Hash, "ID", if m.id < 0 { crate::migrated::real(m.id) } else { m.id }.to_string())];
    let time = |at: i64| {
        format!("{} {}", crate::model::fmt_date(at), crate::model::fmt_time(at))
    };
    out.push((IconName::Clock, tr("Отправлено", "Sent"), time(m.date)));
    let about = m.about.as_deref();
    if let Some(a) = about.filter(|a| a.edited_at > 0) {
        out.push((IconName::Pencil, tr("Изменено", "Edited"), time(a.edited_at)));
    }
    if m.sender_id != 0 {
        out.push((IconName::CircleUserRound, tr("ID автора", "Sender ID"), m.sender_id.to_string()));
    }
    if m.views > 0 {
        out.push((IconName::Eye, tr("Просмотры", "Views"), m.views.to_string()));
    }
    if m.forwards > 0 {
        out.push((IconName::Forward, tr("Пересылки", "Forwards"), m.forwards.to_string()));
    }
    let Some(a) = about else { return out };
    if a.origin != 0 {
        out.push((IconName::Forward, tr("ID источника", "Source ID"), a.origin.to_string()));
    }
    if a.origin_at > 0 {
        out.push((IconName::Clock, tr("Исходное время", "Original time"), time(a.origin_at)));
    }
    if !a.file.is_empty() {
        out.push((IconName::File, tr("Файл", "File"), a.file.clone()));
    }
    if !a.mime.is_empty() {
        out.push((IconName::File, tr("Тип", "Type"), a.mime.clone()));
    }
    if a.size > 0 {
        out.push((IconName::HardDrive, tr("Размер", "Size"), tf!("{:.2} МБ", "{:.2} MB", a.size as f64 / 1_048_576.)));
    }
    if a.w > 0 && a.h > 0 {
        out.push((IconName::Image, tr("Разрешение", "Resolution"), format!("{}×{}", a.w, a.h)));
    }
    if a.bitrate > 0 {
        out.push((IconName::Gauge, tr("Поток", "Bitrate"), tf!("{} кбит/с", "{} kbit/s", a.bitrate / 1000)));
    }
    if a.dc > 0 {
        out.push((IconName::Globe, tr("Дата-центр", "Data center"), format!("DC{}", a.dc)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn a_link_is_disguised_only_by_other_words() {
        for (label, url) in [("https://ya.ru", "https://ya.ru/"), ("ya.ru", "http://www.ya.ru"), ("YA.ru/A", "https://ya.ru/a")] {
            assert!(!disguised(label, url), "{label}");
        }
        assert!(disguised("сюда", "https://ya.ru"));
        assert!(disguised("https://ya.ru", "https://ya.ru.evil.org"));
    }

    #[::core::prelude::v1::test]
    fn details_name_only_what_is_known() {
        let m = Msg { date: 1_700_000_000, ..Msg::blank(7) };
        assert_eq!(details(&m).len(), 2);
        let about = crate::model::About { dc: 4, w: 10, h: 20, ..Default::default() };
        let m = Msg { about: Some(Box::new(about)), sender_id: 5, ..m };
        let labels: Vec<String> = details(&m).into_iter().map(|(_, _, v)| v).collect();
        assert!(labels.contains(&"DC4".to_string()) && labels.contains(&"10×20".to_string()) && labels.contains(&"5".to_string()));
    }
}
