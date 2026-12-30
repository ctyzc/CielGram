//! Код-пароль: замок на окно программы. Файлы на диске он не шифрует, это делает `vault`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Stored {
    salt: Vec<u8>,
    hash: Vec<u8>,
}

static KEEP: Mutex<Option<Stored>> = Mutex::new(None);
static LOCKED: AtomicBool = AtomicBool::new(false);
/// Неудачные попытки подряд и когда была последняя.
static MISSES: Mutex<(u32, Option<Instant>)> = Mutex::new((0, None));

const ROUNDS: u32 = 100_000;

fn file() -> PathBuf {
    crate::data_dir().join("passcode.json")
}

fn hash(code: &str, salt: &[u8]) -> Vec<u8> {
    crate::safety::pbkdf2(code.as_bytes(), salt, ROUNDS).to_vec()
}

/// Код есть — программа начинается закрытой.
pub fn load() {
    let read = std::fs::read(file()).ok().and_then(|b| serde_json::from_slice::<Stored>(&b).ok());
    LOCKED.store(read.is_some(), Ordering::SeqCst);
    if let Ok(mut keep) = KEEP.lock() {
        *keep = read;
    }
}

pub fn on() -> bool {
    KEEP.lock().is_ok_and(|k| k.is_some())
}

pub fn locked() -> bool {
    LOCKED.load(Ordering::SeqCst)
}

pub fn lock() {
    if on() {
        LOCKED.store(true, Ordering::SeqCst);
    }
}

pub fn check(code: &str) -> bool {
    let Some(stored) = KEEP.lock().ok().and_then(|k| k.clone()) else { return true };
    let got = hash(code, &stored.salt);
    got.len() == stored.hash.len() && got.iter().zip(&stored.hash).fold(0, |d, (a, b)| d | (a ^ b)) == 0
}

/// Пауза перед следующей попыткой: первые три без неё.
fn pause(misses: u32) -> Duration {
    match misses {
        0..=2 => Duration::ZERO,
        3..=5 => Duration::from_secs(5),
        6..=9 => Duration::from_secs(30),
        _ => Duration::from_secs(120),
    }
}

/// Попытка открыть. `Err` — сколько секунд подождать.
pub fn unlock(code: &str) -> Result<bool, u64> {
    let mut misses = MISSES.lock().unwrap_or_else(|e| e.into_inner());
    let left = misses.1.map_or(Duration::ZERO, |at| pause(misses.0).saturating_sub(at.elapsed()));
    if !left.is_zero() {
        return Err(left.as_secs() + 1);
    }
    if check(code) {
        *misses = (0, None);
        LOCKED.store(false, Ordering::SeqCst);
        return Ok(true);
    }
    *misses = (misses.0 + 1, Some(Instant::now()));
    Ok(false)
}

/// Ставит новый код или убирает его. `false` — записать не вышло, прежнее остаётся.
pub fn set(code: Option<&str>) -> bool {
    let next = match code {
        Some(code) => {
            let mut salt = vec![0u8; 32];
            if getrandom::fill(&mut salt).is_err() {
                return false;
            }
            Some(Stored { hash: hash(code, &salt), salt })
        }
        None => None,
    };
    let written = match &next {
        Some(s) => {
            let _ = std::fs::create_dir_all(crate::data_dir());
            serde_json::to_vec(s).is_ok_and(|b| crate::atomic::write(&file(), b).is_ok())
        }
        None => std::fs::remove_file(file()).is_ok() || !file().exists(),
    };
    if written {
        if let Ok(mut keep) = KEEP.lock() {
            *keep = next;
        }
    }
    written
}

/// Сколько компьютер стоит без дела: ни мыши, ни клавиш, в любой программе.
fn idle() -> Duration {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    if unsafe { GetLastInputInfo(&mut info) } == 0 {
        return Duration::ZERO;
    }
    Duration::from_millis(u64::from(unsafe { GetTickCount() }.wrapping_sub(info.dwTime)))
}

/// Закрывает, если пора. `true` — только что закрылось.
pub fn watch() -> bool {
    let after = crate::extras::option(|o| o.lock_after);
    if after == 0 || locked() || !on() || idle() < Duration::from_secs(u64::from(after) * 60) {
        return false;
    }
    lock();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guessing_gets_slower() {
        assert_eq!(pause(0), Duration::ZERO);
        assert!(pause(3) < pause(6) && pause(6) < pause(50));
    }

    #[test]
    fn a_code_is_known_only_by_its_hash() {
        let salt = [1u8; 32];
        assert_eq!(hash("1234", &salt), hash("1234", &salt));
        assert_ne!(hash("1234", &salt), hash("1235", &salt));
        assert_ne!(hash("1234", &salt), hash("1234", &[2u8; 32]));
    }
}
