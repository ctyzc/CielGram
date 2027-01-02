//! Детали оформления «как в macOS»: кнопки окна, капсулы, круглые кнопки, аватары.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

use gpui_kit::{
    assets::IconName,
    component::{
        Icon,
        input::{Input, InputState},
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{
    Cielgram, feed::FeedState, motion,
    touch::{self, Touch as _},
};
use crate::{
    extras,
    theme::{self, c},
};

/// Значок из набора Lucide.
pub(super) fn icon(name: IconName, size: f32, color: u32) -> Icon {
    let drawing = match crate::icons::variant(crate::extras::icons()) {
        Some((prefix, _)) => Icon::default().path(format!("{prefix}{}", name.path())),
        None => Icon::new(name),
    };
    drawing.size(px(size)).text_color(c(color))
}

/// Три кружка вместо шапки окна: закрыть, свернуть, развернуть.
/// Нажатия обрабатывает сама Windows по областям окна, поэтому обработчиков тут нет.
pub(super) fn traffic_lights() -> Div {
    let light = |id: &'static str, color: u32, area: WindowControlArea| {
        div()
            .id(id)
            .size(px(14.))
            .rounded_full()
            .bg(c(color))
            .ink(0x000000)
            .occlude()
            .window_control_area(area)
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(9.))
        .child(light("win-close", 0xff5f57, WindowControlArea::Close))
        .child(light("win-min", 0xfebc2e, WindowControlArea::Min))
        .child(light("win-max", 0x28c840, WindowControlArea::Max))
}

/// Заливка стекла: чуть светлее обычной панели. Размытия под стеклом в GPUI нет, поэтому оно
/// почти плотное: то, что под ним, не должно читаться. Без градиента и тени: без видеокарты
/// они добавляли процессору пятую часть работы.
pub(super) fn frost(density: f32) -> Hsla {
    let base = c(theme::COMPOSE);
    if !extras::glass() {
        return base;
    }
    Hsla { l: base.l + (1. - base.l) * 0.035, a: base.a.min(density), ..base }
}

/// Кромка панели; у стекла — светлый блик.
pub(super) fn rim() -> Hsla {
    if extras::glass() { theme::glow(0.13) } else { c(theme::BORDER) }
}

/// Капсула шапки и поля ввода: тёмная, с тонкой обводкой.
pub(super) fn capsule() -> Div {
    div().rounded(px(24.)).bg(frost(0.86)).border_1().border_color(rim())
}

/// Слой шапки поверх ленты: уходящее под него гаснет в цвет фона. `height` — высота шапки.
pub(super) fn over_feed(height: f32) -> Div {
    let back = c(theme::BACKDROP);
    let shade = fade();
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .block_mouse_except_scroll()
        .child(div().absolute().top_0().left_0().right_0().h(px(height + 14.)).bg(linear_gradient(
            180.,
            linear_color_stop(Hsla { a: shade, ..back }, 0.45),
            linear_color_stop(Hsla { a: 0., ..back }, 1.),
        )))
}

/// Насколько гаснет уходящее под плавающие панели; под стеклом оно видно лучше.
fn fade() -> f32 {
    if extras::glass() { 0.72 } else { 0.92 }
}

/// То, что под лентой: поле ввода и полосы над ним. Под стеклом они лежат поверх ленты,
/// и сообщения уходят под них; ленте сообщается высота, чтобы последнее не пряталось.
pub(super) fn dock(stack: Div, feed: Entity<FeedState>) -> Div {
    if !extras::glass() {
        return stack.flex_none();
    }
    // У темы Ciel фон внизу темнее, чем сверху: гаснуть надо в него.
    let back = match crate::themes::paper() {
        Some(paper) => {
            let [r, g, b] = paper.at(0.6, 0.95);
            rgb(u32::from_be_bytes([0, r, g, b])).into()
        }
        None => c(theme::BACKDROP),
    };
    let shade = fade();
    let measure = canvas(
        move |bounds, window, cx| {
            let height = f32::from(bounds.size.height);
            if feed.read(cx).bottom() != height {
                window.defer(cx, move |_, cx| {
                    feed.update(cx, |s, cx| {
                        s.over(height);
                        cx.notify();
                    })
                });
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    stack
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .block_mouse_except_scroll()
        .bg(linear_gradient(0., linear_color_stop(Hsla { a: shade, ..back }, 0.25), linear_color_stop(Hsla { a: 0., ..back }, 1.)))
        .child(measure)
}

/// Значок-кнопка без фона, для капсул и шапки боковой панели.
pub(super) fn icon_button(id: &'static str, name: IconName) -> Stateful<Div> {
    icon_button_id(id, name)
}

pub(super) fn icon_button_id(id: impl Into<ElementId>, name: IconName) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(34.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        // Иначе область перетаскивания окна забирает щелчок себе.
        .occlude()
        .wash(c(theme::DIALOG_OVER))
        .child(touch::icon(name, 19., theme::FG))
}

/// Отдельная круглая кнопка у поля ввода. `lit` — подсвечена (есть что отправить).
pub(super) fn round_button(id: &'static str, name: IconName, lit: bool) -> Stateful<Div> {
    let (bg, ink) = if lit { (c(theme::out_bg()), theme::out_fg()) } else { (frost(0.86), theme::FG) };
    div()
        .id(id)
        .size(px(44.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .plate(bg, Some(rim()), ink)
        .child(touch::icon(name, 20., ink))
}

/// Пара цветов по номеру: кружок без фото и имя автора в группе.
pub(super) fn colors(id: i64) -> (u32, u32) {
    const COLORS: [(u32, u32); 7] = [
        (0xff885e, 0xff516a),
        (0xffcd6a, 0xffa85c),
        (0x82b1ff, 0x665fff),
        (0xa0de7e, 0x54cb68),
        (0x53edd6, 0x28c9b7),
        (0x72d5fd, 0x2a9ef1),
        (0xe0a2f3, 0xd669ed),
    ];
    COLORS[id.unsigned_abs() as usize % COLORS.len()]
}

/// Что написать в кружке без фото: первая буква или цифра имени, иначе значок-эмодзи.
/// `None`: в имени только знаки, которые по одному не читаются (вышел бы пунктирный кружок).
pub(super) fn initial(name: &str) -> Option<String> {
    let pictograph = |c: &char| matches!(u32::from(*c), 0x2600..=0x27bf | 0x1f000..=0x1faff);
    let ch = name.chars().find(|c| c.is_alphanumeric()).or_else(|| name.chars().find(pictograph))?;
    Some(ch.to_uppercase().to_string())
}

#[cfg(test)]
mod initial_tests {
    #[::core::prelude::v1::test]
    fn a_circle_without_a_photo_shows_something_readable() {
        assert_eq!(super::initial("i'm").as_deref(), Some("I"));
        assert_eq!(super::initial("  «Анна»").as_deref(), Some("А"));
        assert_eq!(super::initial("🔥").as_deref(), Some("🔥"));
        // Одиночный комбинируемый знак и пустое имя.
        assert_eq!(super::initial("\u{323}"), None);
        assert_eq!(super::initial(""), None);
    }
}

/// Кружок чата: фото или первая буква на цветном фоне (цвет постоянный для чата).
pub(super) fn avatar(id: i64, name: &str, picture: Option<std::path::PathBuf>, size: f32) -> Div {
    let (top, bottom) = colors(id);
    let initial = initial(name);
    let radius = crate::extras::chat_radius(id, size);
    // У «Ответов» вместо фото стрелка.
    let replies = id == crate::replies::CHAT;
    let picture = picture.filter(|_| !replies);
    div()
        .size(px(size))
        .flex_none()
        .rounded(px(radius))
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .map(|d| match picture {
            Some(path) => d.child(img(crate::photo::file(path)).size(px(size)).rounded(px(radius)).object_fit(ObjectFit::Cover)),
            None => d
                .bg(linear_gradient(180., linear_color_stop(c(top), 0.), linear_color_stop(c(bottom), 1.)))
                .text_size(px(size * 0.4))
                .text_color(c(0xffffff))
                .map(|d| match initial {
                    _ if replies => d.child(icon(IconName::Reply, size * 0.55, 0xffffff)),
                    Some(letter) => d.child(letter),
                    None => d.child(icon(IconName::User, size * 0.55, 0xffffff)),
                }),
        })
}

impl Cielgram {
    /// Плавающая панель внизу списка: контакты, звонки, чаты и настройки.
    pub(super) fn bottom_bar(&self, cx: &mut Context<Self>) -> Div {
        let item = |id: &'static str, name: IconName, on: bool| {
            div()
                .id(id)
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .wash(theme::glow(0.07))
                .child(touch::icon(name, 22., if on { theme::FG } else { theme::SUB }))
        };
        let unread = crate::badges::folder(&self.chats, None, &self.mentions, true);
        div()
            .absolute()
            .bottom(px(12.))
            .left(px(20.))
            .right(px(20.))
            .h(px(theme::TAB_BAR))
            .p(px(3.))
            .rounded_full()
            // У стекла этот цвет почти прозрачный, а сквозь панель не должно читаться то, что под ней.
            .bg(if extras::glass() {
                frost(0.92)
            } else if crate::themes::paper().is_some() {
                c(theme::MENU_BG)
            } else {
                Hsla { a: 0.985, ..c(theme::DIALOG_OVER) }
            })
            .border_1()
            .border_color(rim())
            .occlude()
            .child(div().relative().size_full().flex()
            // Пилюля под выбранным пунктом переезжает.
            .child(motion::SlidingPill { index: self.side(), count: 4 })
            .child(item("tab-contacts", IconName::ContactRound, self.side() == 0)
                .on_click(cx.listener(|this, _, _, cx| this.open_contacts(cx))))
            .child(item("tab-calls", IconName::Phone, self.side() == 1).on_click(cx.listener(|this, _, _, cx| this.open_calls(cx))))
            .child(item("tab-chats", IconName::MessagesSquare, self.side() == 2)
                .relative()
                .children(unread.map(|(n, quiet)| div().absolute().top(px(1.)).left(relative(0.54)).child(super::column::counter(n.to_string(), quiet).h(px(16.)).min_w(px(16.)).px(px(4.)))))
                .on_click(cx.listener(
                |this, _, _, cx| {
                    this.show_chats();
                    this.settings_open = false;
                    this.folder = this.home_folder();
                    cx.notify();
                },
            )))
            .child(item("open-settings", IconName::Settings, self.settings_open).on_click(cx.listener(
                |this, _, _, cx| {
                    this.settings_open = true;
                    cx.notify();
                },
            ))))
    }
}

/// Круглая кнопка «назад» в шапке страницы.
pub(super) fn back_button(id: &'static str) -> Stateful<Div> {
    round_button(id, IconName::ChevronLeft, false).size(px(theme::CAPSULE)).occlude()
}

/// Круглая кнопка закрытия окна поверх.
pub(super) fn close_button(id: &'static str) -> Stateful<Div> {
    round_button(id, IconName::X, false).size(px(30.)).occlude()
}

/// Шапка страницы справа: кнопка назад и заголовок по центру (на 31 ниже верха окна).
pub(super) fn page_header(title: &str, back: impl IntoElement) -> Div {
    div()
        .h(px(46.))
        .flex_none()
        .px_3()
        .relative()
        .flex()
        .items_center()
        .window_control_area(WindowControlArea::Drag)
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .text_size(theme::text(theme::T_TITLE))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_string()),
        )
        .child(back)
}

/// Прокручиваемое тело страницы: столбик карточек по центру.
pub(super) fn page(id: &'static str, content: Vec<AnyElement>) -> Div {
    page_of(id, theme::COLUMN, content)
}

/// То же с колонкой своей ширины.
/// Размытия под шапкой у GPUI нет: уходящее под неё гаснет в цвет фона.
pub(super) fn page_of(id: &'static str, width: f32, content: Vec<AnyElement>) -> Div {
    scrolled(id, width, content, None)
}

/// Страница настроек: её прокруткой управляет и поиск.
pub(super) fn settings_page(id: &'static str, content: Vec<AnyElement>, handle: &ScrollHandle) -> Div {
    scrolled(id, theme::COLUMN, content, Some(handle))
}

fn scrolled(id: &'static str, width: f32, content: Vec<AnyElement>, handle: Option<&ScrollHandle>) -> Div {
    let scroll = div()
        .id(id)
        .when_some(handle, |d, handle| d.track_scroll(handle))
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(div().w_full().max_w(px(width + 32.)).flex_none().px_4().pt_3().pb_6().flex().flex_col().gap_2().children(content));
    let fade = linear_gradient(180., linear_color_stop(c(theme::BACKDROP), 0.), linear_color_stop(c(theme::BACKDROP).opacity(0.), 1.));
    // На градиенте стекла полоса сплошного цвета была бы видна.
    let fade = crate::themes::paper().is_none().then(|| div().absolute().top_0().left_0().w_full().h(px(12.)).bg(fade));
    div().flex_1().min_h_0().relative().child(scroll).children(fade)
}

/// Черта между строками карточки: с отступом от обоих краёв.
pub(super) fn separator() -> Div {
    div().h(px(1.)).flex_none().mx(px(theme::ROW_INSET)).bg(c(theme::SEPARATOR))
}

/// Карточка-группа: строки разделены тонкими линиями.
pub(super) fn card(rows: Vec<AnyElement>) -> Div {
    let mut card = div().flex_none().flex().flex_col().rounded(px(theme::R_CARD)).bg(c(theme::PANEL)).overflow_hidden().when(extras::glass(), |d| d.border_1().border_color(rim()));
    for (i, row) in rows.into_iter().enumerate() {
        if i > 0 {
            card = card.child(separator());
        }
        card = card.child(row);
    }
    card
}

/// Строка карточки: подпись слева, управление справа.
pub(super) fn row() -> Div {
    div()
        .px(px(theme::ROW_INSET))
        .py_1p5()
        .min_h(px(theme::SETTING_ROW))
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .text_size(theme::text(theme::T_SETTING))
        .wash(c(theme::DIALOG_OVER))
}

pub(super) fn label(text: &str, hint: &str) -> Div {
    let label = div()
        .flex_1()
        .min_w_0()
        .child(div().child(text.to_string()))
        .children((!hint.is_empty()).then(|| div().text_size(theme::text(12.)).text_color(c(theme::SUB)).child(hint.to_string())));
    spotted(text, label)
}

/// Строка настроек, найденная поиском: её показывают и ненадолго подсвечивают.
#[derive(Clone)]
pub(super) struct Spot {
    id: u64,
    text: String,
    /// Ещё не прокрутили к ней.
    scroll: Rc<Cell<bool>>,
}

impl Spot {
    pub(super) fn new(text: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self { id: NEXT.fetch_add(1, Ordering::Relaxed), text: text.into(), scroll: Rc::new(Cell::new(true)) }
    }

    pub(super) fn id(&self) -> u64 {
        self.id
    }
}

/// Что подсветить в строящейся сейчас странице и где её прокрутка.
struct Looking {
    spot: Spot,
    page: ScrollHandle,
    /// Подсвечивается только первая такая подпись.
    taken: bool,
}

thread_local! {
    static LOOKING: RefCell<Option<Looking>> = const { RefCell::new(None) };
}

/// Строит страницу настроек, подсвечивая в ней `spot`.
pub(super) fn looking<T>(spot: Option<Spot>, page: &ScrollHandle, build: impl FnOnce() -> T) -> T {
    LOOKING.set(spot.map(|spot| Looking { spot, page: page.clone(), taken: false }));
    let built = build();
    LOOKING.set(None);
    built
}

/// Подпись с этим текстом, подсвеченная, если искали именно её.
pub(super) fn spotted(text: &str, label: Div) -> Div {
    let found = LOOKING.with_borrow_mut(|looking| {
        let looking = looking.as_mut().filter(|l| !l.taken && l.spot.text == text)?;
        looking.taken = true;
        Some((looking.spot.scroll.clone(), looking.page.clone()))
    });
    let Some((scroll, page)) = found else { return label };
    let place = canvas(
        move |bounds, window, _| {
            if !scroll.replace(false) {
                return;
            }
            // Чуть ниже верха страницы: над строкой видно, к чему она относится.
            let mut offset = page.offset();
            offset.y = (offset.y - (bounds.top() - page.bounds().top() - px(96.))).min(px(0.));
            page.set_offset(offset);
            window.on_next_frame(|window, _| window.refresh());
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full();
    label.relative().mx(px(-6.)).px(px(6.)).rounded(px(8.)).bg(theme::glow(0.13)).child(place)
}

/// Строка списка выбора: у выбранного варианта светлый кружок с галочкой.
pub(super) fn check_row(id: impl Into<ElementId>, text: &str, on: bool) -> Stateful<Div> {
    row()
        .id(id)
        .cursor_pointer()
        .child(label(text, ""))
        .children(on.then(|| {
            div()
                .size(px(20.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(c(theme::ACCENT))
                .child(icon(IconName::Check, 13., theme::ON_ACCENT))
        }))
}

pub(super) fn section_title(text: &str) -> Div {
    let title = div()
        .flex_none()
        .px(px(theme::ROW_INSET))
        .pt_4()
        .text_size(theme::text(theme::T_SECTION))
        .text_color(c(theme::SUB))
        .child(text.to_uppercase());
    spotted(text, title)
}

pub(super) fn note(text: &str) -> Div {
    div().flex_none().px(px(theme::ROW_INSET)).pt_1().text_size(theme::text(12.)).text_color(c(theme::SUB)).child(text.to_string())
}

/// Переключатель, как в macOS.
pub(super) fn switch(on: bool) -> Switch {
    Switch { on }
}

/// Ручка переезжает, дорожка перекрашивается. Строке с переключателем нужен свой `id`.
#[derive(IntoElement)]
pub(super) struct Switch {
    on: bool,
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let on = self.on;
        let v = motion::value("switch", f32::from(u8::from(on)), theme::SWITCH_MOVE, window, cx);
        // Цвет акцента или темы подставляется сам, см. `theme::shade`.
        let track = theme::SWITCH_ON;
        // Как в Material: у выключенного рамка и маленькая ручка, у включённого — большая.
        if crate::extras::tweak(|t| t.material_switch) {
            let knob = 10. + 6. * v;
            let ink = if on { theme::SWITCH_KNOB } else { theme::SUB };
            return div()
                .relative()
                .w(px(40.))
                .h(px(22.))
                .flex_none()
                .rounded_full()
                .child(div().absolute().top_0().left_0().size_full().rounded_full().border_2().border_color(c(theme::SUB)).opacity(1. - v))
                .child(div().absolute().top_0().left_0().size_full().rounded_full().bg(c(track)).opacity(v))
                .child(div().absolute().top(px((22. - knob) / 2.)).left(px(11. + 18. * v - knob / 2.)).size(px(knob)).rounded_full().bg(c(ink)));
        }
        div()
            .relative()
            .w(px(44.))
            .h(px(20.))
            .flex_none()
            .rounded_full()
            .bg(c(theme::SWITCH_OFF))
            .child(div().absolute().top_0().left_0().size_full().rounded_full().bg(c(track)).opacity(v))
            // Под нажатием ручка вытягивается к середине дорожки, как в macOS.
            .child(touch::live(move |look| {
                let long = 4. * look.press.clamp(0., 1.);
                div()
                    .absolute()
                    .top(px(2.))
                    .left(px(2. + (14. - long) * v))
                    .w(px(26. + long))
                    .h(px(16.))
                    .rounded_full()
                    .bg(c(theme::SWITCH_KNOB))
                    .into_any_element()
            }))
    }
}

/// Ползунок: доля от 0 до 1. `set` зовётся на каждый сдвиг, `done` — когда ручку отпустили.
pub(super) fn slider(id: impl Into<ElementId>, at: f32, set: impl Fn(f32, &mut Window, &mut App) + 'static, done: impl Fn(&mut Window, &mut App) + 'static) -> Slider {
    Slider { id: id.into(), at: at.clamp(0., 1.), set: Rc::new(set), done: Rc::new(done), night: theme::night() }
}

#[derive(IntoElement)]
pub(super) struct Slider {
    id: ElementId,
    at: f32,
    set: Rc<dyn Fn(f32, &mut Window, &mut App)>,
    done: Rc<dyn Fn(&mut Window, &mut App)>,
    /// Лежит на чёрном. Рисуется ползунок позже, чем строится, и сам этого уже не узнает.
    night: bool,
}

const KNOB: f32 = 16.;

/// Доля под указателем: края ручки не выходят за дорожку.
fn slid(x: Pixels, track: Bounds<Pixels>) -> f32 {
    let room = (track.size.width - px(KNOB)).max(px(1.));
    ((x - track.origin.x - px(KNOB / 2.)) / room).clamp(0., 1.)
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.night { theme::at_night(|| self.build(window, cx)) } else { self.build(window, cx) }
    }
}

impl Slider {
    fn build(self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        // Где дорожка и держат ли ручку.
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| (Bounds::<Pixels>::default(), false));
        let at = self.at;
        let (down, set, moving, done) = (state.clone(), self.set.clone(), self.set, self.done);
        let line = |color: u32| div().absolute().top(px((KNOB - 4.) / 2.)).left_0().h(px(4.)).rounded_full().bg(c(color));
        div()
            .id(self.id)
            .relative()
            .w_full()
            .h(px(KNOB))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                cx.stop_propagation();
                let track = down.update(cx, |s, _| {
                    s.1 = true;
                    s.0
                });
                set(slid(ev.position.x, track), window, cx);
            })
            .child(line(theme::SWITCH_OFF).w_full())
            .child(line(theme::SWITCH_ON).w(relative(at)))
            .child(
                // Ручка ездит по дорожке, укороченной на свою ширину.
                div().absolute().top_0().left_0().h_full().w_full().pr(px(KNOB)).child(
                    div().relative().size_full().child(div().absolute().top_0().left(relative(at)).size(px(KNOB)).rounded_full().bg(c(theme::SWITCH_KNOB))),
                ),
            )
            .child(
                canvas(
                    |bounds, _, _| bounds,
                    move |_, bounds, window, cx| {
                        if state.read(cx).0 != bounds {
                            state.update(cx, |s, _| s.0 = bounds);
                        }
                        let held = state.clone();
                        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble && held.read(cx).1 && ev.pressed_button == Some(MouseButton::Left) {
                                moving(slid(ev.position.x, bounds), window, cx);
                            }
                        });
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture && state.read(cx).1 {
                                state.update(cx, |s, _| s.1 = false);
                                done(window, cx);
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}

/// Строка карточки с ползунком под подписью, справа — нынешнее значение.
pub(super) fn slider_row(label: &str, value: String, slider: Slider) -> AnyElement {
    div()
        .px(px(theme::ROW_INSET))
        .py_2()
        .text_size(theme::text(theme::T_SETTING))
        .child(div().flex().justify_between().gap_4().child(spotted(label, div().child(label.to_string()))).child(div().text_color(c(theme::SUB)).child(value)))
        .child(div().pt_2().pb_1().child(slider))
        .into_any_element()
}

/// Окно поверх затемнения. `priority` — кто кого перекрывает.
/// Появляется само; у каждого места вызова своё появление.
#[allow(dead_code)] // окна, которым плавный уход не нужен
#[track_caller]
pub(super) fn overlay(card: impl IntoElement) -> Div {
    let id = ElementId::CodeLocation(*std::panic::Location::caller());
    let dim = motion::enter(shade(), ElementId::NamedChild(id.clone().into(), "dim".into()), theme::BOX, |el, t| el.opacity(t));
    let card = motion::enter(fitted(card), id, theme::BOX, rise);
    overlay_base().child(dim).child(card)
}

/// Окно, чьё проявление `shown` (0..1) ведёт вызывающий: так оно может и уходить плавно.
#[track_caller]
pub(super) fn overlay_at(card: impl IntoElement, shown: f32) -> Div {
    overlay_base().child(shade().opacity(shown)).child(rise(fitted(card), shown))
}

/// Окно не выше окна программы: в низком его содержимое прокручивается.
#[track_caller]
fn fitted(card: impl IntoElement) -> Div {
    let id = ElementId::CodeLocation(*std::panic::Location::caller());
    let inner = div().id(ElementId::NamedChild(id.into(), "fit".into())).min_h_0().overflow_y_scroll().child(card);
    div().relative().max_h_full().flex().flex_col().child(inner)
}

fn overlay_base() -> Div {
    div().absolute().top_0().left_0().size_full().occlude().flex().items_center().justify_center()
}

fn shade() -> Div {
    div().absolute().top_0().left_0().size_full().bg(hsla(0., 0., 0., theme::scrim()))
}

fn rise(card: Div, t: f32) -> Div {
    card.opacity(t).top(px((1.0 - t) * 14.0))
}

/// Листок диалога: тёмный, с тонкой обводкой; внутри карточки и капсулы.
pub(super) fn sheet(width: f32) -> Div {
    div()
        .w(px(width))
        .p_4()
        .flex()
        .flex_col()
        .gap_3()
        .text_size(theme::text(theme::T_SETTING))
        .rounded(px(theme::R_PANEL))
        .bg(c(theme::BACKDROP))
        .border_1()
        .border_color(c(theme::BORDER))
}

/// Заголовок по центру, кнопка закрытия слева.
pub(super) fn sheet_header(title: &str, close: impl IntoElement) -> Div {
    div()
        .h(px(34.))
        .relative()
        .flex()
        .items_center()
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .text_size(theme::text(theme::T_TITLE))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_string()),
        )
        .child(close)
}

/// Поле ввода капсулой.
pub(super) fn field(input: &Entity<InputState>) -> Div {
    text_menu(capsule().px_3().py_1(), input).child(Input::new(input).appearance(false).bordered(false).text_color(c(theme::FG)))
}

/// Окно, которое показывает меню полей ввода: поля рисуются и там, где его под рукой нет.
pub(super) struct Host(pub(super) WeakEntity<super::Cielgram>);

impl Global for Host {}

/// Правый щелчок по `holder` открывает наше меню правки для `input` вместо системного.
pub(super) fn text_menu(holder: Div, input: &Entity<InputState>) -> Div {
    let input = input.clone();
    holder.capture_any_mouse_down(move |ev, window, cx| {
        if ev.button != MouseButton::Right {
            return;
        }
        let Some(host) = cx.try_global::<Host>().map(|h| h.0.clone()) else { return };
        let shown = host.update(cx, |this, cx| this.open_input_menu(input.clone(), ev.position, window, cx));
        if shown.unwrap_or(false) {
            cx.stop_propagation();
        }
    })
}

/// Поле без рамки, с нашим меню.
pub(super) fn plain(input: &Entity<InputState>) -> Div {
    text_menu(div().w_full(), input).child(Input::new(input).appearance(false).bordered(false).text_color(c(theme::FG)))
}

/// Главная кнопка окна во всю ширину.
pub(super) fn primary(id: &'static str, text: &str) -> Stateful<Div> {
    let (bg, ink) = theme::on_colors();
    wide(id, text, bg, ink)
}

/// Кнопка во всю ширину своего цвета.
fn wide(id: &'static str, text: &str, bg: u32, ink: u32) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(40.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .text_color(c(ink))
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .plate(c(bg), None, ink)
        .child(text.to_string())
}

/// Главная кнопка необратимого действия: красная.
pub(super) fn danger(id: &'static str, text: &str) -> Stateful<Div> {
    wide(id, text, theme::DIALOG_DANGER, 0xffffff)
}

/// Кнопка действия в вопросе: красная, если что-то удаляет или отбирает, иначе серая.
pub(super) fn answer(id: &'static str, text: &str, destructive: bool) -> Stateful<Div> {
    if destructive { danger(id, text) } else { wide(id, text, theme::DIALOG_NEUTRAL, 0xffffff) }
}

/// «Отмена» рядом с действием.
pub(super) fn cancel(id: &'static str, text: &str) -> Stateful<Div> {
    wide(id, text, theme::DIALOG_CANCEL, theme::FG)
}

/// Короткий вопрос: текст по центру, под ним две кнопки в ряд, отмена слева.
/// `shown` 0..1 — проявление: окно растёт от 0.65 до своего размера. Масштаба для
/// блоков у GPUI нет, поэтому растут сами размеры и шрифт.
pub(super) fn confirm(text: &str, yes: Stateful<Div>, no: Stateful<Div>, shown: f32) -> Div {
    let k = 0.65 + 0.35 * shown;
    // Сам вопрос жирным, пояснение после него обычным и серым.
    let (title, rest) = match text.find("? ") {
        Some(at) => (&text[..=at], text[at + 2..].trim()),
        None => (text, ""),
    };
    let lines = title.lines().map(|line| div().font_weight(FontWeight::SEMIBOLD).child(line.to_string()));
    let rest = rest.lines().map(|line| div().text_size(theme::text(theme::T_BODY * k)).text_color(c(theme::DIALOG_TEXT)).child(line.to_string()));
    let button = |b: Stateful<Div>| b.flex_1().h(px(40. * k));
    sheet(theme::DIALOG_SMALL * k)
        .p(px(16. * k))
        .gap(px(12. * k))
        .text_size(theme::text(theme::T_SETTING * k))
        .rounded(px(theme::R_DIALOG * k))
        .bg(c(theme::DIALOG_BG))
        .when(extras::glass(), |d| d.border_1().border_color(rim()))
        .child(div().w_full().py(px(8. * k)).flex().flex_col().gap_1().text_center().children(lines).children(rest))
        .child(div().flex().gap(px(8. * k)).child(button(no)).child(button(yes)))
}

/// Список с прокруткой на скруглённой подложке. Отступ сверху и снизу держит
/// обрезанную строку внутри подложки, не в её углах.
pub(super) fn scroll_card(id: &'static str, height: f32, rows: Vec<AnyElement>) -> Div {
    let list = card(rows).bg(transparent_black()).rounded_none();
    div()
        .h(px(height))
        .flex_none()
        .py_1()
        .rounded(px(theme::R_BOX))
        .bg(c(theme::PANEL))
        .child(div().id(id).size_full().overflow_y_scroll().child(list))
}

/// Поле ввода строкой карточки: текст начинается там же, где подписи соседних строк.
pub(super) fn row_input(input: &Entity<InputState>) -> Div {
    text_menu(div().px(px(2.)).py_2(), input).child(Input::new(input).appearance(false).bordered(false).text_color(c(theme::FG)))
}

/// Текстовая ссылка под главной кнопкой.
pub(super) fn link(id: &'static str, text: &str) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .justify_center()
        .text_sm()
        .text_color(c(theme::link(false)))
        .cursor_pointer()
        .sense()
        .child({
            let text = text.to_string();
            touch::live(move |look| div().opacity(1. - 0.15 * look.hover - 0.25 * look.press.clamp(0., 1.)).child(text).into_any_element())
        })
}

/// Дорожка для переключателя вариантов.
pub(super) fn segments() -> Div {
    div().flex().gap_1().p(px(3.)).rounded_full().bg(c(theme::PANEL))
}

pub(super) fn segment(id: &'static str, text: &str, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_1()
        .py_1()
        .flex()
        .justify_center()
        .rounded_full()
        .text_sm()
        .cursor_pointer()
        .relative()
        .child(motion::Highlight { on, color: theme::DIALOG_ACTIVE })
        .wash(theme::glow(0.05))
        .child(div().relative().child(text.to_string()))
}

/// Значок программы на экранах входа.
pub(super) fn logo() -> Div {
    static PICTURES: [std::sync::OnceLock<Option<std::sync::Arc<Image>>>; crate::appicon::LOOKS.len()] = [const { std::sync::OnceLock::new() }; crate::appicon::LOOKS.len()];
    let look = crate::appicon::chosen();
    let picture = PICTURES[look].get_or_init(|| {
        let png = crate::appicon::png(&crate::appicon::picture(look, 256)?)?;
        Some(std::sync::Arc::new(Image::from_bytes(ImageFormat::Png, png)))
    });
    div().size(px(88.)).flex_none().children(picture.clone().map(|p| img(p).size_full()))
}
