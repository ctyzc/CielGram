//! «Что нового»: окно один раз после обновления. Здесь тексты и пометка о показанном,
//! само окно — в `ui/news.rs`.
//!
//! Показ не привязан к номеру сборки: у разных репозиториев они свои. Вместо него — номер
//! выпуска новостей `ISSUE`: поменялись тексты — прибавьте единицу.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Номер нынешних текстов.
pub const ISSUE: u32 = 4;
/// Где лежит номер последних показанных.
const FILE: &str = "news.txt";

pub struct Item {
    pub title: (&'static str, &'static str),
    pub text: (&'static str, &'static str),
}

pub const ITEMS: &[Item] = &[
    Item {
        title: ("Новое окно обновления", "A new update window"),
        text: (
            "О новой версии сначала скажет большое окно. После «Не сейчас» останется строка над чатами.",
            "A big window tells you about a new version first. After “Not now” a line stays above the chats.",
        ),
    },
    Item {
        title: ("Настройки без лишнего", "Tidier settings"),
        text: (
            "Строки об обновлении там больше нет, а курсор в поиске не налезает на подсказку.",
            "The update line is gone from there, and the search cursor no longer covers the hint.",
        ),
    },
    Item {
        title: ("Тема Ciel", "The Ciel theme"),
        text: (
            "Это бывшая «Аврора», Liquid Glass при ней включён всегда.",
            "It used to be “Aurora”, and Liquid Glass is always on with it.",
        ),
    },
];

/// Ждёт ли окно показа. Одно на программу: аккаунты и окна не показывают его повторно.
static PENDING: AtomicBool = AtomicBool::new(false);

/// Были ли здесь данные прежней копии. Сборки до этого окна пометки не оставляли,
/// поэтому обновление от свежей установки отличают по ним.
fn lived_in(dir: &Path) -> bool {
    ["settings.json", "cielgram.json", "accounts.json", crate::accounts::SESSION].iter().any(|name| dir.join(name).exists())
}

fn due(dir: &Path) -> bool {
    match std::fs::read_to_string(dir.join(FILE)) {
        Ok(seen) => seen.trim().parse::<u32>().is_ok_and(|seen| seen < ISSUE),
        Err(_) if lived_in(dir) => true,
        // Свежая установка: новостей нет, запоминаем, с чего она началась.
        Err(_) => {
            remember(dir);
            false
        }
    }
}

fn remember(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    let _ = crate::atomic::write(&dir.join(FILE), ISSUE.to_string().as_bytes());
}

/// Вызывается при запуске, пока программа ещё ничего не записала.
pub fn launched(dir: &Path) {
    PENDING.store(due(dir), Ordering::Relaxed);
}

/// CIEL_DEMO_NEWS=1: показать в демо, на диск не пишется.
pub fn demo() {
    PENDING.store(true, Ordering::Relaxed);
}

pub fn pending() -> bool {
    PENDING.load(Ordering::Relaxed)
}

/// Окно закрыли: больше не показываем.
pub fn seen() {
    PENDING.store(false, Ordering::Relaxed);
    if let Some(dir) = crate::settings::dir().filter(|_| !crate::desktop::demo()) {
        remember(&dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ciel-news-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_fresh_install_has_no_news() {
        let dir = fresh("new");
        assert!(!due(&dir));
        // И после того, как появились настройки, тоже.
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        assert!(!due(&dir));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_updated_copy_sees_them_once() {
        let dir = fresh("old");
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        assert!(due(&dir));
        // Не закрыли окно — покажется снова.
        assert!(due(&dir));
        remember(&dir);
        assert!(!due(&dir));
        std::fs::write(dir.join(FILE), "0").unwrap();
        assert!(due(&dir));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
