//! Карточка обновления в правом нижнем углу. Ничего не ставит без нажатия.

use crate::ui::touch::Touch as _;
use crate::lang::tr;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::*;

use crate::theme::{self, c};
use crate::update::{self, Release};

enum State {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading(Release, Arc<AtomicU64>),
    Failed(String),
}

pub struct Updates {
    state: State,
    /// Найденное новее этой сборки: о нём напоминает строка над списком чатов.
    news: Option<Release>,
    /// Строку с этим закрыли крестиком: до перезапуска молчим о нём.
    hidden: Option<Release>,
    /// Нажали «Не сейчас»: большое окно уезжает влево вверх.
    leaving: Option<Instant>,
}

/// От этой версии уже отмахнулись: большое окно само больше не выходит, о ней
/// напоминает строка. Одна на все аккаунты, до перезапуска.
static DISMISSED: Mutex<Option<Release>> = Mutex::new(None);

/// Сколько окно уезжает.
const LEAVE: Duration = Duration::from_millis(280);

fn dismissed(release: &Release) -> bool {
    DISMISSED.lock().is_ok_and(|d| d.as_ref() == Some(release))
}

fn dismiss(release: Option<Release>) {
    if let Ok(mut d) = DISMISSED.lock() {
        *d = release;
    }
}

/// Что ответил GitHub в последний раз. Окон и аккаунтов бывает несколько, спрашивает одно.
static LAST: Mutex<Option<(Instant, Option<Release>)>> = Mutex::new(None);

/// Как часто проверяем сами.
const EVERY: Duration = Duration::from_secs(60 * 60);

/// Недавний ответ, чтобы не спрашивать о том же ещё раз.
fn recent() -> Option<Option<Release>> {
    let last = LAST.lock().ok()?;
    last.as_ref().filter(|(at, _)| at.elapsed() < EVERY / 2).map(|(_, found)| found.clone())
}

