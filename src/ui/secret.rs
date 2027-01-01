//! Секретные чаты в окне: замок у имени, полоса вместо поля ввода, пока чат не готов, срок
//! исчезновения и картинка ключа в профиле. Правила — `crate::secret`, запросы — `tg/secret.rs`.

use std::collections::HashMap;

use gpui_kit::{assets::IconName, *};

use super::call::GREEN;
use super::menu::{Entry, Groups, danger, entry, submenu};
use super::touch::{self, Touch as _};
use super::{Cielgram, c, mac, motion};
use gpui_kit::component::Icon;
use crate::lang::tr;
use crate::model::{Chat, ChatKind, Cmd, Msg};
use crate::secret::{self, Ask, Row, Stage, TIMERS, timer_name};
use crate::{privacy, theme};

/// Цвета картинки ключа: те же у всех клиентов Telegram, иначе сверять нечего.
const KEY_COLORS: [u32; 4] = [0xffffff, 0xd5e6f3, 0x2d5775, 0x2f99c9];
const KEY_SIDE: f32 = 216.;

#[derive(Default)]
pub(super) struct SecretUi {
    rows: HashMap<i64, Row>,
    /// Список уже приходил: о том, что в нём было с самого начала, не напоминаем.
    known: bool,
}

/// Замок у имени секретного чата.
pub(super) fn lock(chat: i64) -> Option<Icon> {
    secret::is(chat).then(|| mac::icon(IconName::Lock, 12., GREEN))
}

fn picture(bytes: &[u8]) -> Div {
    let cell = px(KEY_SIDE / 12.);
    let cells = secret::cells(bytes);
    div().flex_none().size(px(KEY_SIDE)).flex().flex_col().rounded(px(8.)).overflow_hidden().children(
        cells
            .chunks(12)
            .map(|line| div().flex().children(line.iter().map(|v| div().size(cell).bg(rgb(KEY_COLORS[usize::from(*v)])))))
            .collect::<Vec<_>>(),
    )
}

impl Cielgram {
    /// С кем этот секретный чат.
    pub(super) fn secret_user(&self, chat: i64) -> Option<i64> {
        self.secret.rows.get(&chat).map(|r| r.user)
    }

    /// Строки секретных чатов, какими они сейчас на экране: обычный список их не знает.
    pub(super) fn secret_chats(&self) -> Vec<Chat> {
        self.chats.iter().filter(|c| secret::is(c.id)).cloned().collect()
    }

    /// Пришёл весь список секретных чатов.
    pub(super) fn secret_rows(&mut self, rows: Vec<Row>, window: &mut Window, cx: &mut Context<Self>) {
        let gone: Vec<i64> = self.chats.iter().map(|c| c.id).filter(|id| secret::is(*id) && !rows.iter().any(|r| r.chat.id == *id)).collect();
        for chat in gone {
            self.secret.rows.remove(&chat);
            self.chat_gone(chat, cx);
        }
        for row in &rows {
            let chat = row.chat.id;
            if let Some(path) = self.avatars.get(&row.user).cloned() {
                self.avatars.insert(chat, path);
            }
            if row.stage == Stage::Ready {
                self.readonly.remove(&chat);
            } else {
                self.readonly.insert(chat);
            }
            let read = self.read_out.entry(chat).or_insert(0);
            *read = (*read).max(row.chat.read_outbox);
        }
        crate::model::put_chats(&mut self.chats, rows.iter().map(|r| r.chat.clone()).collect());
        let offers: Vec<i64> = rows.iter().filter(|r| r.stage == Stage::Asked && !self.secret.rows.contains_key(&r.chat.id)).map(|r| r.chat.id).collect();
        self.secret.rows = rows.into_iter().map(|r| (r.chat.id, r)).collect();
        self.secret_names();
        if std::mem::replace(&mut self.secret.known, true) && !self.focused() {
            offers.into_iter().for_each(|chat| self.secret_offered(chat));
        }
        // Пришли по уведомлению, а чата в списке ещё не было.
        if let Some(chat) = self.opening.filter(|c| self.secret.rows.contains_key(c)) {
            self.opening = None;
            if !self.busy() && self.selected.is_none() {
                self.open_chat(chat, window, cx);
            }
        }
        if let Some(chat) = self.selected.filter(|c| secret::is(*c)) {
            self.apply_read(chat);
            self.show_fresh(cx);
        }
        cx.notify();
    }

