//! Окошки уведомлений в углу экрана вместо уведомлений Windows, как в Telegram Desktop:
//! щелчок открывает чат, крестик или правая кнопка закрывают окошко, фокус не забирается.
//! Под курсором появляется «Ответить», при двух и больше — «Скрыть все», лишние ждут в очереди.
//! Пока за компьютером никого нет, окошки ждут; после первого движения висят три секунды
//! и тают четыре. Стоило навести курсор и увести — тают сразу.

use super::touch::Touch as _;
use std::{
    cell::RefCell,
    collections::VecDeque,
    path::PathBuf,
    sync::atomic::{AtomicIsize, AtomicU64, Ordering},
    time::{Duration, Instant},
};

use gpui_kit::{
    assets::IconName,
    base::ElementExt as _,
    component::input::{self, InputEvent, Textarea, TextareaState},
    prelude::FluentBuilder as _,
    *,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::{Cielgram, mac, motion};
use crate::theme::{self, c};
use crate::lang::tr;
use crate::tray::{Answer, Note};

const WIDTH: f32 = 320.;
const HEIGHT: f32 = 86.;
const GAP: f32 = 8.;
const MARGIN: f32 = 12.;
const HIDE_ALL_HEIGHT: f32 = 36.;
/// Поле ответа: от одной строки до трёх.
const REPLY_MIN: f32 = 37.;
const REPLY_MAX: f32 = 73.;
/// Сколько окошко ждёт после того, как человек зашевелился, и сколько потом тает.
const STAY: Duration = Duration::from_secs(3);
const FADE: Duration = Duration::from_secs(4);
/// За это время растаявшее наполовину возвращается под курсором.
const BACK: Duration = Duration::from_millis(150);
const TICK: Duration = Duration::from_millis(50);
/// Больше не копим: пока человека нет, чаты всё равно помнят непрочитанное.
const QUEUE: usize = 50;

/// Когда окошку пора уходить.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    /// За компьютером никого.
    Waiting,
    Counting(Instant),
    Fading(Instant),
    /// Курсор на одном из окошек или пишут ответ.
    Held,
}

impl Phase {
    fn next(self, now: Instant, moved: bool, held: bool) -> Self {
        match self {
            _ if held => Self::Held,
            // Курсор увели: тает сразу, без трёх секунд ожидания.
            Self::Held => Self::Fading(now),
            Self::Waiting if moved => Self::Counting(now + STAY),
            Self::Counting(until) if now >= until => Self::Fading(now),
            other => other,
        }
    }

    /// Сначала гаснет еле заметно, к концу быстро.
    fn opacity(self, now: Instant) -> f32 {
        match self {
            Self::Fading(since) => {
                let t = (now.saturating_duration_since(since).as_secs_f32() / FADE.as_secs_f32()).min(1.);
                (1. - t * t).sqrt()
            }
            _ => 1.,
        }
    }

    fn over(self, now: Instant) -> bool {
        matches!(self, Self::Fading(since) if now.saturating_duration_since(since) >= FADE)
    }
}

struct Open {
    id: u64,
    account: u32,
    chat: i64,
    hwnd: isize,
    toast: WeakEntity<Toast>,
    replying: bool,
}

#[derive(Default)]
struct Stack {
    /// Открытые окошки, старые впереди.
    open: Vec<Open>,
    /// Не поместившиеся: покажутся, когда освободится место.
    queue: VecDeque<(Note, Option<PathBuf>)>,
    /// Кнопка «Скрыть все».
    hide_all: Option<(isize, WeakEntity<HideAll>)>,
    ticking: bool,
}

thread_local! {
    /// Только главный поток.
    static STACK: RefCell<Stack> = RefCell::default();
    /// Окошки, в которых пишут ответ: им щелчок отдаёт фокус.
    static TYPING: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
}

/// Принимает уведомления из очереди и открывает для них окошки.
pub(super) fn start(window: &mut Window, cx: &mut Context<Cielgram>) {
    // Экран у каждого аккаунта свой, а очередь одна: задача прежнего экрана отменяется,
    // иначе она забрала бы себе следующее уведомление и потеряла его.
    thread_local!(static READER: RefCell<Option<Task<()>>> = const { RefCell::new(None) });
    let notes = crate::tray::notes();
    let task = cx.spawn_in(window, async move |this, cx| {
        while let Ok(note) = notes.recv().await {
            let shown = this.update(cx, |this, cx| {
                // В памяти фото только у открытого аккаунта, у остальных берём с диска.
                let picture = this.avatars.get(&note.chat).filter(|_| note.account == crate::tray::account()).cloned();
                let picture = picture.or_else(|| photo_on_disk(note.account, note.chat));
                show(note, picture, cx);
            });
            if shown.is_err() {
                break;
            }
        }
    });
    READER.set(Some(task));
    demo(cx);
}

