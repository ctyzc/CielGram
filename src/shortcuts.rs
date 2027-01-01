//! Значок на ярлыках. Панель задач Windows берёт значок из ярлыка программы (меню «Пуск», рабочий
//! стол, закреплённый на панели), а не из окна, и сама его не перечитывает.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READWRITE};
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_RoamingAppData, IShellLinkW, KF_FLAG_DEFAULT, SHCNE_ASSOCCHANGED, SHCNF_FLUSH, SHCNF_IDLIST, SHChangeNotify, SHGetKnownFolderPath, ShellLink};
use windows::core::{GUID, HSTRING, Interface, Result};

/// Ярлыки получают значок `look` (см. `appicon`) в фоне. В демо и тестах настоящие не трогаем.
pub fn dress(look: usize) {
    /// По очереди, чтобы остался последний выбранный.
    static TURN: Mutex<()> = Mutex::new(());
    if cfg!(test) || crate::desktop::demo() {
        return;
    }
    let _ = std::thread::Builder::new().name("ciel-shortcuts".into()).spawn(move || {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        // Пока ждали очереди, могли выбрать другой.
        if crate::appicon::chosen() == look {
            let _ = dress_now(look);
        }
    });
}

fn dress_now(look: usize) -> Option<()> {
    let exe = std::env::current_exe().ok()?;
    let own = crate::data_dir().join("icons");
    let file = match look {
        0 => None,
        _ => {
            let file = own.join(format!("{}.ico", crate::appicon::LOOKS.get(look)?.en.to_lowercase()));
            let ico = crate::appicon::ico(look)?;
            if std::fs::read(&file).ok().as_ref() != Some(&ico) {
                std::fs::create_dir_all(&own).ok()?;
                std::fs::write(&file, ico).ok()?;
            }
            Some(file)
        }
    };
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let pinned = known(&FOLDERID_RoamingAppData).map(|p| p.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"));
        let mut changed = false;
        for folder in [known(&FOLDERID_Programs), known(&FOLDERID_Desktop), pinned].into_iter().flatten() {
            for link in std::fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path()) {
                if link.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
                    changed |= one(&link, &exe, &own, file.as_deref()).unwrap_or(false);
                }
            }
        }
        if changed {
            // Сразу и без пауз: с задержкой в секунду панель задач иногда оставляет старый значок.
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST | SHCNF_FLUSH, None, None);
        }
        CoUninitialize();
    }
    Some(())
}

unsafe fn known(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let folder = path.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(path.0 as *const _));
        folder
    }
}

fn text(buffer: &[u16]) -> PathBuf {
    String::from_utf16_lossy(&buffer[..buffer.iter().position(|&n| n == 0).unwrap_or(buffer.len())]).into()
}

fn same(a: &Path, b: &Path) -> bool {
    a.as_os_str().to_string_lossy().to_lowercase() == b.as_os_str().to_string_lossy().to_lowercase()
}

/// Тот же файл программы, даже если один путь записан короткими именами (`RUNNER~1`).
fn same_program(a: &Path, exe: &Path) -> bool {
    let lower = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase());
    same(a, exe) || (lower(a) == lower(exe) && matches!((a.canonicalize(), exe.canonicalize()), (Ok(a), Ok(b)) if a == b))
}

/// Один ярлык: если он ведёт на эту программу, получает значок из `file` или её собственный.
/// Значок, выбранный руками (не из наших в `own`), остаётся. `true` — ярлык переписан.
unsafe fn one(path: &Path, exe: &Path, own: &Path, file: Option<&Path>) -> Result<bool> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let stored: IPersistFile = link.cast()?;
        let name = HSTRING::from(path.as_os_str());
        stored.Load(&name, STGM_READWRITE)?;
        let mut buffer = [0u16; 1024];
        let mut found = WIN32_FIND_DATAW::default();
        link.GetPath(&mut buffer, &mut found, 0)?;
        if !same_program(&text(&buffer), exe) {
            return Ok(false);
        }
        buffer.fill(0);
        let mut index = 0;
        link.GetIconLocation(&mut buffer, &mut index)?;
        let now = text(&buffer);
        let usual = now.as_os_str().is_empty() || same_program(&now, exe);
        let ours = now.parent().is_some_and(|folder| same(folder, own));
        if index != 0 || !(usual || ours) || file.map_or(usual, |f| same(f, &now)) {
            return Ok(false);
        }
        link.SetIconLocation(&HSTRING::from(file.unwrap_or(exe).as_os_str()), 0)?;
        stored.Save(&name, true)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Настоящий ярлык во временной папке: получает наш значок, возвращает обычный, чужой не трогает.
    #[test]
    fn our_shortcut_follows_the_choice() {
        let dir = std::env::temp_dir().join(format!("cielgram-shortcut-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (exe, own, path) = (dir.join("CielGram.exe"), dir.join("icons"), dir.join("CielGram.lnk"));
        std::fs::write(&exe, []).unwrap();
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(&HSTRING::from(exe.as_os_str())).unwrap();
            link.cast::<IPersistFile>().unwrap().Save(&HSTRING::from(path.as_os_str()), true).unwrap();

            let dawn = own.join("dawn.ico");
            assert!(!one(&path, &exe, &own, None).unwrap());
            assert!(one(&path, &exe, &own, Some(&dawn)).unwrap());
            assert!(!one(&path, &exe, &own, Some(&dawn)).unwrap());
            assert!(one(&path, &exe, &own, None).unwrap());
            assert!(!one(&path, &dir.join("other.exe"), &own, Some(&dawn)).unwrap());

            link.SetIconLocation(&HSTRING::from(dir.join("mine.ico").as_os_str()), 0).unwrap();
            link.cast::<IPersistFile>().unwrap().Save(&HSTRING::from(path.as_os_str()), true).unwrap();
            assert!(!one(&path, &exe, &own, Some(&dawn)).unwrap());
            CoUninitialize();
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
