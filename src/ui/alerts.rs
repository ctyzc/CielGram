//! Раздел «Уведомления» и его страницы: личные чаты, группы, каналы, исключения, звуки,
//! реакции и вид окошек. Общее с телефоном хранит Telegram, остальное — `alerts.json`.

use std::collections::{HashMap, HashSet};

use gpui_kit::{assets::IconName, *};

use super::{Cielgram, account::{chevron_row, small}, extras::{choice, pill}, mac, motion, settings_view::Sub};
use crate::{
    alerts::{self, Alerts, Change, Chime, Corner, Detail, Exception, From, Own, Reactions, Reply, Request, Ringtone, Whose},
    lang::tr,
    model::{ChatKind, Cmd, Happened, Msg},
    notify::{Scope, Tone},
    privacy, schedule, settings,
    theme::{self, c},
};

#[derive(Default)]
pub(super) struct State {
    /// Значения уже спрошены, пока настройки открыты.
    asked: bool,
    exceptions: HashMap<Scope, Vec<Exception>>,
    own: HashMap<Whose, Own>,
    reactions: Option<Reactions>,
    sign_up: Option<bool>,
    calls: Option<bool>,
    tones: Option<Vec<Ringtone>>,
    /// Звуки, которые уже качаются, и тот, что проиграть, когда скачается.
    fetching: HashSet<i64>,
    audition: Option<i64>,
    error: Option<String>,
    /// О каких реакциях уже сообщили: сервер повторяет их с каждой новой.
    heard: HashSet<(i64, i32, i64, String)>,
}

impl State {
    pub(super) fn settings_closed(&mut self) {
        self.asked = false;
        self.error = None;
    }

    /// Стоит ли сообщать об этом служебном событии.
    pub(super) fn wanted(&self, m: &Msg) -> bool {
        match m.about.as_ref().and_then(|a| a.happened) {
            Some(Happened::Pinned) => alerts::get().pinned,
            Some(Happened::SignedUp) => self.sign_up != Some(false),
            None => true,
        }
    }
}

fn scope_title(scope: Scope) -> &'static str {
    match scope {
        Scope::Users => tr("Личные чаты", "Private chats"),
        Scope::Groups => tr("Группы", "Groups"),
        Scope::Channels => tr("Каналы", "Channels"),
    }
}

/// Как звук из /System/Library/Sounds называется в настройках самой macOS: файлы носят старые имена.
fn mac_name(stem: &str) -> Option<&'static str> {
    const NAMES: [(&str, &str); 14] = [
        ("Basso", "Меццо"), ("Blow", "Бриз"), ("Bottle", "Галька"), ("Frog", "Пружина"), ("Funk", "Фанк"), ("Glass", "Кристалл"), ("Hero", "Героиня"),
        ("Morse", "Понг"), ("Ping", "Сонар"), ("Pop", "Пузырьки"), ("Purr", "Щипок"), ("Sosumi", "Сонуми"), ("Submarine", "Погружение"), ("Tink", "Капля"),
    ];
    NAMES.iter().find(|(file, _)| *file == stem).map(|(_, shown)| *shown)
}

/// Название своего файла. Расширение остаётся, когда без него двух не различить.
fn file_name(name: &str, all: &[String]) -> String {
    let path = std::path::Path::new(name);
    let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) else { return name.to_string() };
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    // По-английски имя файла и есть название.
    if let Some(russian) = mac_name(&stem).filter(|_| ext == "aiff").map(|russian| tr(russian, "")).filter(|shown| !shown.is_empty()) {
        return russian.to_string();
    }
    let twins = all.iter().filter(|other| std::path::Path::new(other).file_stem().is_some_and(|s| s.to_string_lossy() == stem.as_str())).count();
    if twins > 1 { format!("{stem} ({ext})") } else { stem }
}

fn chime_name(chime: &Chime) -> String {
    let windows = || tr("Как в Windows", "Windows sound").to_string();
    match chime {
        Chime::System => windows(),
        Chime::Tune(id) => crate::tunes::find(id).map_or_else(windows, |t| t.name.into()),
        Chime::File(name) => file_name(name, &alerts::own_sounds()),
    }
}

/// «Включены», «До 14:05» или «Выключены».
fn until_words(until: i32) -> String {
    let now = crate::days::now();
    match i64::from(until) {
        t if t <= now => tr("Включены", "On").into(),
        t if t - now > 400 * 86_400 => tr("Выключены", "Off").into(),
        t => tf!("Выключены до: {}", "Off until {}", schedule::when(schedule::local(t), schedule::local(now))),
    }
}

/// Своё у чата одной строкой: «Выключены · без текста · свой звук».
fn own_words(own: &Own) -> String {
    let mut parts = Vec::new();
    parts.extend(own.until.map(until_words));
    parts.extend(own.previews.map(|on| if on { tr("с текстом", "with text") } else { tr("без текста", "no text") }.to_string()));
    parts.extend(own.tone.as_ref().map(|t| if *t == Tone::None { tr("без звука", "no sound") } else { tr("свой звук", "own sound") }.to_string()));
    parts.join(" · ")
}

impl Cielgram {
    pub(super) fn alerts_request(&mut self, request: Request) {
        self.alerts.error = None;
        self.send_cmd(Cmd::Alerts(request));
    }

