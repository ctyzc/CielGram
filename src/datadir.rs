//! Папка данных: `%APPDATA%\CielGram`. Прежние сборки звали её `cielgram-rs`; она переезжает
//! целиком, одним переименованием: обрыв или занятый файл оставляют всё на старом месте.

use std::path::{Path, PathBuf};

const NAME: &str = "CielGram";
const OLD: &str = "cielgram-rs";

/// Папка, с которой работать в этот запуск. Старая переезжает, если может; если нет
/// (её держит прежняя копия), работаем в ней и пробуем в следующий раз.
pub fn settle(appdata: &Path) -> PathBuf {
    let (new, old) = (appdata.join(NAME), appdata.join(OLD));
    if !old.is_dir() {
        return new;
    }
    if new.exists() {
        // В новой уже есть чьи-то данные — она и главная. Старую не трогаем.
        if holds_data(&new) || !holds_data(&old) {
            return new;
        }
        // Там только программа (или пусто): отставляем, ничего не удаляя.
        if std::fs::rename(&new, crate::vault::free_name(&new, "empty")).is_err() {
            return old;
        }
    }
    match std::fs::rename(&old, &new) {
        Ok(()) => new,
        // Успела другая копия.
        Err(_) if !old.exists() => new,
        Err(_) => old,
    }
}

/// Есть ли в папке что-то кроме файлов самой программы. Нечитаемую считаем занятой.
/// Тот же список — в `installer/cielgram.iss`.
fn holds_data(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return true };
    entries.into_iter().any(|entry| {
        let Ok(entry) = entry else { return true };
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let ours = ["cielgram.exe", "readme.md", "license", "third_party_licenses.txt"];
        !(ours.contains(&name.as_str()) || name.starts_with("unins") || name.starts_with("cielgram.exe."))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ciel-datadir-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(path: PathBuf, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(path: PathBuf) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn a_fresh_computer_gets_the_new_name() {
        let root = fresh("none");
        assert_eq!(settle(&root), root.join(NAME));
        assert!(!root.join(NAME).exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn everything_moves_and_the_vault_still_opens() {
        let root = fresh("move");
        let old = root.join(OLD);
        for file in ["cielgram.session", "vault.key", "config.txt", "accounts/1/cielgram.session", "kept/5.json"] {
            put(old.join(file), file);
        }
        let new = settle(&root);
        assert_eq!(new, root.join(NAME));
        assert!(!old.exists());
        for file in ["cielgram.session", "vault.key", "config.txt", "accounts/1/cielgram.session", "kept/5.json"] {
            assert_eq!(read(new.join(file)), file);
        }
        // Второй запуск ничего не меняет.
        assert_eq!(settle(&root), new);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_held_folder_stays_whole_and_is_tried_again() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = fresh("held");
        let old = root.join(OLD);
        put(old.join("cielgram.session"), "login");
        // Так держит файл работающая прежняя копия: без права на переименование.
        let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2).open(old.join("cielgram.session")).unwrap();
        assert_eq!(settle(&root), old);
        assert_eq!(read(old.join("cielgram.session")), "login");
        assert!(!root.join(NAME).exists());
        drop(held);
        assert_eq!(settle(&root), root.join(NAME));
        assert_eq!(read(root.join(NAME).join("cielgram.session")), "login");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn with_two_folders_nothing_is_lost() {
        // В новой только программа: данные переезжают, она отставлена.
        let root = fresh("program");
        put(root.join(OLD).join("cielgram.session"), "login");
        put(root.join(NAME).join("CielGram.exe"), "MZ");
        put(root.join(NAME).join("unins000.exe"), "MZ");
        let new = settle(&root);
        assert_eq!(read(new.join("cielgram.session")), "login");
        assert_eq!(read(root.join("CielGram.empty").join("CielGram.exe")), "MZ");
        std::fs::remove_dir_all(root).unwrap();

        // Данные в обеих: новая главная, старая нетронута.
        let root = fresh("both");
        put(root.join(OLD).join("cielgram.session"), "old");
        put(root.join(NAME).join("cielgram.session"), "new");
        assert_eq!(read(settle(&root).join("cielgram.session")), "new");
        assert_eq!(read(root.join(OLD).join("cielgram.session")), "old");
        std::fs::remove_dir_all(root).unwrap();
    }
}
