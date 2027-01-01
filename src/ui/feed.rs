//! Лента переписки: виртуальный список, который проходит под плавающей шапкой.
//! Сам список от GPUI; здесь отступ под шапку, прокрутка к строке с его учётом и слежение за концом.

use std::cell::Cell;
use std::ops::Range;

use gpui_kit::{base::{ScrollBounce, ScrollbarHandle}, component::scroll::ScrollableElement as _, prelude::FluentBuilder as _, *};

/// Сколько строк за краем окна держать измеренными.
const OVERDRAW: Pixels = px(400.);
/// Поля у самой первой и самой последней строки.
const EDGE: f32 = 8.;

pub(super) struct FeedState {
    list: ListState,
    /// Высота шапки, под которую уходит лента.
    top: f32,
    /// Высота полос поверх низа ленты.
    bottom: f32,
    /// На сколько сдвинуть ленту после ближайшей раскладки: высоты строк выше известны только тогда.
    shift: f32,
    /// Сколько кадров ещё плавно едем вниз; 0 — не едем.
    glide: u8,
    /// О чём наблюдатели уже знают: прокручено ли вверх и держимся ли конца.
    told: Cell<Option<(bool, bool)>>,
}

/// Дольше не едем: остаток проходится одним прыжком.
const GLIDE_FRAMES: u8 = 40;
/// Дальше стольких строк от конца сначала прыгаем ближе: ехать через всю переписку незачем.
const GLIDE_ROWS: usize = 12;

/// Сколько проехать за кадр, когда до конца осталось `left`: быстро вначале, мягко в конце.
fn glide_step(left: f32) -> f32 {
    (left * 0.22).max(14.)
}

/// Куда встать после вставки `count` строк перед первой, на которой стояли со смещением `into`.
/// Отступ под шапку был у неё, а теперь он у новой первой: строка, смещение и сдвиг после раскладки.
fn after_prepend(count: usize, into: f32, top: f32) -> (usize, f32, f32) {
    let rest = into - top;
    (count, rest.max(0.), rest.min(0.))
}

