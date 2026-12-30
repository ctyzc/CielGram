//! Звук уведомления: звук Windows, звук из набора программы или свой файл, с выбранной громкостью.

use std::path::PathBuf;

use crate::alerts::Chime;

/// Дольше этого звук уведомления не играет.
const LONGEST: std::time::Duration = std::time::Duration::from_secs(10);

/// Что проиграть: файл или звук из набора.
enum Source {
    File(PathBuf),
    Tune(&'static crate::tunes::Tune),
    Windows,
}

/// Играет в фоне. `None` — звук, выбранный для этого компьютера.
pub fn play(file: Option<PathBuf>, volume: u8) {
    match file {
        Some(path) => start(Source::File(path), volume),
        None => preview(&crate::alerts::get().chime, volume),
    }
}

/// Один из звуков на выбор. Пропавший свой файл и незнакомое имя — это звук Windows.
pub fn preview(chime: &Chime, volume: u8) {
    let source = match chime {
        Chime::System => None,
        Chime::Tune(id) => crate::tunes::find(id).map(Source::Tune),
        Chime::File(name) => crate::alerts::sound_path(name).map(Source::File),
    };
    start(source.unwrap_or(Source::Windows), volume);
}

fn start(source: Source, volume: u8) {
    if volume == 0 {
        return;
    }
    let _ = std::thread::Builder::new().name("chime".into()).spawn(move || {
        let played = match source {
            Source::File(path) => crate::audio::open(&path).and_then(|clip| ring(clip, volume)),
            Source::Tune(tune) => ring(clip(tune), volume),
            Source::Windows => match windows_sound() {
                Some(path) => crate::audio::open(&path).and_then(|clip| ring(clip, volume)),
                None => return system(),
            },
        };
        // Файл не разобран или нет устройства: лучше системный звук, чем тишина.
        if played.is_err() {
            system();
        }
    });
}

fn clip(tune: &crate::tunes::Tune) -> crate::audio::Clip {
    let rate = std::num::NonZero::new(crate::tunes::RATE).unwrap_or(std::num::NonZero::<u32>::MIN);
    Box::new(rodio::buffer::SamplesBuffer::new(std::num::NonZero::<u16>::MIN, rate, tune.samples()))
}

fn ring(clip: crate::audio::Clip, volume: u8) -> anyhow::Result<()> {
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
    /// Звуки из /System/Library/Sounds на Mac — это AIFF.
    #[test]
    fn a_sound_from_a_mac_opens() {
        let mut file = b"FORM\0\0\0\x36AIFFCOMM\0\0\0\x12\0\x01\0\0\0\x04\0\x10".to_vec();
        // 44100 в 80-битной записи с плавающей точкой.
        file.extend_from_slice(&[0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]);
        file.extend_from_slice(b"SSND\0\0\0\x10\0\0\0\0\0\0\0\0\x10\0\x20\0\xf0\0\0\xe0\0");
        let path = std::env::temp_dir().join(format!("cielgram-chime-{}.aiff", std::process::id()));
        std::fs::write(&path, file).unwrap();
        let samples = crate::audio::open(&path).map(|clip| clip.count());
        let _ = std::fs::remove_file(&path);
        assert_eq!(samples.unwrap(), 4);
    }

    #[test]
    fn the_slider_goes_from_silence_to_full() {
        assert!(super::gain(0) == 0. && super::gain(100) == 1. && super::gain(50) < 0.5);
    }
}