/// Уже скачанное фото чата любого аккаунта.
fn photo_on_disk(account: u32, chat: i64) -> Option<PathBuf> {
    let path = crate::accounts::dir_of(&crate::data_dir(), account).join("avatars").join(format!("{chat}.jpg"));
    path.is_file().then_some(path)
}

/// `CIEL_DEMO_TOAST=1`: несколько примеров через пару секунд после запуска демо.
fn demo(cx: &mut Context<Cielgram>) {
    if !crate::desktop::demo() || std::env::var_os("CIEL_DEMO_TOAST").is_none() {
        return;
    }
    cx.spawn(async move |_, cx| {
        cx.background_executor().timer(Duration::from_secs(2)).await;
        let answer = |to| Some(Answer { msg: 1, to });
        crate::tray::post(Note { account: crate::tray::account(), chat: 1, title: "Анна".into(), sender: None, text: "привет! ты где?".into(), silent: false, tone: None, answer: answer(None) });
        crate::tray::post(Note { account: crate::tray::account(), chat: 2, title: "Рабочий чат".into(), sender: Some("Борис".into()), text: "Скинул макет, посмотри, когда будет минутка".into(), silent: false, tone: None, answer: answer(Some(1)) });
        crate::tray::notify(3, "Очень длинное название канала, которое не помещается", "И очень длинный текст сообщения, который должен переноситься на вторую строку и обрываться многоточием в конце 🙂");
    })
    .detach();
}

/// Не мешаем полноэкранной игре и показу презентации — Windows свои уведомления тоже прятала.
fn busy() -> bool {
    use windows_sys::Win32::UI::Shell::*;
    let mut state = 0;
    let asked = unsafe { SHQueryUserNotificationState(&mut state) } == 0;
    asked && matches!(state, QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
}

fn show(note: Note, picture: Option<PathBuf>, cx: &mut App) {
    let demo = crate::desktop::demo();
    let now = crate::alerts::get();
    // Программа закрыта кодом: ни имени, ни текста, ни фото.
    let (note, picture) = if crate::passcode::locked() {
        let text = tr("Новое уведомление", "New notification").to_string();
        (Note { title: "CielGram".into(), sender: None, text, answer: None, ..note }, None)
    } else {
        (note, picture)
    };
    if !demo {
        if !now.over_fullscreen && busy() {
            return;
        }
        if !note.silent && now.sound {
            crate::chime::play(note.tone.and_then(crate::tg::tone_file), now.volume);
        }
    }
    let room = STACK.with_borrow_mut(|s| {
        let room = s.open.len() < usize::from(now.count.max(1)) && s.queue.is_empty();
        if room {
            return Some((note, picture));
        }
        s.queue.push_back((note, picture));
        if s.queue.len() > QUEUE {
            s.queue.pop_front();
        }
        None
    });
    match room {
        Some((note, picture)) => open(note, picture, cx),
        None => sync_hide_all(cx),
    }
}

/// Маленькое окно поверх остальных в выбранном углу экрана; на место в стопке его ставит `restack`.
fn popup(height: f32, cx: &App) -> Option<WindowOptions> {
    let now = crate::alerts::get();
    // Демо не вылезает на главный экран.
    let main = cx.primary_display().map(|d| d.id());
    let mut others = cx.displays().into_iter().filter(|d| Some(d.id()) != main);
    let chosen = if crate::desktop::demo() { Some(0) } else { usize::from(now.display).checked_sub(1) };
    // Экран могли отключить: тогда на основном.
    let display = chosen.and_then(|i| others.nth(i)).or_else(|| cx.primary_display())?;
    let area = display.visible_bounds();
    let corner = point(
        if now.corner.left() { area.origin.x + px(MARGIN) } else { area.origin.x + area.size.width - px(WIDTH + MARGIN) },
        if now.corner.top() { area.origin.y + px(MARGIN) } else { area.origin.y + area.size.height - px(height + MARGIN) },
    );
    Some(WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(corner, size(px(WIDTH), px(height))))),
        display_id: Some(display.id()),
        kind: WindowKind::PopUp,
        focus: false,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        titlebar: None,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    })
}