    /// Имя собеседника — как в обычном чате с ним: его могли переименовать.
    pub(super) fn secret_names(&mut self) {
        for row in self.secret.rows.values() {
            let Some(name) = self.chats.iter().find(|c| c.id == row.user).map(|c| c.name.clone()) else { continue };
            self.chats.iter_mut().filter(|c| c.id == row.chat.id).for_each(|c| c.name = name.clone());
        }
    }

    /// Предложили секретный чат, а окно не на виду.
    fn secret_offered(&mut self, chat: i64) {
        if self.apart.is_some() {
            return;
        }
        if crate::settings::flash() {
            super::flash_if_unfocused();
        }
        if !crate::settings::notify() {
            return;
        }
        let name = self.chats.iter().find(|c| c.id == chat).map(|c| c.name.clone()).unwrap_or_default();
        let (title, text) = privacy::notification(privacy::on(), name, tr("Предлагает секретный чат", "Offers a secret chat").into());
        crate::tray::post(crate::tray::Note { account: crate::tray::account(), chat, title, sender: None, text, silent: false, tone: None, answer: None });
    }

    /// Фото собеседника годится и его секретным чатам.
    pub(super) fn secret_avatar(&mut self, user: i64, path: &std::path::Path) {
        for row in self.secret.rows.values().filter(|r| r.user == user) {
            self.avatars.insert(row.chat.id, path.to_path_buf());
        }
    }

    fn secret_ask(&self, ask: Ask) {
        let _ = self.tg.cmds.send(Cmd::Secret(ask));
    }

    /// Секретный чат бывает только с человеком.
    pub(super) fn can_start_secret(&self, chat: i64) -> bool {
        self.can_call(chat) && self.chats.iter().any(|c| c.id == chat && matches!(c.kind, ChatKind::Contact | ChatKind::NonContact) && c.id != 777_000)
    }

    pub(super) fn start_secret(&mut self, user: i64, cx: &mut Context<Self>) {
        let name = self.chats.iter().find(|c| c.id == user).map(|c| privacy::chat_name(privacy::on(), c)).unwrap_or_default();
        let text = tf!(
            "Начать секретный чат с «{name}»? Он будет только на этом компьютере и на том устройстве, где собеседник его примет.",
            "Start a secret chat with “{name}”? It will exist only on this computer and on the device where they accept it."
        );
        self.ask_calm(text, tr("Начать", "Start"), move |this, _, _| this.secret_ask(Ask::Start { user }), cx);
    }

    /// Подпись под именем в шапке.
    pub(super) fn secret_line(&self, chat: i64) -> Option<String> {
        let row = self.secret.rows.get(&chat)?;
        let base = match row.stage {
            Stage::Waiting => return Some(tr("ждём собеседника…", "waiting for them…").into()),
            Stage::Asked => return Some(tr("предлагает секретный чат", "offers a secret chat").into()),
            Stage::Closed => return Some(tr("чат завершён", "chat ended").into()),
            Stage::Ready => tr("секретный чат", "secret chat"),
        };
        Some(if row.ttl > 0 { format!("{base} · {}", timer_name(row.ttl)) } else { base.into() })
    }

