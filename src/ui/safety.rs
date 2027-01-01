//! Страницы настроек аккаунта, которые хранит Telegram: автоудаление, сайты, облачный пароль.

use gpui_kit::{
    assets::IconName,
    component::input::{InputEvent, InputState},
    *,
};

use super::{Cielgram, account::small, mac, motion, settings_view::Sub};
use crate::{
    lang::tr,
    model::{Cmd, Phase, fmt_date},
    passcode, privacy,
    safety::{self, ACCOUNT_DAYS, Flag, HISTORY, Reply, Request, SESSION_DAYS, history_title, span},
    theme::{self, c},
};

pub(super) struct Safety {
    pub state: safety::State,
    /// Нынешний пароль, новый, он же ещё раз, подсказка, почта, код из письма.
    fields: [Entity<InputState>; 6],
    /// Код-пароль: нынешний, новый, ещё раз.
    codes: [Entity<InputState>; 3],
    code_note: Option<String>,
}

const OLD: usize = 0;
const NEW: usize = 1;
const AGAIN: usize = 2;
const HINT: usize = 3;
const EMAIL: usize = 4;
const CODE: usize = 5;

impl Safety {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Cielgram>) -> Self {
        let mut field = |hint: &str, masked: bool| {
            let hint = hint.to_string();
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint).masked(masked));
            cx.subscribe(&input, |this: &mut Cielgram, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.safety.code_note = None;
                    cx.notify();
                }
            })
            .detach();
            input
        };
        Self {
            state: Default::default(),
            fields: [
                field(tr("Нынешний пароль", "Current password"), true),
                field(tr("Новый пароль", "New password"), true),
                field(tr("Новый пароль ещё раз", "New password again"), true),
                field(tr("Подсказка (не сам пароль)", "Hint (not the password itself)"), false),
                field(tr("Почта для восстановления", "Recovery email"), false),
                field(tr("Код из письма", "Code from the email"), false),
            ],
            codes: [
                field(tr("Нынешний код-пароль", "Current passcode"), true),
                field(tr("Новый код-пароль", "New passcode"), true),
                field(tr("Ещё раз", "Again"), true),
            ],
            code_note: None,
        }
    }

    pub(super) fn settings_closed(&mut self) {
        self.state.asked = false;
        self.state.note = None;
    }
}

impl Cielgram {
    pub(super) fn safety_request(&mut self, request: Request, cx: &mut Context<Self>) {
        self.safety.state.note = None;
        let _ = self.tg.cmds.send(Cmd::Safety(request));
        cx.notify();
    }

    pub(super) fn load_safety(&mut self) {
        if matches!(self.phase, Phase::Ready { .. }) && !std::mem::replace(&mut self.safety.state.asked, true) {
            let _ = self.tg.cmds.send(Cmd::Safety(Request::Load));
        }
    }

    pub(super) fn safety_reply(&mut self, reply: Reply, window: &mut Window, cx: &mut Context<Self>) {
        // Пароль принят: в полях его больше не держим.
        if matches!(reply, Reply::Done(_)) {
            self.wipe_fields(window, cx);
        }
        self.safety.state.apply(reply);
        cx.notify();
    }

