//! Имена скачанных файлов и то, какие из них нельзя открывать одним щелчком.

use std::path::Path;

use crate::model::MediaKind;

/// Файлы, которые Windows запускает, а не показывает.
const RUNS: &[&str] = &[
    "exe", "com", "scr", "pif", "bat", "cmd", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "msi", "msp", "msix", "appx",
    "appinstaller", "lnk", "url", "scf", "reg", "inf", "cpl", "msc", "jar", "chm", "hlp", "gadget", "application", "appref-ms", "settingcontent-ms",
    "library-ms", "search-ms", "xll", "iso", "img", "vhd", "vhdx", "diagcab", "py", "pyw",
];

/// Щелчок по такому файлу показывает его в папке: прислать его мог кто угодно.
pub fn runs(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| RUNS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Имя, которое примет Windows и которое не притворяется другим.
pub fn safe_name(s: &str) -> String {
    let hidden = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    let clean: String = s.chars().filter(|c| !hidden(*c)).map(|c| if r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect();
    let mut name = clean.trim().trim_end_matches(['.', ' ']).to_string();
    // Путь целиком длиннее 260 знаков Windows не примет; расширение сохраняем.
    if name.chars().count() > 150 {
        let ext = Path::new(&name).extension().and_then(|e| e.to_str()).filter(|e| e.len() <= 12).map(|e| format!(".{e}")).unwrap_or_default();
        name = name.chars().take(150).collect::<String>().trim_end().to_string() + &ext;
    }
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let numbered = |p: &str| stem.strip_prefix(p).is_some_and(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()));
    if name.is_empty() || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT") {
        name.insert(0, '_');
    }
    name
}

/// Подпись вложения — уже имя файла с расширением. У музыки это «Исполнитель — Название», и точка там ничего не значит.
pub fn has_extension(kind: MediaKind, label: &str) -> bool {
    const AUDIO: &[&str] = &["mp3", "m4a", "ogg", "oga", "opus", "flac", "wav", "aac", "wma", "aif", "aiff", "ape", "alac", "mka", "mid", "amr"];
    match label.rsplit_once('.') {
        Some((_, ext)) if kind == MediaKind::Audio => AUDIO.contains(&ext.to_ascii_lowercase().as_str()),
        Some((_, ext)) => !ext.is_empty(),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_not_opened_by_a_click() {
        assert!(runs(Path::new("C:\\x\\Счёт.pdf.EXE")));
        assert!(runs(Path::new("a.lnk")));
        assert!(!runs(Path::new("a.pdf")));
        assert!(!runs(Path::new("exe")));
    }

    #[test]
    fn a_name_cannot_pretend_or_break() {
        assert_eq!(safe_name("a/b:c.txt"), "a_b_c.txt");
        assert_eq!(safe_name("фото\u{202e}gpj.exe"), "фотоgpj.exe");
        assert_eq!(safe_name("a.exe. . "), "a.exe");
        assert_eq!(safe_name("con.txt"), "_con.txt");
        assert_eq!(safe_name("COM1"), "_COM1");
        assert_eq!(safe_name("common.txt"), "common.txt");
        assert_eq!(safe_name("..."), "_");
        assert!(safe_name(&format!("{}.pdf", "я".repeat(300))).ends_with(".pdf"));
    }

    #[test]
    fn a_dot_in_a_song_title_is_not_an_extension() {
        assert!(!has_extension(MediaKind::Audio, "Mr. X — Song"));
        assert!(!has_extension(MediaKind::Audio, "Песня vol.2"));
        assert!(has_extension(MediaKind::Audio, "song.MP3"));
        assert!(has_extension(MediaKind::File, "archive.001"));
        assert!(!has_extension(MediaKind::File, "README"));
    }
}
