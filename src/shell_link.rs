//! Связь с Windows: запуск вместе с системой и ссылки `tg://`. Всё пишется только в раздел
//! реестра этого пользователя и убирается теми же переключателями.

use std::sync::LazyLock;

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW};
use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_COPYDATA};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "CielGram";
const SCHEME: &str = r"Software\Classes\tg";
/// С этим словом Windows запускает программу при входе.
pub const AUTOSTART: &str = "--autostart";
/// Метка наших данных в `WM_COPYDATA`.
const MARK: usize = 0x6369_656c;
/// Длиннее настоящих ссылок не бывает.
const LONGEST: usize = 4096;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn read(key: &str, name: Option<&str>) -> Option<String> {
    let (key, name) = (wide(key), name.map(wide));
    let name = name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr());
    let mut buffer = [0u16; 2048];
    let mut bytes = std::mem::size_of_val(&buffer) as u32;
    let code = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name, RRF_RT_REG_SZ, std::ptr::null_mut(), buffer.as_mut_ptr().cast(), &mut bytes) };
    (code == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buffer[..(bytes as usize / 2).saturating_sub(1)]))
}

fn write(key: &str, name: Option<&str>, value: &str) -> bool {
    let (key, name, value) = (wide(key), name.map(wide), wide(value));
    let name = name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr());
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name, REG_SZ, value.as_ptr().cast(), (value.len() * 2) as u32) == ERROR_SUCCESS }
}

fn exe() -> Option<String> {
    std::env::current_exe().ok().map(|p| p.to_string_lossy().into_owned())
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

pub fn autostart() -> bool {
    let Some(exe) = exe() else { return false };
    read(RUN, Some(NAME)).is_some_and(|now| same(&now, &format!("\"{exe}\" {AUTOSTART}")))
}

/// В демо реестр не трогаем.
pub fn set_autostart(on: bool) -> bool {
    if crate::desktop::demo() {
        return false;
    }
    let Some(exe) = exe() else { return false };
    if on {
        return write(RUN, Some(NAME), &format!("\"{exe}\" {AUTOSTART}"));
    }
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), wide(NAME).as_ptr()) == ERROR_SUCCESS }
}

fn command() -> String {
    format!(r"{SCHEME}\shell\open\command")
}

/// Ссылки `tg://` из браузера открывает эта программа.
pub fn opens_links() -> bool {
    let Some(exe) = exe() else { return false };
    read(&command(), None).is_some_and(|now| same(&now, &format!("\"{exe}\" -- \"%1\"")))
}

pub fn set_opens_links(on: bool) -> bool {
    if crate::desktop::demo() {
        return false;
    }
    let Some(exe) = exe() else { return false };
    if on {
        return write(SCHEME, None, "URL:Telegram Link")
            && write(SCHEME, Some("URL Protocol"), "")
            && write(&format!(r"{SCHEME}\DefaultIcon"), None, &format!("\"{exe}\",0"))
            && write(&command(), None, &format!("\"{exe}\" -- \"%1\""));
    }
    // Чужую запись (другой Telegram) не стираем.
    opens_links() && unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(SCHEME).as_ptr()) == ERROR_SUCCESS }
}

/// Похоже на ссылку Telegram: всё остальное из командной строки не слушаем.
pub fn link_in(args: impl Iterator<Item = String>) -> Option<String> {
    args.into_iter().find(|a| a.len() <= LONGEST && a.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("tg://")) && !a.chars().any(char::is_control))
}

/// Отдаёт ссылку уже работающей программе. `false` — её нет, откроем сами.
pub fn hand_over(link: &str) -> bool {
    unsafe {
        let window = FindWindowW(wide("ciel_tray").as_ptr(), std::ptr::null());
        if window.is_null() {
            return false;
        }
        let mut process = 0;
        GetWindowThreadProcessId(window, &mut process);
        // Щелчок в браузере дал право выйти вперёд нам, а не ей.
        AllowSetForegroundWindow(process);
        let data = COPYDATASTRUCT { dwData: MARK, cbData: link.len() as u32, lpData: link.as_ptr() as *mut _ };
        let mut answer = 0;
        SendMessageTimeoutW(window, WM_COPYDATA, 0, &data as *const _ as LPARAM, SMTO_ABORTIFHUNG, 3000, &mut answer) != 0 && answer == 1
    }
}

static LINKS: LazyLock<(async_channel::Sender<String>, async_channel::Receiver<String>)> = LazyLock::new(async_channel::unbounded);

/// Ссылки, которые просят открыть.
pub fn links() -> async_channel::Receiver<String> {
    LINKS.1.clone()
}

pub fn ask(link: String) {
    let _ = LINKS.0.try_send(link);
}

/// Обработчик `WM_COPYDATA` окна трея. Отправителем может быть кто угодно, поэтому только ссылки `tg://`.
pub unsafe fn received(_: HWND, _: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(data) = (unsafe { (lp as *const COPYDATASTRUCT).as_ref() }) else { return 0 };
    if data.dwData != MARK || data.lpData.is_null() || data.cbData as usize > LONGEST {
        return 0;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize) };
    match std::str::from_utf8(bytes).ok().and_then(|s| link_in(std::iter::once(s.to_string()))) {
        Some(link) => {
            ask(link);
            1
        }
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::link_in;

    #[test]
    fn only_telegram_links_are_heard() {
        let of = |args: &[&str]| link_in(args.iter().map(|s| s.to_string()));
        assert_eq!(of(&["--", "tg://resolve?domain=a"]), Some("tg://resolve?domain=a".into()));
        assert_eq!(of(&["TG://join?invite=x"]), Some("TG://join?invite=x".into()));
        for bad in ["https://t.me/a", "tg:", "--autostart", "tg://a\nb", "ёёё"] {
            assert_eq!(of(&[bad]), None, "{bad}");
        }
    }
}