fn native(window: &Window) -> isize {
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

fn open(note: Note, picture: Option<PathBuf>, cx: &mut App) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let Some(options) = popup(HEIGHT, cx) else { return };
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    // Место занимаем сразу: пока окно создаётся, уже может прийти следующее уведомление.
    let (account, chat) = (note.account, note.chat);
    STACK.with_borrow_mut(|s| s.open.push(Open { id, account, chat, hwnd: 0, toast: WeakEntity::new_invalid(), replying: false }));
    gpui_kit::open_window(options, cx, move |window, cx| {
        let hwnd = native(window);
        let toast = cx.new(|_| Toast::new(id, note, picture));
        if hwnd != 0 {
            keep_in_background(hwnd as HWND);
            let kept = STACK.with_borrow_mut(|s| {
                let slot = s.open.iter_mut().find(|o| o.id == id);
                slot.map(|o| (o.hwnd, o.toast) = (hwnd, toast.downgrade())).is_some()
            });
            // Пока открывалось, чат уже могли прочитать.
            if !kept {
                destroy(hwnd);
            }
            sync_hide_all(cx);
            restack(cx);
            tick(cx);
        }
        toast
    })
    .detach_and_log_err(cx);
}

/// «Скрыть все» есть, пока окошек вместе с очередью больше одного.
fn sync_hide_all(cx: &mut App) {
    enum Do {
        Open,
        Close(isize),
        Nothing,
    }
    let what = STACK.with_borrow_mut(|s| {
        let wanted = !s.open.is_empty() && s.open.len() + s.queue.len() > 1;
        match (wanted, s.hide_all.as_ref().map(|(hwnd, _)| *hwnd)) {
            (true, None) => {
                // Занимаем место сразу: окно открывается не мгновенно.
                s.hide_all = Some((0, WeakEntity::new_invalid()));
                Do::Open
            }
            (false, Some(hwnd)) => {
                s.hide_all = None;
                Do::Close(hwnd)
            }
            _ => Do::Nothing,
        }
    });
    match what {
        Do::Open => {
            // Отдельной задачей: звать могут изнутри открытия другого окна.
            cx.spawn(async |cx| {
                cx.update(|cx| {
                    let Some(options) = popup(HIDE_ALL_HEIGHT, cx) else { return };
                    gpui_kit::open_window(options, cx, |window, cx| {
                        let hwnd = native(window);
                        let view = cx.new(|_| HideAll { over: false, alpha: 1. });
                        if hwnd != 0 {
                            keep_in_background(hwnd as HWND);
                            let kept = STACK.with_borrow_mut(|s| match &mut s.hide_all {
                                Some(slot) if slot.0 == 0 => {
                                    *slot = (hwnd, view.downgrade());
                                    true
                                }
                                _ => false,
                            });
                            if kept { restack(cx) } else { destroy(hwnd) }
                        }
                        view
                    })
                    .detach_and_log_err(cx);
                });
            })
            .detach();
        }
        Do::Close(hwnd) if hwnd != 0 => destroy(hwnd),
        _ => {}
    }
}

/// Курсор над этим окном.
fn under_cursor(hwnd: isize) -> bool {
    let mut at = POINT { x: 0, y: 0 };
    hwnd != 0 && unsafe { GetCursorPos(&mut at) != 0 && WindowFromPoint(at) == hwnd as HWND }
}

