//! «Снимок сообщения»: картинка с одним сообщением в буфер обмена или в файл.

use std::time::Duration;

use gpui_kit::{assets::IconName, *};

use super::{Cielgram, menu::{Entry, entry, submenu}};
use crate::{extras, lang::tr, model::Msg, settings};

/// Меню и подсветка сообщения успевают погаснуть.
const WAIT: Duration = Duration::from_millis(500);
const MARGIN: f32 = 12.;

/// Запоминает, где на экране сообщение, для которого открыто меню.
pub(super) fn watch(row: AnyElement, id: i32, header: f32, spot: std::rc::Rc<std::cell::Cell<Option<(i32, Bounds<Pixels>)>>>) -> AnyElement {
    let mark = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            // Уехавшее под шапку и за край ленты на снимок не попадёт.
            let seen = window.content_mask().bounds;
            let top = bounds.top().max(seen.top() + px(header));
            let bottom = bounds.bottom().min(seen.bottom());
            if bottom > top {
                spot.set(Some((id, Bounds::from_corners(point(bounds.left(), top), point(bounds.right(), bottom)))));
            }
        },
    );
    div().relative().w_full().child(row).child(mark.absolute().size_full().top_0().left_0()).into_any_element()
}

impl Cielgram {
    pub(super) fn shot_entry(&self, m: &Msg) -> Option<Entry> {
        if !extras::tweak(|t| t.message_shot) {
            return None;
        }
        let id = m.id;
        Some(submenu(
            IconName::Image,
            tr("Снимок сообщения", "Message shot"),
            vec![
                entry(IconName::Copy, tr("Копировать", "Copy"), move |this, window, cx| this.take_shot(id, false, window, cx)),
                entry(IconName::Download, tr("Сохранить", "Save"), move |this, window, cx| this.take_shot(id, true, window, cx)),
            ],
        ))
    }

    fn take_shot(&mut self, id: i32, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, area)) = self.shot_spot.get().filter(|(at, area)| *at == id && area.size.height > px(0.)) else { return };
        if settings::streamer() {
            self.error = Some(tr("В режиме стримера окно спрятано от снимков, поэтому и этот не получится. Выключите его в настройках.", "Streamer mode hides the window from screenshots, this one included. Turn it off in the settings.").into());
            return cx.notify();
        }
        let scale = window.scale_factor();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(WAIT).await;
            let hwnd = crate::tray::own_window().map(|w| w as isize);
            let ready = cx
                .background_executor()
                .spawn(async move {
                    let at = |v: Pixels| (f32::from(v) * scale).max(0.) as u32;
                    let whole = crate::snapshot::window(hwnd? as _)?;
                    let part = crate::snapshot::crop(&whole, at(area.left()), at(area.top()), at(area.size.width), at(area.size.height), (MARGIN * scale) as u32)?;
                    if !save {
                        return Some((None, Some(crate::clipboard_image::of(&part)?)));
                    }
                    let dir = crate::options::downloads();
                    std::fs::create_dir_all(&dir).ok()?;
                    let to = crate::options::free_path(&dir, &format!("{} {id}.png", tr("Сообщение", "Message")));
                    part.save(&to).ok()?;
                    Some((Some(to), None))
                })
                .await;
            this.update(cx, |this, cx| {
                let done = match ready {
                    Some((_, Some(picture))) => crate::clipboard_image::put(&picture),
                    Some(_) => true,
                    None => false,
                };
                if done {
                    let text = if save { tr("Снимок сохранён в папку загрузок", "The shot was saved to the download folder") } else { tr("Снимок скопирован", "The shot was copied") };
                    return this.toast(text.into(), cx);
                }
                this.error = Some(tr("Не удалось сделать снимок", "Could not take the shot").into());
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
