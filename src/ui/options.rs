//! Страницы настроек по образцу Telegram Desktop: запуск и окно, чаты, загрузки, кэш, движение.

use gpui_kit::*;

use super::{Cielgram, account::chevron_row, extras::{choice, pill}, mac, settings_view::Sub};
use crate::{
    extras,
    lang::tr,
    model::fmt_size,
    options::{self, Auto, CACHE_DAYS, CACHE_MB, GIF_MB, Options},
    safety::{self, Flag},
    settings, shell_link,
};

/// Что скачивается само.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    Photos,
    Gifs,
}

/// Эмодзи для двойного щелчка: обычные реакции Telegram.
const REACTIONS: [&str; 24] = ["👍", "👎", "❤", "🔥", "🥰", "👏", "😁", "🤔", "🤯", "😱", "🤬", "😢", "🎉", "🤩", "🤮", "💩", "🙏", "👌", "🕊", "🤡", "🥱", "💯", "🤣", "⚡"];

impl Cielgram {
    pub(super) fn option_toggle(&self, key: &'static str, label: &str, hint: &str, on: bool, set: fn(&mut Options, bool), cx: &mut Context<Self>) -> AnyElement {
        mac::row()
            .id(key)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                extras::change(|e| set(&mut e.options, !on));
                this.options_changed(window, cx);
            }))
            .child(mac::label(label, hint))
            .child(mac::switch(on))
            .into_any_element()
    }

    pub(super) fn option_choice<T: Copy + PartialEq + 'static>(&self, key: &'static str, label: &str, now: T, list: Vec<(T, String)>, set: fn(&mut Options, T), cx: &mut Context<Self>) -> AnyElement {
        let pills = list
            .into_iter()
            .enumerate()
            .map(|(i, (value, name))| {
                pill((key, i), &name, now == value).on_click(cx.listener(move |this, _, window, cx| {
                    extras::change(|e| set(&mut e.options, value));
                    this.options_changed(window, cx);
                }))
            })
            .collect();
        choice(label, pills)
    }

    /// Всё, что зависит от этих настроек, меняется сразу.
    fn options_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let o = extras::get().options;
        cx.set_reduce_motion(!o.animations);
        self.compose.update(cx, |s, cx| s.set_submit_on_enter(!o.ctrl_enter, cx));
        // Без значка спрятанное окно было бы не вернуть.
        if !o.tray_icon && settings::close_to_tray() {
            settings::set_close_to_tray(false);
            settings::save();
        }
        crate::tray::redraw();
        self.extras_changed(cx);
        window.refresh();
    }

    pub(super) fn signed_in(&self) -> bool {
        matches!(self.phase, crate::model::Phase::Ready { .. })
    }

    /// Заголовок окна для панели задач и Alt+Tab.
    pub(super) fn window_title(&self) -> String {
        if crate::passcode::locked() {
            return options::title(None, 0);
        }
        let chat = self.selected.and_then(|id| self.chats.iter().find(|c| c.id == id)).map(|c| c.name.as_str());
        options::title(chat, self.unread_total())
    }

    // ---- «Основные» ----

    /// Запуск, трей и заголовок окна.
    pub(super) fn window_cards(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let o = extras::get().options;
        let auto = shell_link::autostart();
        let mut start = vec![mac::row()
            .id("op-auto")
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.system_note = (!shell_link::set_autostart(!auto)).then(refused);
                cx.notify();
            }))
            .child(mac::label(tr("Запускать вместе с Windows", "Start with Windows"), ""))
            .child(mac::switch(auto))
            .into_any_element()];
        if auto {
            start.push(self.option_toggle("op-hidden", tr("Запускать свёрнутым в трей", "Start hidden in the tray"), "", o.start_hidden, |o, v| o.start_hidden = v, cx));
        }
        let links = shell_link::opens_links();
        start.push(
            mac::row()
                .id("op-links")
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.system_note = (!shell_link::set_opens_links(!links)).then(refused);
                    cx.notify();
                }))
                .child(mac::label(tr("Открывать ссылки tg://", "Open tg:// links"), tr("Ссылки Telegram с сайтов открывает эта программа", "Telegram links on websites open in this program")))
                .child(mac::switch(links))
                .into_any_element(),
        );
        let mut out = vec![
            mac::card(vec![
                self.option_toggle("op-tray", tr("Значок в трее", "Tray icon"), "", o.tray_icon, |o, v| o.tray_icon = v, cx),
                mac::row()
                    .id("set-tray")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        let on = !settings::close_to_tray();
                        settings::set_close_to_tray(on);
                        settings::save();
                        if on {
                            extras::change(|e| e.options.tray_icon = true);
                        }
                        this.options_changed(window, cx);
                    }))
                    .child(mac::label(tr("Сворачивать в трей", "Close to tray"), tr("Крестик прячет окно в трей, выйти можно из меню значка", "The close button hides the window in the tray; quit from the icon menu")))
                    .child(mac::switch(settings::close_to_tray()))
                    .into_any_element(),
            ])
            .into_any_element(),
            mac::card(start).into_any_element(),
        ];
        out.extend(self.system_note.clone().map(|n| mac::note(&n).into_any_element()));
        out.push(mac::section_title(tr("Заголовок окна", "Window title")).into_any_element());
        out.push(
            mac::card(vec![
                self.option_toggle("op-t-chat", tr("Имя открытого чата", "Name of the open chat"), tr("Видно на панели задач и в Alt+Tab", "Shown on the taskbar and in Alt+Tab"), o.title_chat, |o, v| o.title_chat = v, cx),
                self.option_toggle("op-t-count", tr("Число непрочитанных", "Unread count"), "", o.title_count, |o, v| o.title_count = v, cx),
            ])
            .into_any_element(),
        );
        out
    }

    /// Движение: экономит силы компьютера.
    pub(super) fn motion_cards(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let o = extras::get().options;
        vec![
            mac::section_title(tr("Анимации", "Animations")).into_any_element(),
            mac::card(vec![
                self.option_toggle("op-anim", tr("Анимации интерфейса", "Interface animations"), tr("Без них всё открывается сразу", "Without them everything opens at once"), o.animations, |o, v| o.animations = v, cx),
                self.option_toggle("op-stick", tr("Анимированные стикеры", "Animated stickers"), "", o.play_stickers, |o, v| o.play_stickers = v, cx),
                self.option_toggle("op-emoji", tr("Анимированные эмодзи", "Animated emoji"), "", o.play_emoji, |o, v| o.play_emoji = v, cx),
                self.option_toggle("op-gif", tr("GIF играют сами", "Autoplay GIFs"), "", o.play_gifs, |o, v| o.play_gifs = v, cx),
            ])
            .into_any_element(),
        ]
    }

    pub(super) fn reset_card(&self, cx: &mut Context<Self>) -> AnyElement {
        mac::card(vec![mac::row()
            .id("op-reset")
            .cursor_pointer()
            .text_color(crate::theme::c(crate::theme::RED))
            .on_click(cx.listener(|this, _, _, cx| {
                let text = tr(
                    "Сбросить настройки программы? Вид, поведение, призрак и уведомления этого компьютера станут как после установки. Аккаунты, фильтры, прокси и код-пароль останутся.",
                    "Reset the program settings? Look, behaviour, ghost mode and notifications of this computer go back to how they were after installation. Accounts, filters, proxy and passcode stay.",
                );
                this.ask_do(text.into(), tr("Сбросить", "Reset"), |this, window, cx| this.reset_settings(window, cx), cx);
            }))
            .child(mac::label(tr("Сбросить настройки", "Reset settings"), ""))
            .into_any_element()])
        .into_any_element()
    }

    fn reset_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        extras::change(|e| *e = Default::default());
        crate::ghost::reset();
        crate::alerts::change(|a| *a = Default::default());
        settings::reset();
        crate::themes::activate("");
        self.repaint(cx);
        crate::privacy::apply_capture();
        crate::apply_font(cx);
        crate::appicon::apply();
        for input in self.mark_inputs.clone() {
            input.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.folder = 0;
        self.show_badge();
        self.options_changed(window, cx);
    }

    // ---- «Чаты» ----

    pub(super) fn chat_cards(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.load_safety();
        let o = extras::get().options;
        let mut out = vec![
            mac::section_title(tr("Поле ввода", "Message field")).into_any_element(),
            mac::card(vec![
                self.option_choice("op-send", tr("Отправлять по", "Send with"), o.ctrl_enter, vec![(false, "Enter".into()), (true, "Ctrl+Enter".into())], |o, v| o.ctrl_enter = v, cx),
                self.option_toggle("op-smile", tr("Смайлики в эмодзи", "Replace emoticons"), tr("«:)» и пробел превращаются в эмодзи", "“:)” and a space turn into an emoji"), o.smileys, |o, v| o.smileys = v, cx),
                self.option_toggle("op-hints", tr("Подсказывать эмодзи", "Suggest emoji"), tr("После двоеточия и начала слова, например «:сер»", "After a colon and the start of a word, such as “:hea”"), o.emoji_hints, |o, v| o.emoji_hints = v, cx),
                self.option_toggle("op-sticker-hints", tr("Предлагать стикеры", "Suggest stickers"), tr("Когда в поле один эмодзи", "When the field has a single emoji"), o.sticker_hints, |o, v| o.sticker_hints = v, cx),
            ])
            .into_any_element(),
            mac::note(if o.ctrl_enter { tr("Enter переносит строку.", "Enter starts a new line.") } else { tr("Shift+Enter переносит строку.", "Shift+Enter starts a new line.") }).into_any_element(),
            mac::section_title(tr("Сообщения", "Messages")).into_any_element(),
            mac::card(vec![
                self.option_toggle("op-big", tr("Крупные эмодзи", "Large emoji"), tr("Одно–три эмодзи без текста показываются крупно", "One to three emoji without text are shown large"), o.big_emoji, |o, v| o.big_emoji = v, cx),
                self.page_row("op-react", tr("Быстрая реакция", "Quick reaction"), options::quick_reaction(), Sub::Reaction, cx),
            ])
            .into_any_element(),
            mac::section_title(tr("Архив", "Archive")).into_any_element(),
            self.global_card(&[
                (Flag::KeepArchived, tr("Не возвращать из архива", "Keep chats archived"), tr("Чаты со звуком остаются в архиве и после нового сообщения", "Unmuted chats stay archived after a new message")),
                (Flag::KeepFolders, tr("То же для чатов из папок", "Keep chats from folders archived"), tr("Даже если чат лежит в папке и не заглушён", "Even if the chat is in a folder and is not muted")),
                (Flag::ArchiveStrangers, tr("Незнакомых сразу в архив", "Archive and mute new chats"), tr("Новые личные чаты, группы и каналы от людей не из контактов", "New chats, groups and channels from non-contacts")),
            ], cx),
        ];
        if let Some((on, can)) = self.safety.state.sensitive {
            out.push(mac::section_title(tr("Содержимое 18+", "Sensitive content")).into_any_element());
            if can {
                out.push(
                    mac::card(vec![mac::row()
                        .id("op-18")
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| this.safety_request(safety::Request::Sensitive(!on), cx)))
                        .child(mac::label(tr("Показывать материалы 18+", "Show 18+ content"), tr("В открытых каналах, на всех ваших устройствах", "In public channels, on all your devices")))
                        .child(mac::switch(on))
                        .into_any_element()])
                    .into_any_element(),
                );
            } else {
                out.push(mac::note(tr("Для этого аккаунта Telegram не разрешает менять показ 18+ из программы.", "Telegram does not let this account change it from the program.")).into_any_element());
            }
        }
        out.push(
            mac::card(vec![mac::row()
                .id("op-drafts")
                .cursor_pointer()
                .text_color(crate::theme::c(crate::theme::RED))
                .on_click(cx.listener(|this, _, _, cx| {
                    let text = tr("Удалить все черновики? Недописанное пропадёт во всех чатах и на всех ваших устройствах.", "Delete all drafts? Unsent text will be gone from every chat on all your devices.");
                    this.ask_do(text.into(), tr("Удалить", "Delete"), |this, _, cx| this.clear_drafts(cx), cx);
                }))
                .child(mac::label(tr("Удалить все черновики", "Delete all drafts"), ""))
                .into_any_element()])
            .into_any_element(),
        );
        out.extend(self.safety_note());
        out
    }

    pub(super) fn reaction_page(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let now = options::quick_reaction();
        let same = |a: &str, b: &str| a.trim_end_matches('\u{fe0f}') == b.trim_end_matches('\u{fe0f}');
        let pills = REACTIONS
            .iter()
            .enumerate()
            .map(|(i, emoji)| {
                pill(("op-quick", i), emoji, same(emoji, &now)).text_size(px(22.)).on_click(cx.listener(move |this, _, _, cx| this.safety_request(safety::Request::Reaction(emoji.to_string()), cx)))
            })
            .collect();
        let mut out = vec![
            mac::card(vec![choice(tr("Какую ставить", "Which one to send"), pills)]).into_any_element(),
            mac::note(tr("Ставится двойным щелчком по сообщению, если в разделе «CielGram» для него выбран «Лайк». Общая с телефоном.", "Sent by a double click on a message if “Like” is chosen for it in the “CielGram” section. Shared with your phone.")).into_any_element(),
        ];
        out.extend(self.safety_note());
        out
    }

    // ---- «Данные и память» ----

    pub(super) fn load_cards(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let o = extras::get().options;
        let folder = if o.folder.is_empty() { tr("Загрузки", "Downloads").to_string() } else { options::downloads().display().to_string() };
        let mut rows = vec![
            chevron_row("op-folder", tr("Куда сохранять", "Download path"), folder).on_click(cx.listener(|this, _, _, cx| this.pick_download_folder(cx))).into_any_element(),
            self.option_toggle("op-ask", tr("Спрашивать папку для каждого файла", "Ask where to save each file"), "", o.ask_folder, |o, v| o.ask_folder = v, cx),
        ];
        if !o.folder.is_empty() {
            rows.push(
                mac::row()
                    .id("op-usual")
                    .cursor_pointer()
                    .on_click(cx.listener(|_, _, _, cx| {
                        extras::change(|e| e.options.folder.clear());
                        cx.notify();
                    }))
                    .child(mac::label(tr("Вернуть «Загрузки»", "Back to Downloads"), ""))
                    .into_any_element(),
            );
        }
        let size = |mb: u32| if mb == 0 { tr("Без предела", "Unlimited").to_string() } else { round_size(mb) };
        vec![
            mac::section_title(tr("Файлы", "Files")).into_any_element(),
            mac::card(rows).into_any_element(),
            mac::section_title(tr("Скачивать самому", "Automatic download")).into_any_element(),
            mac::card(vec![
                self.page_row("op-photos", tr("Фото и обложки видео", "Photos and video covers"), o.photos.summary(), Sub::Auto(Kind::Photos), cx),
                self.page_row("op-gifs", "GIF", o.gifs.summary(), Sub::Auto(Kind::Gifs), cx),
            ])
            .into_any_element(),
            mac::note(tr("Остальные файлы скачиваются только по щелчку.", "Other files are downloaded only when you click them.")).into_any_element(),
            mac::section_title(tr("Кэш вложений", "Media cache")).into_any_element(),
            mac::card(vec![
                self.page_row("op-cache", tr("Занято на диске", "Used space"), self.cache_usage.map_or_else(|| "…".into(), |u| fmt_size(u.total())), Sub::Cache, cx),
                self.option_choice("op-c-mb", tr("Не больше", "Limit"), o.cache_mb, CACHE_MB.iter().map(|mb| (*mb, size(*mb))).collect(), |o, v| o.cache_mb = v, cx),
                self.option_choice("op-c-days", tr("Хранить", "Keep for"), o.cache_days, CACHE_DAYS.iter().map(|d| (*d, if *d == 0 { tr("Всегда", "Forever").into() } else { safety::span(i32::from(*d)) })).collect(), |o, v| o.cache_days = v, cx),
            ])
            .into_any_element(),
            mac::note(tr("Лишнее удаляется раз в десять минут. Из Telegram ничего не пропадает: вложение скачается снова.", "Extra files are removed every ten minutes. Nothing is lost in Telegram: the file can be downloaded again.")).into_any_element(),
        ]
    }

    pub(super) fn auto_page(&self, kind: Kind, cx: &mut Context<Self>) -> (String, Vec<AnyElement>) {
        let o = extras::get().options;
        type Set = fn(&mut Options, bool);
        let (title, now, sets): (&str, Auto, [Set; 3]) = match kind {
            Kind::Photos => (tr("Фото и обложки видео", "Photos and video covers"), o.photos, [|o, v| o.photos.private = v, |o, v| o.photos.groups = v, |o, v| o.photos.channels = v]),
            Kind::Gifs => ("GIF", o.gifs, [|o, v| o.gifs.private = v, |o, v| o.gifs.groups = v, |o, v| o.gifs.channels = v]),
        };
        let mut out = vec![mac::card(vec![
            self.option_toggle("au-private", tr("В личных чатах", "In private chats"), "", now.private, sets[0], cx),
            self.option_toggle("au-groups", tr("В группах", "In groups"), "", now.groups, sets[1], cx),
            self.option_toggle("au-channels", tr("В каналах", "In channels"), "", now.channels, sets[2], cx),
        ])
        .into_any_element()];
        if kind == Kind::Gifs {
            out.push(mac::card(vec![self.option_choice("au-gif", tr("Не больше", "Up to"), o.gif_mb, GIF_MB.iter().map(|mb| (*mb, round_size(*mb))).collect(), |o, v| o.gif_mb = v, cx)]).into_any_element());
        }
        out.push(mac::note(tr("Где выключено, вложение скачивается по щелчку. Уже скачанное остаётся.", "Where it is off, a click downloads the attachment. What is already downloaded stays.")).into_any_element());
        (title.into(), out)
    }

    pub(super) fn cache_page(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(u) = self.cache_usage else { return vec![mac::note(tr("Считаем…", "Counting…")).into_any_element()] };
        let line = |name: &str, size: u64| mac::row().child(mac::label(name, "")).child(div().text_color(crate::theme::c(crate::theme::SUB)).child(fmt_size(size))).into_any_element();
        vec![
            mac::card(vec![
                line(tr("Фото и обложки", "Photos and covers"), u.photos),
                line(tr("Видео и GIF", "Videos and GIFs"), u.videos),
                line(tr("Стикеры и эмодзи", "Stickers and emoji"), u.stickers),
                line(tr("Голосовые", "Voice messages"), u.voices),
                line(tr("Прочее", "Other"), u.other),
            ])
            .into_any_element(),
            mac::card(vec![mac::row()
                .id("op-c-clear")
                .cursor_pointer()
                .text_color(crate::theme::c(crate::theme::RED))
                .on_click(cx.listener(|this, _, _, cx| {
                    let text = tr("Очистить кэш вложений? Из Telegram ничего не пропадёт, но фото и видео скачаются заново.", "Clear the media cache? Nothing is lost in Telegram, but photos and videos will be downloaded again.");
                    this.ask_do(text.into(), tr("Очистить", "Clear"), |this, _, cx| this.count_cache(true, cx), cx);
                }))
                .child(mac::label(tr("Очистить кэш", "Clear the cache"), ""))
                .into_any_element()])
            .into_any_element(),
        ]
    }

    /// Считает кэш в фоне, а с `clear` сначала очищает.
    pub(super) fn count_cache(&mut self, clear: bool, cx: &mut Context<Self>) {
        let Some(dir) = crate::tg::media_cache() else {
            self.cache_usage = Some(Default::default());
            return;
        };
        if clear {
            self.cache_usage = None;
        }
        let work = cx.background_executor().spawn(async move {
            if clear {
                options::clear_cache(&dir);
            }
            options::usage(&dir)
        });
        cx.spawn(async move |this, cx| {
            let usage = work.await;
            this.update(cx, |this, cx| {
                this.cache_usage = Some(usage);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn pick_download_folder(&mut self, cx: &mut Context<Self>) {
        let asked = crate::desktop::pick(cx, PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
        cx.spawn(async move |this, cx| {
            let Some(path) = asked.await.and_then(|mut p| p.pop()) else { return };
            this.update(cx, |_, cx| {
                extras::change(|e| e.options.folder = path.to_string_lossy().into_owned());
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Смайлик перед только что набранным пробелом становится эмодзи.
    pub(super) fn replace_smiley(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.compose.read(cx);
        let (value, cursor) = (state.value(), state.cursor());
        // Только при наборе: после отмены (Ctrl+Z) и вставки черновика текст растёт не на один знак.
        let grew = value.len() == self.typed_len + 1;
        self.typed_len = value.len();
        if !grew || !extras::option(|o| o.smileys) {
            return;
        }
        let Some((range, emoji)) = options::smiley_before(&value, cursor) else { return };
        let after = cursor - range.len() + emoji.len();
        self.compose.update(cx, |s, cx| {
            s.set_selected_range(range, cx);
            s.replace(emoji.to_string(), window, cx);
            s.set_selected_range(after..after, cx);
        });
        self.typed_len = self.compose.read(cx).value().len();
    }
}

fn refused() -> String {
    if crate::desktop::demo() { tr("В демо Windows не настраивается.", "The demo does not change Windows.") } else { tr("Windows не разрешила изменить эту настройку.", "Windows did not allow this change.") }.into()
}

/// «512 МБ», «2 ГБ»: у вариантов на выбор дробей нет.
fn round_size(mb: u32) -> String {
    fmt_size(u64::from(mb) << 20).replace([',', '.'], "|").replace("|0", "")
}