/// Один таймер на всю стопку: наведение на любое окошко держит все, уход отпускает все.
fn tick(cx: &mut App) {
    if STACK.with_borrow_mut(|s| std::mem::replace(&mut s.ticking, true)) {
        return;
    }
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(TICK).await;
            let alive = cx.update(|cx| {
                let (toasts, hide_all, replying) = STACK.with_borrow(|s| {
                    let toasts: Vec<(u64, isize, WeakEntity<Toast>)> = s.open.iter().filter(|o| o.hwnd != 0).map(|o| (o.id, o.hwnd, o.toast.clone())).collect();
                    (toasts, s.hide_all.clone(), s.open.iter().any(|o| o.replying))
                });
                if STACK.with_borrow(|s| s.open.is_empty()) {
                    STACK.with_borrow_mut(|s| s.ticking = false);
                    return false;
                }
                let hide_over = hide_all.as_ref().is_some_and(|(hwnd, _)| under_cursor(*hwnd));
                let overs: Vec<bool> = toasts.iter().map(|(_, hwnd, _)| under_cursor(*hwnd)).collect();
                let held = replying || hide_over || overs.contains(&true);
                let (now, input) = (Instant::now(), last_input());
                let (mut gone, mut alpha) = (Vec::new(), 0f32);
                for ((id, _, toast), over) in toasts.into_iter().zip(overs) {
                    let ended = toast.update(cx, |toast, cx| {
                        toast.step(now, input, held, over, cx);
                        alpha = alpha.max(toast.alpha(now));
                        toast.phase.over(now)
                    });
                    if ended.unwrap_or(true) {
                        gone.push(id);
                    }
                }
                if let Some((_, button)) = hide_all {
                    let _ = button.update(cx, |button, cx| {
                        if (button.over, button.alpha) != (hide_over, alpha) {
                            (button.over, button.alpha) = (hide_over, alpha);
                            cx.notify();
                        }
                    });
                }
                if !gone.is_empty() {
                    close(|o| gone.contains(&o.id), cx);
                } else if replying {
                    // Поле ответа растёт вместе с текстом: остальные подвигаются.
                    restack(cx);
                }
                true
            });
            if !alive {
                break;
            }
        }
    })
    .detach();
}

static ORIGINAL: AtomicIsize = AtomicIsize::new(0);

/// GPUI по щелчку активирует окно; уведомление не должно отнимать фокус у игры или редактора.
unsafe extern "system" fn quiet(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_MOUSEACTIVATE && !TYPING.with_borrow(|t| t.contains(&(hwnd as isize))) {
        return MA_NOACTIVATE as LRESULT;
    }
    unsafe {
        let original: WNDPROC = std::mem::transmute::<isize, WNDPROC>(ORIGINAL.load(Ordering::Relaxed));
        CallWindowProcW(original, hwnd, msg, wp, lp)
    }
}

fn keep_in_background(hwnd: HWND) {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_NOACTIVATE as isize);
        ORIGINAL.store(GetWindowLongPtrW(hwnd, GWLP_WNDPROC), Ordering::Relaxed);
        SetWindowLongPtrW(hwnd, GWLP_WNDPROC, quiet as *const () as isize);
        // Режим стримера: окошко тоже не попадает в захват экрана.
        crate::privacy::cover(hwnd);
    }
}

fn destroy(hwnd: isize) {
    TYPING.with_borrow_mut(|t| t.retain(|h| *h != hwnd));
    unsafe { PostMessageW(hwnd as HWND, WM_CLOSE, 0, 0) };
}

/// Закрывает отобранные окошки, достаёт из очереди следующие и сдвигает стопку к углу.
fn close(which: impl Fn(&Open) -> bool, cx: &mut App) {
    let (gone, next) = STACK.with_borrow_mut(|s| {
        let mut gone = Vec::new();
        s.open.retain(|o| {
            let out = which(o);
            if out {
                gone.push(o.hwnd);
            }
            !out
        });
        let room = usize::from(crate::alerts::get().count.max(1)).saturating_sub(s.open.len());
        let next: Vec<_> = if gone.is_empty() { Vec::new() } else { s.queue.drain(..room.min(s.queue.len())).collect() };
        (gone, next)
    });
    if gone.is_empty() {
        return;
    }
    gone.into_iter().filter(|hwnd| *hwnd != 0).for_each(destroy);
    for (note, picture) in next {
        open(note, picture, cx);
    }
    sync_hide_all(cx);
    restack(cx);
}

/// «Скрыть все», а ещё программу закрыли кодом: убирается всё вместе с очередью.
pub(super) fn dismiss_all(cx: &mut App) {
    STACK.with_borrow_mut(|s| s.queue.clear());
    close(|_| true, cx);
}

/// Чат открыли или прочитали: его окошки больше не нужны.
pub(super) fn dismiss(chat: i64, cx: &mut App) {
    let account = crate::tray::account();
    forget(account, chat, cx);
}

fn forget(account: u32, chat: i64, cx: &mut App) {
    STACK.with_borrow_mut(|s| s.queue.retain(|(n, _)| n.account != account || n.chat != chat));
    close(|o| o.account == account && o.chat == chat, cx);
    sync_hide_all(cx);
}