    pub(super) fn sub_opened(&mut self, sub: Sub) {
        match sub {
            Sub::Scope(scope) => self.alerts_request(Request::Exceptions(scope)),
            Sub::Own(whose) => {
                self.alerts_request(Request::Ask(whose));
                if self.alerts.tones.is_none() {
                    self.load_alerts();
                }
            }
            Sub::Chime => crate::chime::wake(),
            Sub::Shadow | Sub::Filters => self.account_request(crate::account::Request::Blocked),
            _ => {}
        }
    }

    fn load_alerts(&mut self) {
        // До входа спрашивать нечего.
        if matches!(self.phase, crate::model::Phase::Ready { .. }) && !std::mem::replace(&mut self.alerts.asked, true) {
            self.alerts_request(Request::Load);
            for scope in Scope::ALL {
                self.alerts_request(Request::Exceptions(scope));
            }
        }
    }

    pub(super) fn alerts_reply(&mut self, reply: Reply, cx: &mut Context<Self>) {
        match reply {
            Reply::Changed => {}
            Reply::Exceptions(scope, list) => {
                self.alerts.exceptions.insert(scope, list);
            }
            Reply::Own(whose, own) => {
                self.alerts.own.insert(whose, own);
            }
            Reply::Reactions(r) => self.alerts.reactions = Some(r),
            Reply::SignUp(on) => self.alerts.sign_up = Some(on),
            Reply::Calls(on) => self.alerts.calls = Some(on),
            Reply::Tones(list) => self.alerts.tones = Some(list),
            Reply::Tone(id, path) => {
                self.alerts.fetching.remove(&id);
                if self.alerts.audition.take_if(|a| *a == id).is_some() {
                    crate::chime::listen(Some(path), alerts::get().volume);
                }
            }
            Reply::Failed(error) => {
                self.alerts.fetching.clear();
                self.alerts.error = Some(error);
            }
        }
        cx.notify();
    }

    /// Свой звук чата скачивается заранее: к следующему уведомлению он уже здесь.
    pub(super) fn want_tone(&mut self, tone: Option<i64>) {
        if let Some(id) = tone.filter(|id| crate::tg::tone_file(*id).is_none()) {
            if self.alerts.fetching.insert(id) {
                self.send_cmd(Cmd::Alerts(Request::FetchTone(id)));
            }
        }
    }

    /// Проигрывает выбранный звук; ещё не скачанный — как только скачается.
    fn audition(&mut self, tone: &Tone) {
        let id = match tone {
            Tone::None => return,
            Tone::Ringtone(id) => *id,
            _ => return crate::chime::listen(None, alerts::get().volume),
        };
        match crate::tg::tone_file(id) {
            Some(path) => crate::chime::listen(Some(path), alerts::get().volume),
            None => {
                self.alerts.audition = Some(id);
                self.want_tone(Some(id));
            }
        }
    }

    /// На моё сообщение поставили реакцию.
    pub(super) fn reacted(&mut self, chat: i64, id: i32, who: i64, name: String, emoji: &str) {
        if self.apart.is_some() {
            return;
        }
        if !self.alerts.heard.insert((chat, id, who, emoji.to_string())) || self.focused() || !settings::notify() {
            return;
        }
        let Some(r) = self.alerts.reactions.clone() else { return };
        let contact = self.chats.iter().any(|c| c.id == who && c.kind == ChatKind::Contact);
        let muted = self.chats.iter().find(|c| c.id == chat).is_none_or(|c| c.muted);
        if r.messages == From::Nobody || (r.messages == From::Contacts && !contact) || muted || self.filters.list.borrow().shadowed(who) {
            return;
        }
        let title = self.chats.iter().find(|c| c.id == chat).map(|c| c.name.clone()).unwrap_or_default();
        let sign = if crate::reactions::custom_id(emoji).is_some() { "★" } else { emoji };
        let about = self.msgs.get(&chat).and_then(|l| l.iter().find(|m| m.id == id)).map(|m| super::short(&m.line(), 80)).filter(|t| !t.is_empty());
        let text = match about.filter(|_| r.previews) {
            Some(t) => tf!("Реакция {sign} на «{t}»", "Reacted {sign} to “{t}”"),
            None => tf!("Реакция {sign} на ваше сообщение", "Reacted {sign} to your message"),
        };
        let tone = if let Tone::Ringtone(id) = r.tone { Some(id) } else { None };
        self.want_tone(tone);
        crate::tray::post(crate::tray::Note { account: crate::tray::account(), chat, title, sender: Some(name).filter(|n| !n.is_empty() && who != chat), text, silent: r.tone == Tone::None, tone, answer: None });
    }

    // ---- число на значке ----

    pub(super) fn unread_total(&self) -> usize {
        let now = alerts::get();
        let count = crate::badges::Count { messages: now.count_messages, muted: now.count_muted };
        crate::badges::total(&self.chats, &self.mentions, count, |c| self.loud_topics(c))
    }

    pub(super) fn show_badge(&self) {
        // Счётчик ведёт главное окно.
        if self.apart.is_some() {
            return;
        }
        crate::tray::badge(self.unread_total());
    }

    // ---- карточки раздела ----

