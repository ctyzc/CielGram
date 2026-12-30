//! Звук уведомления: системный звук Windows или свой файл, с выбранной громкостью.

use std::path::PathBuf;

/// Дольше этого звук уведомления не играет.
const LONGEST: std::time::Duration = std::time::Duration::from_secs(10);

/// Играет в фоне. `None` — обычный звук уведомлений Windows.
pub fn play(file: Option<PathBuf>, volume: u8) {
    if volume == 0 {
        return;
    }
    let _ = std::thread::Builder::new().name("chime".into()).spawn(move || {
        let Some(path) = file.or_else(windows_sound) else { return system() };
        // Файл не разобран или нет устройства: лучше системный звук, чем тишина.
        if ring(&path, volume).is_err() {
            system();
        }
    });
}

fn ring(path: &std::path::Path, volume: u8) -> anyhow::Result<()> {
    let clip = crate::audio::open(path)?;
    let mut device = rodio::DeviceSinkBuilder::open_default_sink()?;
    device.log_on_drop(false);
    let player = rodio::Player::connect_new(device.mixer());
    player.set_volume(gain(volume));
    player.append(clip);
    let started = std::time::Instant::now();
    while !player.empty() && started.elapsed() < LONGEST {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Ok(())
}

/// Слух различает громкость по степеням, поэтому середина ползунка — это заметно тише половины.
fn gain(volume: u8) -> f32 {
    (f32::from(volume.min(100)) / 100.).powi(2)
}

/// Файл, который сама Windows играет при уведомлении. `None` — звук там выключен или не задан.
fn windows_sound() -> Option<PathBuf> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegGetValueW};
    let key: Vec<u16> = "AppEvents\\Schemes\\Apps\\.Default\\Notification.Default\\.Current\0".encode_utf16().collect();
    let mut text = [0u16; 520];
    let mut size = std::mem::size_of_val(&text) as u32;
    let done = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), std::ptr::null(), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ, std::ptr::null_mut(), text.as_mut_ptr().cast(), &mut size) };
    let end = text.iter().position(|u| *u == 0).unwrap_or(0);
    let path = PathBuf::from(String::from_utf16_lossy(&text[..end]));
    (done == 0 && path.is_file()).then_some(path)
}

fn system() {
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_NODEFAULT};
    let name: Vec<u16> = "Notification.Default\0".encode_utf16().collect();
    unsafe { PlaySoundW(name.as_ptr(), std::ptr::null_mut(), SND_ALIAS | SND_NODEFAULT) };
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_slider_goes_from_silence_to_full() {
        assert!(super::gain(0) == 0. && super::gain(100) == 1. && super::gain(50) < 0.5);
    }
}