/// Расставляет окошки стопкой от выбранного угла, новое — у самого края, «Скрыть все» — дальше всех.
fn restack(cx: &mut App) {
    // Отдельной задачей: перемещение окна сразу зовёт обработчики GPUI, пока приложение занято.
    cx.foreground_executor()
        .spawn(async {
            let windows: Vec<isize> = STACK.with_borrow(|s| s.open.iter().rev().map(|o| o.hwnd).chain(s.hide_all.as_ref().map(|(hwnd, _)| *hwnd)).collect());
            let mut shift = 0;
            for hwnd in windows.into_iter().filter(|h| *h != 0) {
                shift += unsafe { put(hwnd as HWND, shift) };
            }
        })
        .detach();
}

/// Ставит окно в `shift` точках от угла и возвращает, сколько оно заняло вместе с отступом.
unsafe fn put(hwnd: HWND, shift: i32) -> i32 {
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    unsafe {
        let mut own: RECT = std::mem::zeroed();
        let mut card: RECT = std::mem::zeroed();
        let mut start: POINT = std::mem::zeroed();
        let mut monitor: MONITORINFO = std::mem::zeroed();
        monitor.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetWindowRect(hwnd, &mut own) == 0
            || GetClientRect(hwnd, &mut card) == 0
            || ClientToScreen(hwnd, &mut start) == 0
            || GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut monitor) == 0
        {
            return 0;
        }
        let scale = GetDpiForWindow(hwnd) as f32 / 96.;
        let (gap, margin) = ((GAP * scale) as i32, (MARGIN * scale) as i32);
        // Вокруг карточки у окна есть невидимые поля: отступы считаются от самой карточки.
        let corner = crate::alerts::get().corner;
        let x = if corner.left() { monitor.rcWork.left + margin } else { monitor.rcWork.right - margin - card.right } - (start.x - own.left);
        let y = if corner.top() { monitor.rcWork.top + margin + shift } else { monitor.rcWork.bottom - margin - card.bottom - shift } - (start.y - own.top);
        if (own.left, own.top) != (x, y) {
            SetWindowPos(hwnd, std::ptr::null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        card.bottom + gap
    }
}

/// Когда человек в последний раз трогал мышь или клавиатуру.
fn last_input() -> u32 {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe { GetLastInputInfo(&mut info) };
    info.dwTime
}

struct Toast {
    id: u64,
    note: Note,
    picture: Option<PathBuf>,
    phase: Phase,
    /// Когда окошко появилось: до первого движения после этого оно ждёт.
    born: u32,
    /// Курсор над этим окошком.
    over: bool,
    /// Откуда и с какого мгновения возвращается растаявшее.
    back: Option<(f32, Instant)>,
    reply: Option<Entity<TextareaState>>,
    /// Высота поля ответа, как оно нарисовалось.
    area: f32,
}

impl Toast {
    fn new(id: u64, note: Note, picture: Option<PathBuf>) -> Self {
        Self { id, note, picture, phase: Phase::Waiting, born: last_input(), over: false, back: None, reply: None, area: 0. }
    }

    fn alpha(&self, now: Instant) -> f32 {
        match (self.phase, self.back) {
            (Phase::Held, Some((from, at))) => {
                let t = (now.saturating_duration_since(at).as_secs_f32() / BACK.as_secs_f32()).min(1.);
                from + (1. - from) * t
            }
            (phase, _) => phase.opacity(now),
        }
    }

    fn step(&mut self, now: Instant, input: u32, held: bool, over: bool, cx: &mut Context<Self>) {
        // Фото могло докачаться уже после появления окошка.
        if self.picture.is_none() {
            self.picture = photo_on_disk(self.note.account, self.note.chat);
            if self.picture.is_some() {
                cx.notify();
            }
        }
        let next = self.phase.next(now, input != self.born, held);
        if next != self.phase {
            if next == Phase::Held {
                self.back = Some((self.phase.opacity(now), now));
            }
            self.phase = next;
            cx.notify();
        }
        if over != self.over {
            self.over = over;
            cx.notify();
        }
    }

    /// Под окошком открывается поле ответа; только с этого щелчка оно берёт фокус.
    fn start_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hwnd = native(window);
        if self.reply.is_some() || hwnd == 0 {
            return;
        }
        let field = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 3).submit_on_enter(true).placeholder(tr("Написать сообщение…", "Write a message…")));
        cx.subscribe_in(&field, window, |this, _, ev: &InputEvent, _, cx| {
            // Shift+Enter переносит строку, Enter и Ctrl+Enter отправляют.
            if let InputEvent::PressEnter { secondary, shift } = ev {
                if *secondary || !*shift {
                    this.send(cx);
                }
            }
        })
        .detach();
        self.reply = Some(field.clone());
        let id = self.id;
        STACK.with_borrow_mut(|s| s.open.iter_mut().filter(|o| o.id == id).for_each(|o| o.replying = true));
        TYPING.with_borrow_mut(|t| t.push(hwnd));
        self.grow(REPLY_MIN, window, cx);
        // Отдельной задачей: смена фокуса сразу зовёт обработчики окна.
        cx.spawn_in(window, async move |_, cx| {
            unsafe {
                let hwnd = hwnd as HWND;
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & !(WS_EX_NOACTIVATE as isize));
                SetForegroundWindow(hwnd);
            }
            let _ = cx.update(|window, cx| {
                window.activate_window();
                field.update(cx, |s, cx| s.focus(window, cx));
            });
        })
        .detach();
        cx.notify();
    }

    fn grow(&mut self, area: f32, window: &mut Window, cx: &mut Context<Self>) {
        let area = area.clamp(REPLY_MIN, REPLY_MAX);
        if (area - self.area).abs() < 0.5 {
            return;
        }
        self.area = area;
        window.defer(cx, move |window, _| window.resize(size(px(WIDTH), px(HEIGHT + area))));
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let (Some(field), Some(answer)) = (&self.reply, self.note.answer) else { return };
        let text = field.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let (account, chat) = (self.note.account, self.note.chat);
        crate::tray::replied(crate::tray::Replied { account, chat, answer, text });
        // Ответили — остальные окошки этого чата тоже не нужны.
        cx.defer(move |cx| forget(account, chat, cx));
    }

    fn reply_button(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("toast-answer")
            .px_2()
            .py_1()
            .rounded(px(theme::R_BUTTON))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(theme::link(false)))
            .wash(c(theme::DIALOG_OVER))
            .child(tr("ОТВЕТИТЬ", "REPLY"))
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.start_reply(window, cx);
            }))
            .into_any_element()
    }

    fn reply_area(&self, field: &Entity<TextareaState>, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.weak_entity();
        let id = self.id;
        div()
            .w_full()
            .flex()
            .items_end()
            .border_t_1()
            .border_color(c(theme::BORDER))
            .on_prepaint(move |bounds, window, cx| {
                let _ = weak.update(cx, |this, cx| this.grow(f32::from(bounds.size.height), window, cx));
            })
            // Esc убирает окошко вместе с начатым ответом.
            .capture_action(move |_: &input::Escape, _, cx| {
                cx.stop_propagation();
                cx.defer(move |cx| close(|o| o.id == id, cx));
            })
            .child(div().flex_1().min_w_0().text_size(px(13.)).child(Textarea::new(field).appearance(false).bordered(false)))
            .child(
                div()
                    .id("toast-send")
                    .flex_none()
                    .size(px(36.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .wash(c(theme::DIALOG_OVER))
                    .child(mac::icon(IconName::Send, 18., theme::link(false)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.send(cx);
                    })),
            )
            .into_any_element()
    }
}

