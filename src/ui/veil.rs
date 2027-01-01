//! Закрытые фото и видео: спойлер открывается щелчком, исчезающее смотрят один раз.

use gpui_kit::*;

use super::{Cielgram, MediaState};
use crate::{
    audio,
    lang::tr,
    model::{MediaInfo, MediaKind, ONCE},
    outgoing::{self, Veil},
};

/// Закрыто ли вложение прямо сейчас.
pub(super) fn hidden(i: &MediaInfo, key: audio::Key, st: &MediaState) -> bool {
    i.once > 0 || (i.spoiler && !st.revealed.contains(&key))
}

/// Подпись исчезающего: сколько его дадут смотреть.
pub(super) fn once_note(i: &MediaInfo) -> Option<String> {
    match i.once {
        0 => None,
        ONCE => Some(tr("На один просмотр", "View once").into()),
        s => Some(tf!("Исчезнет через {} с", "Disappears in {} s", s)),
    }
}

impl Cielgram {
    pub(super) fn is_once(&self, key: audio::Key) -> bool {
        self.media_info(key).is_some_and(|i| i.once > 0)
    }

    /// Первый щелчок по спойлеру только открывает его. `true` — щелчок занят.
    pub(super) fn unveil(&mut self, key: audio::Key, cx: &mut Context<Self>) -> bool {
        let Some(info) = self.media_info(key) else { return false };
        let (spoiler, once) = (info.spoiler, info.once > 0);
        if once {
            let own = self.msgs.get(&key.0).and_then(|l| l.iter().find(|m| m.id == key.1)).is_some_and(|m| m.outgoing);
            if own {
                self.toast(tr("Открыть это может только получатель", "Only the recipient can open this").into(), cx);
            }
            return own;
        }
        let first = spoiler && self.media.borrow_mut().revealed.insert(key);
        if first {
            self.refresh_list(false, false, cx);
        }
        first
    }

    /// Исчезающее открыли: отправитель узнаёт (не в режиме призрака), а отведённое время пошло.
    pub(super) fn once_opened(&mut self, key: audio::Key, cx: &mut Context<Self>) {
        let Some(once) = self.media_info(key).map(|i| i.once).filter(|o| *o > 0) else { return };
        if !crate::ghost::reads() {
            self.send_cmd(crate::model::Cmd::ReadContents { chat: key.0, id: key.1 });
        }
        if once != ONCE {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(once as u64)).await;
                this.update(cx, |this, cx| {
                    if this.video_key == Some(key) && this.video.is_some() {
                        this.close_video(cx);
                    }
                    if this.photo_viewer.as_ref().is_some_and(|v| (v.chat, v.id) == key) {
                        this.photo_viewer = None;
                        this.once_closed(key, cx);
                    }
                })
                .ok();
            })
            .detach();
        }
    }

    /// Посмотрели и закрыли: файл стирается, в переписке остаётся пометка.
    pub(super) fn once_closed(&mut self, key: audio::Key, cx: &mut Context<Self>) {
        if !self.is_once(key) {
            return;
        }
        let paths = {
            let mut st = self.media.borrow_mut();
            [st.done.remove(&key), st.previews.remove(&key)]
        };
        for path in paths.into_iter().flatten() {
            let _ = std::fs::remove_file(path);
        }
        // Призрак ничего не сообщал: для Telegram это всё ещё не просмотрено, можно открыть снова.
        if !crate::ghost::reads()
            && let Some(m) = self.msgs.get_mut(&key.0).and_then(|l| l.iter_mut().find(|m| m.id == key.1))
            && let Some(info) = &mut m.media
        {
            let label = if info.kind == MediaKind::Photo { tr("Фото больше недоступно", "The photo has expired") } else { tr("Видео больше недоступно", "The video has expired") };
            (info.kind, info.label, info.once) = (MediaKind::Other, label.into(), 0);
        }
        self.refresh_list(false, false, cx);
        cx.notify();
    }

    /// Можно ли отправить собранное «на один просмотр».
    pub(super) fn staged_may_vanish(&self) -> bool {
        let private = self.selected.and_then(|id| self.chats.iter().find(|c| c.id == id)).is_some_and(|c| {
            matches!(c.kind, crate::model::ChatKind::Contact | crate::model::ChatKind::NonContact) && Some(c.id) != self.myself
        });
        outgoing::may_vanish(&self.staged_kinds(), private)
    }

    fn staged_kinds(&self) -> Vec<outgoing::Kind> {
        self.staged.iter().map(|p| outgoing::kind_of(p, std::fs::metadata(p).map_or(0, |m| m.len()))).collect()
    }

    /// Есть ли в собранном то, что можно закрыть спойлером.
    pub(super) fn staged_has_pictures(&self) -> bool {
        self.staged_kinds().iter().any(|k| matches!(k, outgoing::Kind::Photo | outgoing::Kind::Video))
    }

    /// Как отправить собранное; для следующей отправки выбор сбрасывается.
    pub(super) fn take_veil(&mut self) -> Veil {
        let once = self.staged_may_vanish();
        let veil = std::mem::take(&mut self.staged_veil);
        Veil { once: veil.once && once, ..veil }
    }
}