impl Updates {
    /// Проверяет при запуске и раз в час, если это не выключено в настройках.
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| {
            loop {
                let alive = this.update(cx, |this, cx| {
                    if crate::settings::check_updates() && update::automatic_allowed() {
                        this.check(false, cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
                cx.background_executor().timer(EVERY).await;
            }
        })
        .detach();
        Self { state: State::Idle, news: None, hidden: None, leaving: None }
    }

    /// `asked`: нажали кнопку, тогда показываем и «обновлений нет», и ошибки.
    pub fn check(&mut self, asked: bool, cx: &mut Context<Self>) {
        if matches!(self.state, State::Checking | State::Downloading(..)) {
            return;
        }
        if asked {
            self.state = State::Checking;
            cx.notify();
        }
        let work = cx.background_executor().spawn(async move {
            if let Some(found) = recent().filter(|_| !asked) {
                return Ok(found);
            }
            let found = update::check()?;
            if let Ok(mut last) = LAST.lock() {
                *last = Some((Instant::now(), found.clone()));
            }
            anyhow::Ok(found)
        });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            this.update(cx, |this, cx| {
                if matches!(this.state, State::Downloading(..)) {
                    return;
                }
                if let Ok(found) = &found {
                    this.news = found.clone();
                }
                match found {
                    Ok(Some(release)) if asked => {
                        dismiss(None);
                        this.state = State::Available(release);
                    }
                    // Нашли сами и впервые: большое окно. После «Не сейчас» хватает строки.
                    Ok(Some(release)) if matches!(this.state, State::Available(_)) => this.state = State::Available(release),
                    Ok(Some(release)) if !dismissed(&release) && matches!(this.state, State::Idle | State::UpToDate) => this.state = State::Available(release),
                    Ok(Some(_)) => {}
                    Ok(None) if asked => this.state = State::UpToDate,
                    Err(e) if asked => this.state = State::Failed(format!("{e:#}")),
                    _ => return,
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Заголовок строки «вышла новая»; `None` — показывать нечего. Строка появляется,
    /// только когда от большого окна уже отмахнулись.
    pub fn news(&self) -> Option<String> {
        let release = self.news.as_ref().filter(|r| self.hidden.as_ref() != Some(*r) && dismissed(r))?;
        Some(title(release))
    }

    /// Нажали строку: карточка с подробностями и кнопкой.
    pub fn open(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, State::Checking | State::Downloading(..)) {
            return;
        }
        if let Some(release) = self.news.clone() {
            self.state = State::Available(release);
            cx.notify();
        }
    }

    pub fn hide(&mut self, cx: &mut Context<Self>) {
        self.hidden = self.news.clone();
        if matches!(self.state, State::Available(_)) {
            self.state = State::Idle;
        }
        cx.notify();
    }

    fn install(&mut self, cx: &mut Context<Self>) {
        let State::Available(release) = &self.state else { return };
        let release = release.clone();
        let Some(dir) = update::installed_dir() else {
            crate::desktop::open_url(cx, &release.page());
            self.later(cx);
            return;
        };
        dismiss(Some(release.clone()));
        let done = Arc::new(AtomicU64::new(0));
        self.state = State::Downloading(release.clone(), done.clone());
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            let installer = update::download(&release, &done)?;
            update::run_installer(&installer, &dir)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |this, cx| match result {
                Ok(()) => cx.quit(),
                Err(e) => {
                    this.state = State::Failed(format!("{e:#}"));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        // Пока качается, перерисовываем счётчик.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                let going = this.update(cx, |this, cx| {
                    cx.notify();
                    matches!(this.state, State::Downloading(..))
                });
                if !matches!(going, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.state = State::Idle;
        cx.notify();
    }

    /// «Не сейчас»: окно уезжает влево вверх, и на его месте появляется строка.
    fn later(&mut self, cx: &mut Context<Self>) {
        let State::Available(release) = &self.state else { return };
        if self.leaving.is_some() {
            return;
        }
        let release = release.clone();
        self.leaving = Some(Instant::now());
        cx.notify();
        let wait = if cx.reduce_motion() { Duration::ZERO } else { LEAVE };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| {
                dismiss(Some(release));
                this.leaving = None;
                this.state = State::Idle;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

fn title(r: &Release) -> String {
    tf!("Вышла версия {}", "Version {} is out", r.version)
}

/// Доля скачанного; `None`, пока размер неизвестен.
fn fraction(done: u64, total: u64) -> Option<f32> {
    (total > 0).then(|| (done as f64 / total as f64).min(1.) as f32)
}

/// Полоска загрузки в карточке.
fn bar(part: f32) -> Div {
    div()
        .w_full()
        .h(px(4.))
        .rounded(px(2.))
        .bg(c(theme::DIALOG_ACTIVE))
        .child(div().h_full().w(relative(part)).rounded(px(2.)).bg(c(theme::on_colors().0)))
}

/// «7.5 из 24.1 МБ · 31%»; без размера — только сколько получено.
fn progress(done: u64, total: u64) -> String {
    let mb = |n: u64| n as f64 / 1_048_576.;
    match fraction(done, total) {
        Some(part) => tf!("{:.1} из {:.1} МБ · {}%", "{:.1} of {:.1} MB · {}%", mb(done), mb(total), (part * 100.) as u32),
        None => tf!("{:.1} МБ", "{:.1} MB", mb(done)),
    }
}

fn button(id: &'static str, label: &str, main: bool, cx: &mut Context<Updates>, on: fn(&mut Updates, &mut Context<Updates>)) -> impl IntoElement {
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded(px(theme::R_BUTTON))
        .text_sm()
        .cursor_pointer()
        .text_color(c(if main { theme::on_colors().1 } else { theme::FG }))
        .plate(c(if main { theme::on_colors().0 } else { theme::DIALOG_ACTIVE }), None, if main { theme::on_colors().1 } else { theme::FG })
        .on_click(cx.listener(move |this, _, _, cx| on(this, cx)))
        .child(label.to_string())
}

impl Render for Updates {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let State::Available(r) = &self.state {
            // В другом аккаунте от этой версии уже отмахнулись.
            if self.leaving.is_none() && dismissed(r) {
                return div().into_any_element();
            }
            let gone = self.leaving.map_or(0., |at| {
                window.request_animation_frame();
                (at.elapsed().as_secs_f32() / LEAVE.as_secs_f32()).min(1.)
            });
            let title = title(r);
            let hint =
                if update::installed_dir().is_some() {
                    tf!("У вас {}. Программа закроется, обновится и откроется снова.", "You have {}. The program will close, update and open again.", crate::version::text())
                } else {
                    tf!("У вас {}. Эта копия запущена без установки, скачайте новую со страницы релиза.", "You have {}. This copy runs without installation, download the new one from the release page.", crate::version::text())
                };
            let go = if update::installed_dir().is_some() { tr("Обновить и перезагрузить", "Update and restart") } else { tr("Открыть страницу", "Open page") };
            return crate::ui::fresh::offer(title, hint, go, gone, window, cx, Self::install, Self::later);
        }
        let (title, hint) = match &self.state {
            State::Idle => return div().into_any_element(),
            State::Checking => (tr("Проверяю обновления…", "Checking for updates…").to_string(), String::new()),
            State::UpToDate => (tr("Обновлений нет", "No updates").to_string(), tf!("У вас версия {}", "You have version {}", crate::version::text())),
            State::Available(_) => return div().into_any_element(),
            State::Downloading(r, done) => (
                tf!("Скачиваю версию {}", "Downloading version {}", r.version),
                progress(done.load(Ordering::Relaxed), r.size),
            ),
            State::Failed(e) => (tr("Обновление не удалось", "Update failed").to_string(), e.clone()),
        };
        let part = match &self.state {
            State::Downloading(r, done) => fraction(done.load(Ordering::Relaxed), r.size),
            _ => None,
        };
        let buttons = match &self.state {
            State::UpToDate | State::Failed(_) => vec![button("update-close", tr("Закрыть", "Close"), false, cx, Self::close).into_any_element()],
            _ => Vec::new(),
        };
        deferred(
            div()
                .absolute()
                .right(px(16.))
                .bottom(px(16.))
                .w(px(320.))
                .p_4()
                .flex()
                .flex_col()
                .gap_2()
                .occlude()
                .rounded(px(theme::R_PANEL))
                .bg(c(theme::PANEL))
                .border_1()
                .border_color(c(0x2a2c33))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().text_color(c(theme::FG)).child(title))
                .child(div().text_xs().text_color(c(theme::SUB)).child(hint))
                .children(part.map(bar))
                .child(div().flex().gap_2().children(buttons)),
        )
        .with_priority(30)
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::fraction;

    #[test]
    fn the_bar_needs_a_known_size() {
        assert_eq!(fraction(5, 0), None);
        assert_eq!(fraction(5, 20), Some(0.25));
        assert_eq!(fraction(30, 20), Some(1.));
    }
}