impl Render for Toast {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (id, account, chat) = (self.id, self.note.account, self.note.chat);
        let now = Instant::now();
        let alpha = self.alpha(now);
        if matches!(self.phase, Phase::Fading(_)) || (self.phase == Phase::Held && alpha < 1.) {
            window.request_animation_frame();
        }
        let text_lines = if self.note.sender.is_some() { 1 } else { 2 };
        let answer = self.note.answer.is_some() && self.reply.is_none();
        let offered = motion::value("toast-offered", if answer && self.over { 1. } else { 0. }, theme::SLIDE, window, cx);
        let top = div()
            .id("toast-top")
            .relative()
            .flex_none()
            // Рамка карточки занимает по точке сверху и снизу.
            .h(px(HEIGHT - 2.))
            .w_full()
            .flex()
            .items_center()
            .gap_3()
            .pl(px(11.))
            .pr(px(10.))
            .cursor_pointer()
            .on_click(move |_, _, cx| {
                close(|o| o.id == id, cx);
                crate::tray::clicked(account, chat);
            })
            .child(mac::avatar(chat, &self.note.title, self.picture.clone(), 62.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    // Справа от названия стоит крестик.
                    .child(div().mr(px(20.)).truncate().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(c(theme::FG)).child(self.note.title.clone()))
                    .when_some(self.note.sender.clone(), |d, sender| d.child(div().truncate().text_color(c(theme::link(false))).child(sender)))
                    .child(div().line_clamp(text_lines).text_ellipsis().text_color(c(theme::DIALOG_TEXT)).child(self.note.text.replace('\n', " "))),
            )
            .when(offered > 0., |d| {
                // Текст под кнопкой уходит в цвет окошка, а не обрывается о её край.
                let panel = c(theme::PANEL);
                let fade = linear_gradient(90., linear_color_stop(panel.opacity(0.), 0.), linear_color_stop(panel, 1.));
                d.child(div().absolute().right(px(1.)).bottom(px(6.)).flex().items_center().opacity(offered).child(div().w(px(32.)).h(px(28.)).bg(fade)).child(div().pr(px(7.)).bg(panel).child(self.reply_button(cx))))
            })
            .child(
                div()
                    .id("toast-close")
                    .absolute()
                    .top(px(6.))
                    .right(px(6.))
                    .size(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(11.))
                    .wash(c(theme::DIALOG_OVER))
                    .child(mac::icon(IconName::Close, 14., theme::SUB))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        close(|o| o.id == id, cx);
                    }),
            );
        let card = div()
            .id("toast")
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(10.))
            .bg(c(theme::PANEL))
            .border_1()
            .border_color(c(theme::BORDER))
            .on_mouse_down(MouseButton::Right, move |_, _, cx| close(|o| o.id == id, cx))
            .child(top)
            .when_some(self.reply.clone(), |d, field| d.child(self.reply_area(&field, cx)));
        // Въезжает от края экрана, гаснет на месте.
        let from = if crate::alerts::get().corner.left() { -40. } else { 40. };
        div().size_full().opacity(alpha).child(motion::enter(div().size_full().relative().child(card), "toast-enter", theme::SLIDE, move |el, t| {
            el.left(px((1. - t) * from)).opacity(t)
        }))
    }
}