impl FeedState {
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        let list = ListState::new(0, ListAlignment::Bottom, OVERDRAW);
        list.set_follow_mode(FollowMode::Tail);
        let weak = cx.weak_entity();
        list.set_scroll_handler(move |_, _, cx| {
            let weak = weak.clone();
            // Список в это время занят, спрашиваем его потом.
            cx.defer(move |cx| {
                // Человек крутит сам — больше не везём.
                if let Some(this) = weak.upgrade() {
                    this.update(cx, |s, _| s.glide = 0);
                }
                Self::tell(&weak, cx);
            });
        });
        Self { list, top: 0., bottom: 0., shift: 0., glide: 0, told: Cell::new(None) }
    }

    /// Сообщает наблюдателям, только когда прокрутка что-то сменила: иначе окно
    /// перестраивалось бы на каждый щелчок колеса.
    fn tell(this: &WeakEntity<Self>, cx: &mut App) {
        let Some(this) = this.upgrade() else { return };
        let changed = {
            let s = this.read(cx);
            let now = Some((s.is_scrolled_up(), s.list.is_following_tail()));
            s.told.replace(now) != now
        };
        if changed {
            this.update(cx, |_, cx| cx.notify());
        }
    }

    /// Высота шапки поверх ленты.
    pub(super) fn under(&mut self, top: f32) {
        if self.top != top {
            self.top = top;
            if self.list.item_count() > 0 {
                self.list.remeasure_items(0..1);
            }
        }
    }

    /// Высота полос поверх низа ленты.
    pub(super) fn over(&mut self, bottom: f32) {
        if self.bottom != bottom {
            self.bottom = bottom;
            let n = self.list.item_count();
            if n > 0 {
                self.list.remeasure_items(n - 1..n);
            }
        }
    }

    pub(super) fn bottom(&self) -> f32 {
        self.bottom
    }

    pub(super) fn is_scrolled_up(&self) -> bool {
        self.list.max_offset_for_scrollbar().y > px(0.) && !self.list.is_following_tail() && !self.list.is_scrolled_to_end().unwrap_or(false)
    }

    pub(super) fn logical_scroll_top(&self) -> ListOffset {
        self.list.logical_scroll_top()
    }

    pub(super) fn reset(&mut self, count: usize, cx: &mut Context<Self>) {
        self.shift = 0.;
        self.glide = 0;
        self.list.reset(count);
        self.list.set_follow_mode(FollowMode::Tail);
        cx.notify();
    }

    /// Меняет строки `old` на `count` новых. `false` — таких строк нет.
    pub(super) fn splice(&mut self, old: Range<usize>, count: usize, cx: &mut Context<Self>) -> bool {
        if !self.has(&old) {
            return false;
        }
        let start = old.start;
        self.list.splice(old, count);
        // Поля есть только у крайних строк: соседи вставки и новые края меряются заново.
        let n = self.list.item_count();
        let edges = [start.checked_sub(1), n.checked_sub(1), (start == 0).then_some(0), (start == 0).then_some(count)];
        for ix in edges.into_iter().flatten().filter(|ix| *ix < n) {
            self.list.remeasure_items(ix..ix + 1);
        }
        cx.notify();
        true
    }

    pub(super) fn append(&mut self, count: usize, cx: &mut Context<Self>) -> bool {
        let n = self.list.item_count();
        self.splice(n..n, count, cx)
    }

    /// Старые сообщения сверху; то, что на экране, остаётся на месте.
    pub(super) fn prepend(&mut self, count: usize, cx: &mut Context<Self>) -> bool {
        let at = self.logical_scroll_top();
        let first = count > 0 && at.item_ix == 0 && self.list.item_count() > 0 && !self.list.is_following_tail();
        let done = self.splice(0..0, count, cx);
        if first && done {
            let (item_ix, into, shift) = after_prepend(count, f32::from(at.offset_in_item), self.top);
            self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(into) });
            self.shift = shift;
        }
        done
    }

    pub(super) fn remeasure(&mut self, cx: &mut Context<Self>) {
        self.list.remeasure();
        cx.notify();
    }

    pub(super) fn remeasure_items(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> bool {
        let known = self.has(&range);
        if known {
            self.list.remeasure_items(range);
            cx.notify();
        }
        known
    }

    /// Ставит строку сразу под шапку.
    pub(super) fn scroll_to_item(&mut self, ix: usize, cx: &mut Context<Self>) -> bool {
        let done = self.scroll_to_offset(ListOffset { item_ix: ix, offset_in_item: px(0.) }, cx);
        // У первой строки отступ под шапку свой.
        if done && ix > 0 {
            self.shift = -self.top;
        }
        done
    }

    /// Возвращает на место, которое дал `logical_scroll_top`.
    pub(super) fn scroll_to_offset(&mut self, to: ListOffset, cx: &mut Context<Self>) -> bool {
        if to.item_ix >= self.list.item_count() {
            return false;
        }
        self.shift = 0.;
        self.glide = 0;
        self.list.scroll_to(to);
        cx.notify();
        true
    }

    /// Плавно вниз, как по щелчку на уже открытый чат в Telegram.
    pub(super) fn glide_to_end(&mut self, cx: &mut Context<Self>) {
        if !self.is_scrolled_up() || cx.reduce_motion() {
            return self.scroll_to_end(cx);
        }
        self.shift = 0.;
        let near = self.list.item_count().saturating_sub(GLIDE_ROWS);
        if self.list.logical_scroll_top().item_ix < near {
            self.list.scroll_to(ListOffset { item_ix: near, offset_in_item: px(0.) });
        }
        self.glide = GLIDE_FRAMES;
        cx.notify();
    }

    /// Один кадр пути вниз.
    fn glide_on(&mut self, cx: &mut Context<Self>) {
        if self.glide == 0 {
            return;
        }
        self.glide -= 1;
        let left = f32::from(self.list.max_offset_for_scrollbar().y + self.list.scroll_px_offset_for_scrollbar().y);
        if self.glide == 0 || self.list.is_scrolled_to_end().unwrap_or(false) || self.list.is_following_tail() {
            self.scroll_to_end(cx);
        } else {
            self.list.scroll_by(px(glide_step(left.max(0.))));
            cx.notify();
        }
    }

    pub(super) fn scroll_to_end(&mut self, cx: &mut Context<Self>) {
        self.shift = 0.;
        self.glide = 0;
        self.list.set_follow_mode(FollowMode::Tail);
        cx.notify();
    }

    fn has(&self, range: &Range<usize>) -> bool {
        range.start <= range.end && range.end <= self.list.item_count()
    }
}