    /// Вместо поля ввода, пока чат не готов или уже закончен.
    pub(super) fn secret_bar(&self, chat: i64, cx: &mut Context<Self>) -> Option<Div> {
        let row = self.secret.rows.get(&chat)?;
        let name = self.chats.iter().find(|c| c.id == chat).map(|c| privacy::chat_name(privacy::on(), c)).unwrap_or_default();
        let button = |id: &'static str, text: &str, color: u32| {
            mac::capsule().id(id).min_w(px(130.)).h(px(40.)).px_4().flex().items_center().justify_center().text_sm().cursor_pointer().ink(color).child(div().text_color(c(color)).child(text.to_string()))
        };
        let end = |id, text| button(id, text, theme::RED).on_click(cx.listener(move |this, _, _, cx| this.leave_secret(chat, cx)));
        let (note, buttons) = match row.stage {
            Stage::Ready => return None,
            Stage::Waiting => (
                tf!("Чат откроется, когда «{name}» примет его: для этого собеседнику нужно быть в сети.", "The chat opens once “{name}” accepts it: they need to be online."),
                vec![end("secret-cancel", tr("Отменить", "Cancel"))],
            ),
            Stage::Asked => (
                tr("Приняв, вы откроете этот чат только на этом компьютере: на телефоне его не будет.", "If you accept, the chat will exist only on this computer and not on your phone.").to_string(),
                vec![
                    end("secret-decline", tr("Отклонить", "Decline")),
                    button("secret-agree", tr("Принять", "Accept"), GREEN).on_click(cx.listener(move |this, _, _, cx| {
                        this.secret_ask(Ask::Agree { chat });
                        cx.notify();
                    })),
                ],
            ),
            Stage::Closed => (tr("Секретный чат завершён: писать в него больше нельзя.", "This secret chat has ended: you can no longer write here.").to_string(), vec![end("secret-remove", tr("Удалить чат", "Delete chat"))]),
        };
        Some(
            div()
                .flex_none()
                .px_3()
                .pt_1()
                .pb_3()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(div().max_w(px(460.)).text_center().text_sm().text_color(c(theme::SUB)).child(note))
                .child(div().flex().gap_2().children(buttons)),
        )
    }

    /// Закончить чат. Переписка пропадает с обоих устройств, поэтому сначала вопрос.
    fn leave_secret(&mut self, chat: i64, cx: &mut Context<Self>) {
        let Some(row) = self.secret.rows.get(&chat) else { return };
        let ask = Ask::Close { chat, delete: true };
        // Терять ещё нечего.
        if matches!(row.stage, Stage::Asked | Stage::Waiting) {
            self.secret_ask(ask);
            return cx.notify();
        }
        let text = if row.stage == Stage::Closed {
            tr("Удалить секретный чат вместе с перепиской? Вернуть её будет нельзя.", "Delete the secret chat and its messages? This cannot be undone.")
        } else {
            tr("Завершить секретный чат? Переписка удалится и здесь, и у собеседника. Вернуть её будет нельзя.", "End the secret chat? The messages will be deleted here and for the other person. This cannot be undone.")
        };
        self.ask_do(text.into(), tr("Удалить", "Delete"), move |this, _, _| this.secret_ask(ask.clone()), cx);
    }

    fn timer_entry(&self, chat: i64, now: i32) -> Entry {
        let rows = TIMERS
            .iter()
            .map(|&seconds| {
                let mut e = entry(IconName::Clock, timer_name(seconds), move |this: &mut Cielgram, _: &mut Window, _: &mut Context<Cielgram>| this.secret_ask(Ask::Timer { chat, seconds }));
                if seconds == now {
                    e.hint = "✓".into();
                }
                e
            })
            .collect();
        submenu(IconName::Clock, tr("Исчезающие сообщения", "Self-destruct timer"), rows)
    }

    /// Меню секретного чата: только то, что в нём бывает.
    pub(super) fn secret_entries(&self, ch: &Chat) -> Groups {
        let (chat, pinned, muted) = (ch.id, ch.pinned, ch.muted);
        let Some(row) = self.secret.rows.get(&chat) else { return Vec::new() };
        let ready = row.stage == Stage::Ready;
        let (icon, label) = if pinned { (IconName::PinOff, tr("Открепить", "Unpin")) } else { (IconName::Pin, tr("Закрепить", "Pin")) };
        let mut main = vec![entry(icon, label, move |this, _, _| this.send_cmd(Cmd::PinChat { chat, on: !pinned }))];
        let (icon, label) = if muted { (IconName::Bell, tr("Включить звук", "Unmute")) } else { (IconName::BellOff, tr("Выключить звук", "Mute")) };
        main.push(entry(icon, label, move |this, _, _| this.send_cmd(Cmd::Mute { chat, on: !muted })));
        if ch.unread > 0 && !crate::ghost::reads() {
            main.push(entry(IconName::MessageSquare, tr("Отметить прочитанным", "Mark as read"), move |this, _, _| this.send_cmd(Cmd::MarkRead { chat })));
        }
        let timer = ready.then(|| self.timer_entry(chat, row.ttl));
        let mut end = Vec::new();
        if ready {
            end.push(danger(entry(IconName::CircleX, tr("Очистить у обоих", "Clear for both"), move |this, _, _| this.ask_cleanup(chat, false))));
        }
        let label = match row.stage {
            Stage::Ready => tr("Завершить и удалить", "End and delete"),
            Stage::Asked => tr("Отклонить", "Decline"),
            Stage::Waiting => tr("Отменить", "Cancel"),
            Stage::Closed => tr("Удалить чат", "Delete chat"),
        };
        end.push(danger(entry(IconName::Trash, label, move |this, _, cx| this.leave_secret(chat, cx))));
        vec![main, timer.into_iter().collect(), end]
    }

    /// Меню сообщения: ни пересылки, ни правки, ни закрепления здесь нет, а удаляется всегда у обоих.
    pub(super) fn secret_message_entries(&self, m: &Msg) -> Groups {
        let (chat, id) = (m.chat_id, m.id);
        let mut first = Vec::new();
        if m.service.is_none() && self.can_write(chat) {
            first.push(entry(IconName::Reply, tr("Ответить", "Reply"), move |this, _, _| this.reply = Some(id)));
        }
        let mut content = Vec::new();
        if !m.text.is_empty() {
            let text = m.text.clone();
            content.push(entry(IconName::Copy, tr("Копировать текст", "Copy text"), move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))));
        }
        content.extend(self.copy_photo_entry(m));
        content.extend(self.save_entry(m));
        let select = entry(IconName::CircleCheck, tr("Выбрать", "Select"), move |this, _, cx| this.start_selection(id, cx));
        let delete = danger(entry(IconName::Trash, tr("Удалить у обоих", "Delete for both"), move |this, _, _| this.ask_delete(chat, vec![id])));
        vec![first, content, vec![select], vec![delete]]
    }

    /// Профиль секретного чата.
    pub(super) fn secret_profile(&mut self, chat: i64, title: &str, cx: &mut Context<Self>) -> Option<Div> {
        let row = self.secret.rows.get(&chat)?.clone();
        let picture_of = self.avatars.get(&chat).filter(|_| !privacy::on()).cloned();
        let mut content = vec![
            div().flex().justify_center().child(mac::avatar(chat, title, picture_of, 120.)).into_any_element(),
            div()
                .flex()
                .justify_center()
                .items_center()
                .gap_2()
                .pt_4()
                .text_size(theme::text(theme::T_TITLE))
                .font_weight(FontWeight::SEMIBOLD)
                .child(touch::icon(IconName::Lock, 16., GREEN))
                .child(title.to_string())
                .into_any_element(),
            div().flex().justify_center().text_size(theme::text(theme::T_BODY)).text_color(c(theme::SUB)).children(self.secret_line(chat)).into_any_element(),
        ];
        let user = row.user;
        let mut rows = Vec::new();
        if self.chats.iter().any(|c| c.id == user) {
            rows.push(
                mac::row()
                    .id("secret-usual")
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| this.open_chat(user, window, cx)))
                    .child(mac::label(tr("Открыть обычный чат", "Open the usual chat"), ""))
                    .into_any_element(),
            );
        }
        if row.stage == Stage::Ready {
            rows.push(
                mac::row()
                    .id("secret-timer")
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        this.chat_menu = Some((chat, ev.position()));
                        cx.notify();
                    }))
                    .child(mac::label(tr("Исчезающие сообщения", "Self-destruct timer"), tr("Срок пойдёт, когда сообщение прочтут", "The time starts when a message is read")))
                    .child(div().flex_none().text_color(c(theme::SUB)).child(timer_name(row.ttl)))
                    .into_any_element(),
            );
        }
        rows.push(
            mac::row()
                .id("secret-end")
                .cursor_pointer()
                .text_color(c(theme::RED))
                .on_click(cx.listener(move |this, _, _, cx| this.leave_secret(chat, cx)))
                .child(mac::label(if row.stage == Stage::Ready { tr("Завершить и удалить", "End and delete") } else { tr("Удалить чат", "Delete chat") }, ""))
                .into_any_element(),
        );
        content.push(mac::card(rows).into_any_element());
        if !row.picture.is_empty() {
            content.push(mac::section_title(tr("Ключ шифрования", "Encryption key")).into_any_element());
            content.push(
                mac::card(vec![
                    div()
                        .p_4()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_4()
                        .child(picture(&row.picture))
                        .child(div().font_family("Consolas").text_size(theme::text(12.)).line_height(theme::text(18.)).children(secret::letters(&row.picture).lines().map(|l| div().whitespace_nowrap().child(l.to_string())).collect::<Vec<_>>()))
                        .into_any_element(),
                ])
                .into_any_element(),
            );
            content.push(
                mac::note(tr(
                    "Сравните картинку или буквы с тем, что видит собеседник в своём Telegram. Если они одинаковы, вашу переписку не читает никто третий. Сверяйте не в этом чате, а голосом или при встрече.",
                    "Compare the picture or the letters with what the other person sees in their Telegram. If they match, nobody else can read your messages. Compare them by voice or in person, not in this chat.",
                ))
                .into_any_element(),
            );
        }
        content.extend(self.shared_section(chat, cx));
        let back = mac::back_button("info-close").on_click(cx.listener(|this, _, _, cx| {
            this.info_open = false;
            cx.notify();
        }));
        Some(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(mac::page_header("", back).child(div().flex_1()))
                .child(motion::slide_in(mac::page_of("profile-page", theme::PROFILE_COLUMN, content), ("profile-in", chat as usize))),
        )
    }
}