struct HideAll {
    over: bool,
    /// Тает вместе с самым свежим окошком.
    alpha: f32,
}

impl Render for HideAll {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("toast-hide-all")
            .size_full()
            .opacity(self.alpha)
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(10.))
            .bg(c(if self.over { theme::DIALOG_OVER } else { theme::PANEL }))
            .border_1()
            .border_color(c(theme::BORDER))
            .cursor_pointer()
            .text_size(px(14.))
            .text_color(c(theme::link(false)))
            .child(tr("Скрыть все", "Hide all"))
            .on_click(|_, _, cx| dismiss_all(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::{FADE, Phase, STAY};
    use std::time::{Duration, Instant};

    #[test]
    fn a_popup_waits_for_the_person_then_fades() {
        let start = Instant::now();
        let waiting = Phase::Waiting.next(start + Duration::from_secs(600), false, false);
        assert_eq!(waiting, Phase::Waiting, "пока никого нет, окошко висит");
        let counting = waiting.next(start, true, false);
        assert_eq!(counting, Phase::Counting(start + STAY));
        assert_eq!(counting.next(start + Duration::from_secs(1), true, false), counting);
        let fading = counting.next(start + STAY, true, false);
        assert_eq!(fading, Phase::Fading(start + STAY));
        assert!(!fading.over(start + STAY + FADE / 2) && fading.over(start + STAY + FADE));
        assert!(fading.opacity(start + STAY + FADE / 2) > 0.8, "сначала гаснет еле заметно");
    }

    #[test]
    fn after_a_hover_it_fades_at_once() {
        let start = Instant::now();
        let held = Phase::Fading(start).next(start + FADE / 2, true, true);
        assert_eq!(held, Phase::Held);
        assert_eq!(held.opacity(start + FADE), 1.);
        assert!(!held.over(start + FADE * 3));
        let left = start + Duration::from_secs(30);
        assert_eq!(held.next(left, true, false), Phase::Fading(left), "трёх секунд ожидания больше нет");
    }
}