/// Полоса прокрутки начинается под шапкой, поэтому и ход у неё короче, чем у списка.
#[derive(Clone)]
struct BelowHeader(ListState, Pixels, Pixels);

impl ScrollbarHandle for BelowHeader {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        let mut bounds = self.0.viewport_bounds();
        bounds.origin.y += self.1;
        bounds.size.height -= self.1 + self.2;
        bounds
    }

    fn offset(&self) -> Point<Pixels> {
        self.0.scroll_px_offset_for_scrollbar()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.0.set_offset_from_scrollbar(offset);
    }

    fn content_size(&self) -> Size<Pixels> {
        self.viewport_bounds().size + self.0.max_offset_for_scrollbar().into()
    }

    fn start_drag(&self) {
        self.0.scrollbar_drag_started();
    }

    fn end_drag(&self) {
        self.0.scrollbar_drag_ended();
    }
}

/// Сама лента. `row` рисует строку по номеру.
pub(super) fn feed(state: &Entity<FeedState>, mut row: impl FnMut(usize, &mut Window, &mut App) -> AnyElement + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
    let (list_state, top, bottom) = {
        let s = state.read(cx);
        (s.list.clone(), s.top, s.bottom)
    };
    if state.read(cx).shift != 0. {
        // Строки над окном уже измерены этой раскладкой, теперь сдвиг попадёт точно.
        let state = state.clone();
        window.defer(cx, move |_, cx| {
            state.update(cx, |s, cx| {
                let shift = std::mem::take(&mut s.shift);
                if shift != 0. && !s.list.is_following_tail() {
                    s.list.scroll_by(px(shift));
                }
                cx.notify();
            });
        });
    }
    if state.read(cx).glide != 0 {
        let state = state.clone();
        window.on_next_frame(move |_, cx| state.update(cx, |s, cx| s.glide_on(cx)));
    }
    let count = list_state.item_count();
    let rows = list(list_state.clone(), move |ix, window, cx| {
        div()
            .w_full()
            .when(ix == 0, |d| d.pt(px(top + EDGE)))
            .when(ix + 1 == count, |d| d.pb(px(bottom + EDGE)))
            .child(div().w_full().min_w_0().px_3().child(row(ix, window, cx)))
            .into_any_element()
    })
    .size_full()
    .min_h_0();
    let weak = state.downgrade();
    div()
        .id("history")
        .role(Role::Log)
        .relative()
        .size_full()
        .min_h_0()
        .min_w_0()
        .child(ScrollBounce::new("history-bounce", &list_state, rows).on_scroll(move |_, cx| FeedState::tell(&weak, cx)))
        .child(div().absolute().top(px(top)).left_0().right_0().bottom(px(bottom)).vertical_scrollbar(&BelowHeader(list_state, px(top), px(bottom))))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{after_prepend, glide_step};

    #[test]
    fn the_way_down_ends_within_a_second() {
        // Двенадцать высоких сообщений: с запасом в полсекунды на 60 кадрах.
        let mut left = 3000_f32;
        let mut frames = 0;
        while left > 0. {
            left -= glide_step(left);
            frames += 1;
        }
        assert!(frames < super::GLIDE_FRAMES as usize, "{frames}");
    }

    #[test]
    fn older_messages_do_not_move_what_is_on_screen() {
        // Стояли в самом начале: строка была под шапкой, под ней и останется.
        assert_eq!(after_prepend(50, 0., 51.), (50, 0., -51.));
        assert_eq!(after_prepend(50, 20., 51.), (50, 0., -31.));
        // Прокрутили дальше отступа: сдвигать после раскладки нечего.
        assert_eq!(after_prepend(50, 80., 51.), (50, 29., 0.));
    }
}