    fn wipe_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for input in self.safety.fields.iter().chain(&self.safety.codes).cloned().collect::<Vec<_>>() {
            input.update(cx, |s, cx| s.set_value("", window, cx));
        }
    }

    pub(super) fn clear_drafts(&mut self, cx: &mut Context<Self>) {
        self.drafts = Default::default();
        self.forum.drafts = Default::default();
        self.safety_request(Request::ClearDrafts, cx);
    }

    /// Последний отказ сервера или «готово».
    pub(super) fn safety_note(&self) -> Option<AnyElement> {
        let (good, text) = self.safety.state.note.as_ref()?;
        let text = if *good { text.clone() } else { tf!("Не получилось: {text}", "Failed: {text}") };
        Some(div().px_3().text_xs().text_color(c(if *good { theme::SUB } else { theme::RED })).child(text).into_any_element())
    }

    /// Переключатели, которые сервер хранит одним набором.
    pub(super) fn global_card(&self, items: &[(Flag, &str, &str)], cx: &mut Context<Self>) -> AnyElement {
        let Some(now) = self.safety.state.global else { return mac::note(tr("Загрузка…", "Loading…")).into_any_element() };
        let rows = items
            .iter()
            .map(|(flag, label, hint)| {
                let (flag, on) = (*flag, now.has(*flag));
                mac::row()
                    .id(("sf-flag", flag as usize))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.safety_request(Request::Global(flag, !on), cx)))
                    .child(mac::label(label, hint))
                    .child(mac::switch(on))
                    .into_any_element()
            })
            .collect();
        mac::card(rows).into_any_element()
    }

    /// «Вход и безопасность» в разделе «Конфиденциальность».
    pub(super) fn security_cards(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lock = if passcode::on() { tr("Включён", "On") } else { tr("Выключен", "Off") };
        let mut rows = vec![self.page_row("sf-lock", tr("Код-пароль", "Passcode lock"), lock.into(), Sub::Lock, cx)];
        if matches!(self.phase, Phase::Ready { .. }) {
            self.load_safety();
            let s = &self.safety.state;
            let dots = || "…".to_string();
            let password = s.password.as_ref().map_or_else(dots, |p| if p.waiting.is_some() { tr("Ждёт код из письма", "Waiting for the code") } else if p.on { tr("Включён", "On") } else { tr("Выключен", "Off") }.into());
            let history = s.history.map_or_else(dots, history_title);
            let sites = s.sites.as_ref().map_or_else(dots, |l| l.len().to_string());
            rows.push(self.page_row("sf-pass", tr("Облачный пароль", "Two-step verification"), password, Sub::Password, cx));
            rows.push(self.page_row("sf-ttl", tr("Автоудаление сообщений", "Auto-delete messages"), history, Sub::History, cx));
            rows.push(self.page_row("sf-sites", tr("Сайты", "Websites"), sites, Sub::Sites, cx));
        }
        vec![mac::section_title(tr("Безопасность", "Security")).into_any_element(), mac::card(rows).into_any_element()]
    }

    /// Незнакомцы, подсказки, данные и срок аккаунта: в конце раздела.
    pub(super) fn data_cards(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if !matches!(self.phase, Phase::Ready { .. }) {
            return Vec::new();
        }
        let mut out = vec![
            mac::section_title(tr("С Telegram Premium", "With Telegram Premium")).into_any_element(),
            self.global_card(&[
                (Flag::HideReadTime, tr("Скрывать время прочтения", "Hide read time"), tr("Собеседник не узнает, когда вы прочитали. Вам его время тоже не покажут", "Others will not see when you read. You will not see theirs either")),
                (Flag::OnlyPremium, tr("Писать могут контакты и Premium", "Messages from contacts and Premium only"), ""),
            ], cx),
        ];
        let s = &self.safety.state;
        let frequent = s.frequent;
        let account = s.account_days.map_or_else(|| "…".into(), span);
        let mut rows = Vec::new();
        if let Some(on) = frequent {
            rows.push(
                mac::row()
                    .id("sf-top")
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if on {
                            this.ask_do(tr("Выключить частые контакты? Telegram забудет, с кем вы общаетесь чаще.", "Turn off frequent contacts? Telegram will forget whom you talk to most.").into(), tr("Выключить", "Turn off"), |this, _, cx| this.safety_request(Request::Frequent(false), cx), cx);
                        } else {
                            this.safety_request(Request::Frequent(true), cx);
                        }
                    }))
                    .child(mac::label(tr("Частые контакты", "Frequent contacts"), tr("Люди над списком при поиске", "People above the list when you search")))
                    .child(mac::switch(on))
                    .into_any_element(),
            );
        }
        let mut wipe = |key: &'static str, label: &str, question: &'static str, request: Request| {
            rows.push(
                mac::row()
                    .id(key)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let request = request.clone();
                        this.ask_do(question.into(), tr("Удалить", "Delete"), move |this, _, cx| this.safety_request(request.clone(), cx), cx);
                    }))
                    .child(mac::label(label, ""))
                    .child(mac::icon(IconName::ChevronRight, 15., theme::SUB))
                    .into_any_element(),
            );
        };
        wipe("sf-contacts", tr("Удалить загруженные контакты", "Delete synced contacts"), tr("Удалить с серверов Telegram номера, загруженные из телефонной книги? Телефон загрузит их снова, если там включена синхронизация.", "Delete the numbers uploaded from your address book from Telegram servers? The phone will upload them again if syncing is on there."), Request::ForgetContacts);
        wipe("sf-pay", tr("Удалить данные об оплате и доставке", "Clear payment and shipping info"), tr("Удалить сохранённые в Telegram карты и адреса доставки?", "Delete the cards and shipping addresses saved in Telegram?"), Request::ForgetPayments);
        out.push(mac::section_title(tr("Данные", "Data")).into_any_element());
        out.push(mac::card(rows).into_any_element());
        out.push(mac::card(vec![self.page_row("sf-days", tr("Удалить аккаунт, если не заходить", "Delete my account if away for"), account, Sub::AccountDays, cx)]).into_any_element());
        out.extend(self.safety_note());
        out
    }

    /// Выбор срока из списка.
    fn days_card(&self, key: &'static str, list: Vec<(i32, String)>, now: Option<i32>, request: fn(i32) -> Request, cx: &mut Context<Self>) -> AnyElement {
        let rows = list
            .into_iter()
            .enumerate()
            .map(|(i, (value, name))| {
                mac::check_row((key, i), &name, now == Some(value))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if now != Some(value) {
                            this.safety_request(request(value), cx);
                        }
                    }))
                    .into_any_element()
            })
            .collect();
        mac::card(rows).into_any_element()
    }

    /// Через сколько завершаются забытые сеансы: на странице устройств.
    pub(super) fn session_days_card(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.load_safety();
        let list = SESSION_DAYS.iter().map(|d| (*d, span(*d))).collect();
        let now = self.safety.state.session_days;
        vec![mac::section_title(tr("Завершать сеанс, если он не активен", "Terminate a session if inactive for")).into_any_element(), self.days_card("sf-sess", list, now, Request::SessionDays, cx)]
    }

    pub(super) fn safety_page(&mut self, sub: Sub, cx: &mut Context<Self>) -> (String, Vec<AnyElement>) {
        let (title, mut out) = match sub {
            Sub::History => {
                let list = HISTORY.iter().map(|s| (*s, history_title(*s))).collect();
                let card = self.days_card("sf-hist", list, self.safety.state.history, Request::History, cx);
                (tr("Автоудаление сообщений", "Auto-delete messages"), vec![card, mac::note(tr("Действует в новых чатах, которые начнёте вы: сообщения сами пропадут у обоих. Старые чаты не меняются.", "Applies to new chats you start: messages disappear for both sides. Existing chats do not change.")).into_any_element()])
            }
            Sub::AccountDays => {
                let list = ACCOUNT_DAYS.iter().map(|d| (*d, span(*d))).collect();
                let card = self.days_card("sf-acc", list, self.safety.state.account_days, Request::AccountDays, cx);
                (tr("Удаление аккаунта", "Account deletion"), vec![card, mac::note(tr("Если за это время вы ни разу не зайдёте ни с одного устройства, Telegram удалит аккаунт со всеми сообщениями и контактами.", "If you do not come online from any device for this long, Telegram deletes the account with all messages and contacts.")).into_any_element()])
            }
            Sub::Sites => (tr("Сайты", "Websites"), self.sites_page(cx)),
            Sub::Lock => (tr("Код-пароль", "Passcode lock"), self.lock_page(cx)),
            _ => (tr("Облачный пароль", "Two-step verification"), self.password_page(cx)),
        };
        out.extend(self.safety_note());
        (title.into(), out)
    }

    fn sites_page(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(list) = &self.safety.state.sites else { return vec![mac::note(tr("Загрузка…", "Loading…")).into_any_element()] };
        if list.is_empty() {
            return vec![mac::note(tr("Через Telegram вы не вошли ни на один сайт.", "You have not logged in to any website with Telegram.")).into_any_element()];
        }
        let hide = privacy::on();
        let rows = list
            .iter()
            .enumerate()
            .map(|(i, site)| {
                let hash = site.hash;
                let mut hint = vec![site.bot.clone(), site.device.clone()];
                if !hide {
                    hint.push(site.place.clone());
                }
                hint.push(fmt_date(site.active));
                let hint = hint.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
                mac::row()
                    .child(mac::label(&site.domain, &hint))
                    .child(small(("sf-site", i), tr("Отключить", "Disconnect"), theme::SUB).on_click(cx.listener(move |this, click, _, cx| {
                        if !motion::repeated(click) {
                            this.safety_request(Request::EndSite(hash), cx);
                        }
                    })))
                    .into_any_element()
            })
            .collect();
        vec![
            mac::card(rows).into_any_element(),
            mac::card(vec![mac::row()
                .id("sf-sites-all")
                .cursor_pointer()
                .text_color(c(theme::RED))
                .on_click(cx.listener(|this, _, _, cx| this.ask_do(tr("Отключить все сайты? На каждом придётся войти заново.", "Disconnect all websites? You will have to log in to each again.").into(), tr("Отключить", "Disconnect"), |this, _, cx| this.safety_request(Request::EndSites, cx), cx)))
                .child(mac::label(tr("Отключить все", "Disconnect all"), ""))
                .into_any_element()])
            .into_any_element(),
        ]
    }

    fn text_of(&self, i: usize, cx: &App) -> String {
        self.safety.fields[i].read(cx).value().to_string()
    }

    /// Почему такой пароль не отправить; `None` — можно.
    fn password_problem(&self, on: bool, cx: &App) -> Option<&'static str> {
        let [old, new, again, hint, email] = [OLD, NEW, AGAIN, HINT, EMAIL].map(|i| self.text_of(i, cx));
        if on && old.is_empty() {
            Some(tr("Введите нынешний пароль", "Enter the current password"))
        } else if new.is_empty() {
            Some(tr("Придумайте новый пароль", "Choose a new password"))
        } else if new != again {
            Some(tr("Пароли не совпадают", "The passwords do not match"))
        } else if !hint.is_empty() && hint == new {
            Some(tr("Подсказка не должна быть самим паролем", "The hint must not be the password"))
        } else if !email.trim().is_empty() && !email.contains('@') {
            Some(tr("Проверьте адрес почты", "Check the email address"))
        } else {
            None
        }
    }

    fn password_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(p) = self.safety.state.password.clone() else { return vec![mac::note(tr("Загрузка…", "Loading…")).into_any_element()] };
        let busy = self.safety.state.busy;
        let field = |i: usize| mac::row_input(&self.safety.fields[i]).into_any_element();
        let mut out = vec![mac::note(tr("Его спросят при входе на новом устройстве вместе с кодом из Telegram.", "It is asked for on a new device together with the code from Telegram.")).into_any_element()];
        if let Some(mail) = &p.waiting {
            out.push(mac::section_title(&tf!("Код отправлен на {mail}", "The code was sent to {mail}")).into_any_element());
            out.push(
                mac::card(vec![
                    field(CODE),
                    self.password_action("sf-code", tr("Подтвердить", "Confirm"), |this, _, cx| {
                        let code = this.text_of(CODE, cx);
                        if !code.trim().is_empty() {
                            this.safety_request(Request::EmailCode(code), cx);
                        }
                    }, cx),
                    self.password_action("sf-again", tr("Отправить письмо ещё раз", "Send the email again"), |this, _, cx| this.safety_request(Request::EmailAgain, cx), cx),
                    self.password_action("sf-drop", tr("Отменить почту", "Cancel the email"), |this, _, cx| this.safety_request(Request::EmailCancel, cx), cx),
                ])
                .into_any_element(),
            );
        }
        if p.passport {
            out.push(mac::note(tr("В аккаунте есть документы Telegram Passport, они зашифрованы этим паролем. Менять его безопасно только на телефоне.", "This account has Telegram Passport documents encrypted with this password. It is safe to change it only on your phone.")).into_any_element());
            return out;
        }
        if p.on && !p.hint.is_empty() {
            out.push(mac::note(&tf!("Подсказка: {}", "Hint: {}", p.hint)).into_any_element());
        }
        out.push(mac::section_title(if p.on { tr("Сменить пароль", "Change the password") } else { tr("Поставить пароль", "Set a password") }).into_any_element());
        let mut rows = Vec::new();
        if p.on {
            rows.push(field(OLD));
        }
        rows.extend([field(NEW), field(AGAIN), field(HINT), field(EMAIL)]);
        let problem = self.password_problem(p.on, cx);
        let typed = !self.text_of(NEW, cx).is_empty();
        if busy {
            rows.push(mac::row().child(mac::label(tr("Сохраняется…", "Saving…"), "")).into_any_element());
        } else if problem.is_none() {
            rows.push(self.password_action("sf-save", tr("Сохранить", "Save"), |this, _, cx| this.save_password(cx), cx));
        }
        out.push(mac::card(rows).into_any_element());
        out.extend(problem.filter(|_| typed).map(|t| mac::note(t).into_any_element()));
        out.push(
            mac::note(if p.recovery {
                tr("Почта для восстановления уже есть. Впишите адрес, только если хотите её сменить.", "There is a recovery email already. Enter an address only to change it.")
            } else {
                tr("Без почты забытый пароль восстановить нельзя.", "Without an email a forgotten password cannot be recovered.")
            })
            .into_any_element(),
        );
        if p.on && !busy {
            out.push(
                mac::card(vec![mac::row()
                    .id("sf-off")
                    .cursor_pointer()
                    .text_color(c(theme::RED))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.text_of(OLD, cx).is_empty() {
                            this.safety.state.note = Some((false, tr("сначала введите нынешний пароль", "enter the current password first").into()));
                            return cx.notify();
                        }
                        this.ask_do(tr("Выключить облачный пароль? Для входа хватит кода из Telegram или SMS.", "Turn the password off? The code from Telegram or an SMS will be enough to sign in.").into(), tr("Выключить", "Turn off"), |this, _, cx| {
                            let old = this.text_of(OLD, cx);
                            this.safety_request(Request::PasswordOff { old }, cx);
                            this.safety.state.busy = true;
                        }, cx);
                    }))
                    .child(mac::label(tr("Выключить пароль", "Turn the password off"), ""))
                    .into_any_element()])
                .into_any_element(),
            );
        }
        out
    }

    fn password_action(&self, key: &'static str, label: &str, run: fn(&mut Self, &mut Window, &mut Context<Self>), cx: &mut Context<Self>) -> AnyElement {
        mac::row()
            .id(key)
            .cursor_pointer()
            .on_click(cx.listener(move |this, click, window, cx| {
                if !motion::repeated(click) {
                    run(this, window, cx);
                }
            }))
            .child(mac::label(label, ""))
            .into_any_element()
    }

    fn save_password(&mut self, cx: &mut Context<Self>) {
        let on = self.safety.state.password.as_ref().is_some_and(|p| p.on);
        if self.safety.state.busy || self.password_problem(on, cx).is_some() {
            return;
        }
        let [old, new, hint, email] = [OLD, NEW, HINT, EMAIL].map(|i| self.text_of(i, cx));
        let email = Some(email.trim().to_string()).filter(|e| !e.is_empty());
        self.safety_request(Request::Password { old: if on { old } else { String::new() }, new, hint, email }, cx);
        self.safety.state.busy = true;
    }

    // ---- код-пароль ----

    fn lock_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let on = passcode::on();
        let field = |i: usize| mac::row_input(&self.safety.codes[i]).into_any_element();
        let mut out = vec![mac::note(tr("Закрывает окно программы кодом. Сами файлы на диске он не шифрует.", "Locks the program window with a code. It does not encrypt the files on disk.")).into_any_element()];
        if on {
            let after = crate::extras::option(|o| o.lock_after);
            let list = [(0u16, tr("Вручную", "Manually").to_string()), (1, tr("1 мин", "1 min").into()), (5, tr("5 мин", "5 min").into()), (60, tr("1 час", "1 hour").into()), (300, tr("5 часов", "5 hours").into())];
            out.push(
                mac::card(vec![
                    self.option_choice("lk-after", tr("Закрывать, если не трогать компьютер", "Lock when the computer is idle for"), after, list.to_vec(), |o, v| o.lock_after = v, cx),
                    self.password_action("lk-now", tr("Закрыть сейчас (Ctrl+L)", "Lock now (Ctrl+L)"), |_, _, cx| {
                        passcode::lock();
                        cx.refresh_windows();
                    }, cx),
                ])
                .into_any_element(),
            );
            out.push(mac::section_title(tr("Сменить или выключить", "Change or turn off")).into_any_element());
        }
        let mut rows = Vec::new();
        if on {
            rows.push(field(0));
        }
        rows.extend([field(1), field(2), self.password_action("lk-save", if on { tr("Сменить", "Change") } else { tr("Включить", "Turn on") }, |this, window, cx| this.save_code(window, cx), cx)]);
        out.push(mac::card(rows).into_any_element());
        if on {
            out.push(
                mac::card(vec![mac::row()
                    .id("lk-off")
                    .cursor_pointer()
                    .text_color(c(theme::RED))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.code_known(cx) {
                            passcode::set(None);
                            this.wipe_fields(window, cx);
                        }
                        cx.notify();
                    }))
                    .child(mac::label(tr("Выключить код-пароль", "Turn the passcode off"), tr("Сначала введите нынешний", "Enter the current one first")))
                    .into_any_element()])
                .into_any_element(),
            );
        }
        out.extend(self.safety.code_note.clone().map(|n| div().px_3().text_xs().text_color(c(theme::RED)).child(n).into_any_element()));
        out
    }

    fn code_known(&mut self, cx: &mut Context<Self>) -> bool {
        let good = passcode::check(&self.safety.codes[0].read(cx).value());
        self.safety.code_note = (!good).then(|| tr("Нынешний код-пароль неверный", "The current passcode is wrong").into());
        good
    }

    fn save_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let [new, again] = [1, 2].map(|i| self.safety.codes[i].read(cx).value().to_string());
        if passcode::on() && !self.code_known(cx) {
            return cx.notify();
        }
        self.safety.code_note = if new.is_empty() {
            Some(tr("Введите новый код-пароль", "Enter a new passcode").into())
        } else if new != again {
            Some(tr("Коды не совпадают", "The codes do not match").into())
        } else if passcode::set(Some(&new)) {
            self.wipe_fields(window, cx);
            None
        } else {
            Some(tr("Не получилось записать файл", "Could not write the file").into())
        };
        cx.notify();
    }
}