    fn alert_toggle(&self, key: &'static str, label: &str, hint: &str, on: bool, set: fn(&mut Alerts, bool), cx: &mut Context<Self>) -> AnyElement {
        mac::row()
            .id(key)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                alerts::change(|a| set(a, !on));
                this.show_badge();
                cx.notify();
            }))
            .child(mac::label(label, hint))
            .child(mac::switch(on))
            .into_any_element()
    }

    /// Переключатель того, что хранит сервер: пока он не ответил, вместо него многоточие.
    fn server_toggle(&self, key: &'static str, label: &str, hint: &str, on: Option<bool>, ask: fn(bool) -> Request, set: fn(&mut State, bool), cx: &mut Context<Self>) -> AnyElement {
        let row = mac::row().id(key).child(mac::label(label, hint));
        let Some(on) = on else { return row.child(div().text_color(c(theme::SUB)).child("…")).into_any_element() };
        row.cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                set(&mut this.alerts, !on);
                this.alerts_request(ask(!on));
                cx.notify();
            }))
            .child(mac::switch(on))
            .into_any_element()
    }

    fn sub_row(&self, key: impl Into<ElementId>, label: &str, value: String, sub: Sub, cx: &mut Context<Self>) -> AnyElement {
        chevron_row(key, label, value).on_click(cx.listener(move |this, _, _, cx| this.open_sub(sub, cx))).into_any_element()
    }

    fn alerts_error(&self) -> Option<AnyElement> {
        let error = self.alerts.error.as_ref()?;
        Some(div().px_3().text_xs().text_color(c(theme::RED)).child(tf!("Не получилось: {error}", "Failed: {error}")).into_any_element())
    }

    pub(super) fn alerts_cards(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.load_alerts();
        let now = alerts::get();
        let mut general = vec![self.toggle_row("set-notify", tr("Показывать уведомления", "Desktop notifications"), tr("Всплывающее окно о новом сообщении, когда окно не в фокусе", "A popup for a new message while the window is not focused"), settings::notify(), settings::set_notify, cx)];
        if self.accounts.list.len() > 1 {
            general.push(self.alert_toggle("al-accounts", tr("От всех аккаунтов", "From all accounts"), tr("Выключите, чтобы сообщал только открытый", "Turn off to hear only from the open one"), now.other_accounts, |a, v| a.other_accounts = v, cx));
        }
        general.push(self.toggle_row("set-flash", tr("Мигание на панели задач", "Flash the taskbar icon"), "", settings::flash(), settings::set_flash, cx));
        general.push(self.alert_toggle("al-sound", tr("Звук", "Allow sound"), "", now.sound, |a, v| a.sound = v, cx));
        if now.sound {
            general.push(self.sub_row("al-chime", tr("Звук сообщения", "Message sound"), chime_name(&now.chime), Sub::Chime, cx));
            let weak = cx.weak_entity();
            let slider = mac::slider(
                "al-volume",
                f32::from(now.volume) / 100.,
                move |at, _, cx| {
                    alerts::change(|a| a.volume = (at * 100.).round() as u8);
                    weak.update(cx, |_, cx| cx.notify()).ok();
                },
                |_, _| crate::chime::listen(None, alerts::get().volume),
            );
            general.push(mac::slider_row(tr("Громкость", "Volume"), format!("{} %", now.volume), slider));
        }
        let corner = match now.corner {
            Corner::TopLeft => tr("Слева вверху", "Top left"),
            Corner::TopRight => tr("Справа вверху", "Top right"),
            Corner::BottomLeft => tr("Слева внизу", "Bottom left"),
            Corner::BottomRight => tr("Справа внизу", "Bottom right"),
        };
        general.push(self.sub_row("al-popup", tr("Вид и место окошек", "Popup look and place"), corner.into(), Sub::Popup, cx));
        let mut out = vec![mac::card(general).into_any_element()];
        out.extend(self.alerts_error());

        if matches!(self.phase, crate::model::Phase::Ready { .. }) {
            let mut kinds: Vec<AnyElement> = Scope::ALL
                .into_iter()
                .enumerate()
                .map(|(i, scope)| {
                    let mut value = until_words(crate::tg::shared_alerts(scope).until);
                    if let Some(n) = self.alerts.exceptions.get(&scope).map(Vec::len).filter(|n| *n > 0) {
                        let word = crate::poll::plural(n as i32, ["исключение", "исключения", "исключений"], ["exception", "exceptions"]);
                        value = format!("{value}, {n} {word}");
                    }
                    self.sub_row(("al-scope", i), scope_title(scope), value, Sub::Scope(scope), cx)
                })
                .collect();
            let reactions = match self.alerts.reactions.as_ref().map(|r| r.messages) {
                None => "…",
                Some(From::Nobody) => tr("Выключены", "Off"),
                Some(From::Contacts) => tr("От контактов", "From contacts"),
                Some(From::Everybody) => tr("От всех", "From everyone"),
            };
            kinds.push(self.sub_row("al-reactions", tr("Реакции", "Reactions"), reactions.into(), Sub::Reactions, cx));
            out.push(mac::section_title(tr("Уведомления чатов", "Notifications for chats")).into_any_element());
            out.push(mac::card(kinds).into_any_element());
            out.push(mac::note(tr("Эти настройки хранит Telegram: они общие с телефоном и другими вашими устройствами.", "Telegram stores these settings: they are shared with your phone and other devices.")).into_any_element());

            out.push(mac::section_title(tr("События", "Events")).into_any_element());
            out.push(
                mac::card(vec![
                    self.server_toggle("al-joined", tr("Контакт теперь в Telegram", "Contact joined Telegram"), "", self.alerts.sign_up, Request::SignUp, |s, v| s.sign_up = Some(v), cx),
                    self.alert_toggle("al-pinned", tr("Закреплённые сообщения", "Pinned messages"), "", now.pinned, |a, v| a.pinned = v, cx),
                    self.server_toggle("al-calls", tr("Принимать звонки на этом компьютере", "Accept calls on this device"), "", self.alerts.calls, Request::Calls, |s, v| s.calls = Some(v), cx),
                ])
                .into_any_element(),
            );
        }

        out.push(mac::section_title(tr("Счётчик непрочитанного", "Badge counter")).into_any_element());
        out.push(
            mac::card(vec![
                self.extra_toggle("al-badge", tr("Показывать на значке", "Show on the icon"), tr("Число на панели задач и кружок в трее", "The number on the taskbar and the dot in the tray"), !crate::extras::tweak(|t| t.hide_badge), |e, v| e.tweaks.hide_badge = !v, cx),
                self.alert_toggle("al-muted", tr("Считать чаты без звука", "Include muted chats"), "", now.count_muted, |a, v| a.count_muted = v, cx),
                self.alert_toggle("al-messages", tr("Считать сообщения, а не чаты", "Count unread messages"), "", now.count_messages, |a, v| a.count_messages = v, cx),
                self.alert_toggle("al-folders", tr("Чаты без звука в счётчиках папок", "Include muted chats in folder counters"), "", now.folders_muted, |a, v| a.folders_muted = v, cx),
            ])
            .into_any_element(),
        );
        if matches!(self.phase, crate::model::Phase::Ready { .. }) {
            out.push(
                mac::card(vec![
                    mac::row()
                        .id("al-reset")
                        .cursor_pointer()
                        .text_color(c(theme::RED))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let text = tr("Вернуть все уведомления аккаунта к исходным? Исключения и звуки чатов пропадут и на телефоне.", "Reset all notifications of the account? Exceptions and chat sounds disappear on your phone too.").to_string();
                            this.ask_do(text, tr("Сбросить", "Reset"), |this, _, _| {
                                this.alerts.own.clear();
                                this.alerts_request(Request::ResetAll);
                            }, cx);
                        }))
                        .child(mac::label(tr("Сбросить уведомления", "Reset notifications"), ""))
                        .into_any_element(),
                ])
                .mt_4()
                .into_any_element(),
            );
        }
        out
    }

    // ---- страницы ----

    pub(super) fn alerts_page(&mut self, sub: Sub, cx: &mut Context<Self>) -> (String, Vec<AnyElement>) {
        match sub {
            Sub::Scope(scope) => (scope_title(scope).into(), self.scope_page(scope, cx)),
            Sub::Own(whose) => (self.whose_name(whose), self.own_page(whose, cx)),
            Sub::Reactions => (tr("Реакции", "Reactions").into(), self.reactions_page(cx)),
            Sub::Tone(whose) => (tr("Звук", "Sound").into(), self.tone_page(whose, cx)),
            Sub::PickException(scope) => (tr("Добавить исключение", "Add an exception").into(), self.pick_exception(scope, cx)),
            Sub::Chime => (tr("Звук сообщения", "Message sound").into(), self.chime_page(cx)),
            _ => (tr("Окошки уведомлений", "Popups").into(), self.popup_page(cx)),
        }
    }

    fn whose_name(&self, whose: Whose) -> String {
        let chat_name = |chat: i64| {
            let known = self.chats.iter().find(|c| c.id == chat).map(|c| privacy::chat_name(privacy::on(), c));
            let listed = || self.alerts.exceptions.values().flatten().find(|e| e.chat == chat).map(|e| e.name.clone());
            known.or_else(listed).filter(|n| !n.is_empty()).unwrap_or_else(|| tr("Чат", "Chat").into())
        };
        match whose {
            Whose::Scope(scope) => scope_title(scope).into(),
            Whose::Chat(chat) => chat_name(chat),
            Whose::Topic(chat, topic) => self.topic_name(chat, topic).unwrap_or_else(|| chat_name(chat)),
        }
    }

    fn tone_name(&self, tone: &Tone) -> String {
        match tone {
            Tone::Default => tr("Обычный", "Default").into(),
            Tone::None => tr("Без звука", "No sound").into(),
            Tone::Local(title, _) => tf!("{title} (с телефона)", "{title} (from the phone)"),
            Tone::Ringtone(id) => self.alerts.tones.iter().flatten().find(|t| t.id == *id).map_or_else(|| tr("Свой", "Custom").into(), |t| t.title.clone()),
        }
    }

    fn set_alert(&mut self, whose: Whose, change: Change, cx: &mut Context<Self>) {
        self.alerts_request(Request::Set(whose, change));
        cx.notify();
    }

    fn scope_page(&mut self, scope: Scope, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let now = crate::tg::shared_alerts(scope);
        let whose = Whose::Scope(scope);
        let on = i64::from(now.until) <= crate::days::now();
        let toggle = |id: &'static str, label: &str, on: bool, change: Change, cx: &mut Context<Self>| {
            mac::row()
                .id(id)
                .cursor_pointer()
                .on_click(cx.listener(move |this, click, _, cx| {
                    if !motion::repeated(click) {
                        this.set_alert(whose, change.clone(), cx);
                    }
                }))
                .child(mac::label(label, ""))
                .child(mac::switch(on))
                .into_any_element()
        };
        let mut main = vec![toggle("al-on", tr("Показывать уведомления", "Show notifications"), on, Change::Until(Some(if on { i32::MAX } else { 0 })), cx)];
        if on {
            main.push(toggle("al-preview", tr("Показывать текст", "Show text"), now.previews, Change::Previews(Some(!now.previews)), cx));
            main.push(self.sub_row("al-tone", tr("Звук", "Sound"), self.tone_name(&now.tone), Sub::Tone(Some(whose)), cx));
        }
        let mut out = vec![mac::card(main).into_any_element()];
        out.extend(self.alerts_error());
        out.push(mac::section_title(tr("Исключения", "Exceptions")).into_any_element());
        let mut rows = vec![mac::row()
            .id("al-add")
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.account.search.update(cx, |s, cx| s.set_value("", window, cx));
                this.open_sub(Sub::PickException(scope), cx);
            }))
            .child(mac::label(tr("Добавить исключение", "Add an exception"), ""))
            .child(mac::icon(IconName::Plus, 16., theme::SUB))
            .into_any_element()];
        let list = self.alerts.exceptions.get(&scope).cloned();
        for (i, e) in list.iter().flatten().enumerate() {
            let chat = e.chat;
            let name = self.whose_name(Whose::Chat(chat));
            let picture = self.avatars.get(&chat).cloned();
            rows.push(
                mac::row()
                    .id(("al-exception", i))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.open_sub(Sub::Own(Whose::Chat(chat)), cx)))
                    .child(mac::avatar(chat, &name, picture, 32.))
                    .child(mac::label(&name, &own_words(&e.own)))
                    .child(small(("al-drop", i), tr("Убрать", "Remove"), theme::SUB).on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.set_alert(Whose::Chat(chat), Change::Reset, cx);
                    })))
                    .into_any_element(),
            );
        }
        if list.is_none() {
            rows.push(mac::row().child(mac::label(tr("Загрузка…", "Loading…"), "")).into_any_element());
        }
        out.push(mac::card(rows).into_any_element());
        let chats: Vec<i64> = list.iter().flatten().map(|e| e.chat).collect();
        if chats.len() > 1 {
            out.push(
                mac::card(vec![mac::row()
                    .id("al-forget")
                    .cursor_pointer()
                    .text_color(c(theme::RED))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let chats = chats.clone();
                        let text = tf!("Убрать все исключения ({})? Эти чаты будут уведомлять, как остальные.", "Remove all exceptions ({})? These chats will notify like the rest.", chats.len());
                        this.ask_do(text, tr("Убрать", "Remove"), move |this, _, _| this.alerts_request(Request::Forget(scope, chats.clone())), cx);
                    }))
                    .child(mac::label(tr("Убрать все исключения", "Remove all exceptions"), ""))
                    .into_any_element()])
                .into_any_element(),
            );
        }
        out
    }

    fn pick_exception(&mut self, scope: Scope, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let query = self.account.search.read(cx).value().to_lowercase();
        let taken: HashSet<i64> = self.alerts.exceptions.get(&scope).into_iter().flatten().map(|e| e.chat).collect();
        let found: Vec<(i64, String)> = self
            .chats
            .iter()
            .filter(|ch| Scope::of(ch.kind) == scope && !taken.contains(&ch.id) && ch.name.to_lowercase().contains(&query))
            .take(100)
            .map(|ch| (ch.id, privacy::chat_name(privacy::on(), ch)))
            .collect();
        let mut out = vec![mac::capsule().px_3().py_1().child(mac::plain(&self.account.search)).into_any_element()];
        if found.is_empty() {
            out.push(mac::note(tr("Ничего не найдено", "Nothing found")).into_any_element());
            return out;
        }
        let rows = found
            .into_iter()
            .enumerate()
            .map(|(i, (chat, name))| {
                mac::row()
                    .id(("al-pick", i))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.settings_sub.pop();
                        this.open_sub(Sub::Own(Whose::Chat(chat)), cx);
                    }))
                    .child(mac::avatar(chat, &name, self.avatars.get(&chat).cloned(), 32.))
                    .child(mac::label(&name, ""))
                    .into_any_element()
            })
            .collect();
        out.push(mac::card(rows).into_any_element());
        out
    }

    /// Уведомления одного чата или темы. «Как у всех» убирает свою настройку.
    fn own_page(&mut self, whose: Whose, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(own) = self.alerts.own.get(&whose).cloned() else {
            return self.alerts_error().into_iter().chain([mac::note(tr("Загрузка…", "Loading…")).into_any_element()]).collect();
        };
        let muted = own.until.map(|t| i64::from(t) > crate::days::now());
        let choices = |key: &'static str, list: Vec<(String, bool, Change)>, cx: &mut Context<Self>| -> Vec<Stateful<Div>> {
            list.into_iter()
                .enumerate()
                .map(|(i, (name, chosen, change))| pill((key, i), &name, chosen).on_click(cx.listener(move |this, _, _, cx| this.set_alert(whose, change.clone(), cx))))
                .collect()
        };
        let common = || if matches!(whose, Whose::Topic(..)) { tr("Как в группе", "As in the group") } else { tr("Как у всех", "As usual") }.to_string();
        let sound = choices(
            "al-own",
            vec![(common(), own.until.is_none(), Change::Until(None)), (tr("Включены", "On").into(), muted == Some(false), Change::Until(Some(0))), (tr("Выключены", "Off").into(), muted == Some(true), Change::Until(Some(i32::MAX)))],
            cx,
        );
        let previews = choices(
            "al-own-text",
            vec![(common(), own.previews.is_none(), Change::Previews(None)), (tr("Показывать", "Show").into(), own.previews == Some(true), Change::Previews(Some(true))), (tr("Скрывать", "Hide").into(), own.previews == Some(false), Change::Previews(Some(false)))],
            cx,
        );
        let label = match own.until {
            Some(t) if muted == Some(true) => tf!("Уведомления: {}", "Notifications: {}", until_words(t).to_lowercase()),
            _ => tr("Уведомления", "Notifications").into(),
        };
        let mut out = vec![
            mac::card(vec![
                choice(&label, sound),
                choice(tr("Текст сообщения", "Message text"), previews),
                self.sub_row("al-own-tone", tr("Звук", "Sound"), own.tone.as_ref().map_or_else(common, |t| self.tone_name(t)), Sub::Tone(Some(whose)), cx),
            ])
            .into_any_element(),
        ];
        out.extend(self.alerts_error());
        if own != Own::default() {
            out.push(
                mac::card(vec![mac::row()
                    .id("al-own-reset")
                    .cursor_pointer()
                    .text_color(c(theme::RED))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_alert(whose, Change::Reset, cx)))
                    .child(mac::label(tr("Убрать свои настройки", "Remove own settings"), ""))
                    .into_any_element()])
                .into_any_element(),
            );
        }
        out
    }

    fn set_reactions_alerts(&mut self, edit: impl FnOnce(&mut Reactions), cx: &mut Context<Self>) {
        if let Some(r) = &mut self.alerts.reactions {
            edit(r);
            let r = r.clone();
            self.alerts_request(Request::Reactions(r));
        }
        cx.notify();
    }

    fn reactions_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(r) = self.alerts.reactions.clone() else {
            return self.alerts_error().into_iter().chain([mac::note(tr("Загрузка…", "Loading…")).into_any_element()]).collect();
        };
        let from = |key: &'static str, now: From, set: fn(&mut Reactions, From), cx: &mut Context<Self>| -> Vec<Stateful<Div>> {
            [(From::Nobody, tr("Ни от кого", "Nobody")), (From::Contacts, tr("От контактов", "Contacts")), (From::Everybody, tr("От всех", "Everyone"))]
                .into_iter()
                .enumerate()
                .map(|(i, (who, name))| pill((key, i), name, now == who).on_click(cx.listener(move |this, _, _, cx| this.set_reactions_alerts(|r| set(r, who), cx))))
                .collect()
        };
        let messages = from("al-r-messages", r.messages, |r, v| r.messages = v, cx);
        let stories = from("al-r-stories", r.stories, |r, v| r.stories = v, cx);
        let votes = from("al-r-votes", r.votes, |r, v| r.votes = v, cx);
        let mut out = vec![
            mac::card(vec![
                choice(tr("На мои сообщения", "To my messages"), messages),
                choice(tr("На мои истории", "To my stories"), stories),
                choice(tr("Голоса в моих опросах", "Votes in my polls"), votes),
                mac::row()
                    .id("al-r-text")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.set_reactions_alerts(|r| r.previews = !r.previews, cx)))
                    .child(mac::label(tr("Показывать текст сообщения", "Show the message text"), ""))
                    .child(mac::switch(r.previews))
                    .into_any_element(),
                self.sub_row("al-r-tone", tr("Звук", "Sound"), self.tone_name(&r.tone), Sub::Tone(None), cx),
            ])
            .into_any_element(),
            mac::note(tr("Настройка общая с телефоном. На этом компьютере окошки появляются о реакциях на сообщения; об историях и голосах сообщает телефон.", "This setting is shared with your phone. On this computer popups appear for reactions to messages; your phone reports stories and votes.")).into_any_element(),
        ];
        out.extend(self.alerts_error());
        out
    }

    fn tone_page(&mut self, whose: Option<Whose>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        // `None` — «как у всех», есть только у чата и темы.
        let (chosen, inherits): (Option<Tone>, bool) = match whose {
            None => (self.alerts.reactions.as_ref().map(|r| r.tone.clone()), false),
            Some(Whose::Scope(scope)) => (Some(crate::tg::shared_alerts(scope).tone), false),
            Some(one) => (self.alerts.own.get(&one).and_then(|o| o.tone.clone()), true),
        };
        let mut list: Vec<Option<Tone>> = Vec::new();
        if inherits {
            list.push(None);
        }
        list.extend([Some(Tone::Default), Some(Tone::None)]);
        list.extend(chosen.iter().filter(|t| matches!(t, Tone::Local(..))).cloned().map(Some));
        list.extend(self.alerts.tones.iter().flatten().map(|t| Some(Tone::Ringtone(t.id))));
        let rows = list
            .into_iter()
            .enumerate()
            .map(|(i, tone)| {
                let name = tone.as_ref().map_or_else(|| if matches!(whose, Some(Whose::Topic(..))) { tr("Как в группе", "As in the group") } else { tr("Как у всех", "As usual") }.to_string(), |t| self.tone_name(t));
                let custom = if let Some(Tone::Ringtone(id)) = tone { Some(id) } else { None };
                mac::check_row(("al-tone", i), &name, tone == chosen)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(tone) = &tone {
                            this.audition(tone);
                        }
                        match (whose, tone.clone()) {
                            (None, Some(tone)) => this.set_reactions_alerts(|r| r.tone = tone, cx),
                            (None, None) => {}
                            (Some(whose), tone) => this.set_alert(whose, Change::Tone(tone), cx),
                        }
                    }))
                    .children(custom.map(|id| {
                        mac::icon_button_id(("al-tone-drop", i), IconName::Trash).on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            let text = tr("Удалить этот звук? Он пропадёт на всех ваших устройствах.", "Delete this sound? It disappears from all your devices.").to_string();
                            this.ask_do(text, tr("Удалить", "Delete"), move |this, _, _| this.alerts_request(Request::RemoveTone(id)), cx);
                        }))
                    }))
                    .into_any_element()
            })
            .collect();
        let mut out = vec![mac::card(rows).into_any_element()];
        out.extend(self.alerts_error());
        out.push(
            mac::card(vec![mac::row()
                .id("al-tone-add")
                .cursor_pointer()
                .on_click(cx.listener(|_, _, _, cx| {
                    let asked = crate::desktop::pick(cx, PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
                    cx.spawn(async move |this, cx| {
                        let Some(path) = asked.await.and_then(|mut p| p.pop()) else { return };
                        this.update(cx, |this, cx| {
                            this.alerts_request(Request::AddTone(path));
                            cx.notify();
                        })
                        .ok();
                    })
                    .detach();
                }))
                .child(mac::label(tr("Загрузить звук…", "Upload a sound…"), tr("MP3 или OGG до 5 секунд и 300 КБ. Появится и на телефоне", "MP3 or OGG up to 5 seconds and 300 KB. It appears on your phone too")))
                .child(mac::icon(IconName::Upload, 16., theme::SUB))
                .into_any_element()])
            .into_any_element(),
        );
        out
    }

    /// Звук уведомлений на этом компьютере: щелчок по строке выбирает и проигрывает.
    fn chime_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut chosen = alerts::get().chime;
        // Звук из прежнего набора: играет и отмечен звук Windows.
        if matches!(&chosen, Chime::Tune(id) if crate::tunes::find(id).is_none()) {
            chosen = Chime::System;
        }
        let row = |key: ElementId, name: String, chime: Chime, cx: &mut Context<Self>| {
            mac::check_row(key, &name, chime == chosen).on_click(cx.listener(move |this, _, _, cx| {
                crate::chime::preview(&chime, alerts::get().volume);
                alerts::change(|a| a.chime = chime.clone());
                this.alerts.error = None;
                cx.notify();
            }))
        };
        let mut built = vec![row("al-chime-system".into(), chime_name(&Chime::System), Chime::System, cx).into_any_element()];
        built.extend(crate::tunes::ALL.iter().enumerate().map(|(i, t)| row(("al-chime", i).into(), t.name.into(), Chime::Tune(t.id.into()), cx).into_any_element()));
        let add = |key: &'static str, label: &str, hint: &str, folder: bool, cx: &mut Context<Self>| {
            mac::row()
                .id(key)
                .cursor_pointer()
                .on_click(cx.listener(move |_, _, _, cx| {
                    let asked = crate::desktop::pick(cx, PathPromptOptions { files: !folder, directories: folder, multiple: !folder, prompt: None });
                    cx.spawn(async move |this, cx| {
                        let Some(paths) = asked.await else { return };
                        this.update(cx, |this, cx| {
                            if folder {
                                this.add_sounds(&paths.iter().flat_map(|p| alerts::sounds_in(p)).collect::<Vec<_>>(), false);
                            } else {
                                this.add_sounds(&paths, true);
                            }
                            cx.notify();
                        })
                        .ok();
                    })
                    .detach();
                }))
                .child(mac::label(label, hint))
                .child(mac::icon(IconName::Upload, 16., theme::SUB))
                .into_any_element()
        };
        // Кнопки сверху: под сотней добавленных звуков их пришлось бы искать.
        let mut own = vec![
            add("al-chime-add", tr("Добавить файлы…", "Add files…"), tr("WAV, MP3, OGG, FLAC, M4A, AIFF, CAF", "WAV, MP3, OGG, FLAC, M4A, AIFF, CAF"), false, cx),
            add("al-chime-folder", tr("Добавить папку…", "Add a folder…"), tr("Все звуки из неё, например скопированные с Mac", "Every sound in it, for example copied from a Mac"), true, cx),
        ];
        let names = alerts::own_sounds();
        let mut shown: Vec<(String, String)> = names.iter().map(|n| (file_name(n, &names), n.clone())).collect();
        shown.sort_by_key(|(title, _)| title.to_lowercase());
        own.extend(shown.into_iter().enumerate().map(|(i, (title, name))| {
            row(("al-chime-own", i).into(), title, Chime::File(name.clone()), cx)
                .child(mac::icon_button_id(("al-chime-drop", i), IconName::Trash).on_click(cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    alerts::remove_sound(&name);
                    cx.notify();
                })))
                .into_any_element()
        }));
        let mut out = vec![mac::card(built).into_any_element()];
        out.push(mac::section_title(tr("Свои звуки", "Your sounds")).into_any_element());
        out.push(mac::card(own).into_any_element());
        out.extend(self.alerts_error());
        out.push(mac::note(tr("Этот звук только для этого компьютера. Чат, которому в Telegram задан свой звук, играет его.", "This sound is for this computer only. A chat with its own sound in Telegram plays that one.")).into_any_element());
        out.push(mac::note(tr("Встроенные звуки: Ubuntu Touch (Canonical, Mauricio Duarte) и Ubuntu Yaru (Mads Rosendahl), лицензии Creative Commons.", "Built-in sounds: Ubuntu Touch (Canonical, Mauricio Duarte) and Ubuntu Yaru (Mads Rosendahl), Creative Commons licences.")).into_any_element());
        out
    }

    /// `choose` — выбрать последний добавленный; целая папка выбор не меняет.
    fn add_sounds(&mut self, paths: &[std::path::PathBuf], choose: bool) {
        self.alerts.error = None;
        let (mut last, mut failed) = (None, 0);
        for path in paths {
            match alerts::add_sound(path) {
                Ok(name) => last = Some(name),
                Err(e) => {
                    failed += 1;
                    let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.alerts.error = Some(format!("{file}: {e}"));
                }
            }
        }
        if paths.is_empty() {
            self.alerts.error = Some(tr("в этой папке нет звуков", "no sounds in this folder").into());
        } else if failed > 1 {
            let why = self.alerts.error.take().unwrap_or_default();
            self.alerts.error = Some(tf!("не открылось файлов: {failed}, последний — {why}", "{failed} files could not be opened, the last one: {why}"));
        }
        if let Some(name) = last.filter(|_| choose) {
            let chime = Chime::File(name);
            crate::chime::preview(&chime, alerts::get().volume);
            alerts::change(|a| a.chime = chime);
        }
    }

    fn popup_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let now = alerts::get();
        fn set<T: Copy + PartialEq + 'static>(key: &'static str, now: T, list: &[(T, String)], edit: fn(&mut Alerts, T), cx: &mut Context<Cielgram>) -> Vec<Stateful<Div>> {
            list.iter()
                .enumerate()
                .map(|(i, (value, name))| {
                    let value = *value;
                    pill((key, i), name, now == value).on_click(cx.listener(move |_, _, _, cx| {
                        alerts::change(|a| edit(a, value));
                        cx.notify();
                    }))
                })
                .collect()
        }
        let detail = set(
            "al-detail",
            now.detail,
            &[(Detail::NameAndText, tr("Имя и текст", "Name and text").into()), (Detail::Name, tr("Только имя", "Name only").into()), (Detail::Nothing, tr("Ничего", "Nothing").into())],
            |a, v| a.detail = v,
            cx,
        );
        let corner = set(
            "al-corner",
            now.corner,
            &[(Corner::TopLeft, tr("Слева вверху", "Top left").into()), (Corner::TopRight, tr("Справа вверху", "Top right").into()), (Corner::BottomLeft, tr("Слева внизу", "Bottom left").into()), (Corner::BottomRight, tr("Справа внизу", "Bottom right").into())],
            |a, v| a.corner = v,
            cx,
        );
        let counts: Vec<(u8, String)> = (1..=alerts::MAX_COUNT).map(|n| (n, n.to_string())).collect();
        let count = set("al-count", now.count, &counts, |a, v| a.count = v, cx);
        let mut rows = vec![choice(tr("Что показывать", "What to show"), detail), choice(tr("Место на экране", "Place on the screen"), corner), choice(tr("Сколько окошек разом", "Popups at once"), count)];
        let screens = cx.displays().len();
        if screens > 1 {
            let list: Vec<(u8, String)> = (0..screens.min(8) as u8).map(|n| (n, if n == 0 { tr("Основной", "Main").into() } else { (n + 1).to_string() })).collect();
            let display = set("al-display", now.display, &list, |a, v| a.display = v, cx);
            rows.push(choice(tr("Экран", "Display"), display));
        }
        rows.push(self.alert_toggle("al-full", tr("Поверх игр и видео на весь экран", "Over full-screen games and video"), tr("Обычно в это время окошки молчат", "Popups usually stay quiet then"), now.over_fullscreen, |a, v| a.over_fullscreen = v, cx));
        let test = mac::row()
            .id("al-test")
            .cursor_pointer()
            .on_click(|_, _, _| {
                crate::tray::notify(0, "CielGram", tr("Так выглядит уведомление", "This is how a notification looks"));
            })
            .child(mac::label(tr("Показать пример", "Show an example"), ""))
            .child(mac::icon(IconName::Bell, 16., theme::SUB))
            .into_any_element();
        vec![mac::card(rows).into_any_element(), mac::card(vec![test]).into_any_element()]
    }
}
