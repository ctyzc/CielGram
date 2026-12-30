//! Звук уведомления: звук Windows, звук из набора программы или свой файл, с выбранной громкостью.

use std::{
    path::PathBuf,
    sync::{LazyLock, mpsc},
    time::Duration,
};

use rodio::Source as _;

use crate::alerts::Chime;

/// Дольше этого звук уведомления не играет.
const LONGEST: Duration = Duration::from_secs(10);
/// Столько устройство остаётся открытым после последнего звука: открытие каждый раз
/// заново съедает начало, а короткий звук пропадает целиком.
const AWAKE: Duration = Duration::from_secs(15);
/// Тишина перед первым звуком: пока устройство просыпается, пропасть должна она.
const WAKING: Duration = Duration::from_millis(400);

/// Что проиграть: файл или звук из набора.
enum Source {
    File(PathBuf),
    Tune(&'static crate::tunes::Tune),
    Windows,
}

/// Звук уведомления, в фоне. `None` — звук, выбранный для этого компьютера.
pub fn play(file: Option<PathBuf>, volume: u8) {
    send(source(file), volume, false);
}

/// То же по щелчку в настройках: прежнее прослушивание замолкает.
pub fn listen(file: Option<PathBuf>, volume: u8) {
    send(source(file), volume, true);
}

/// Прослушать один из звуков на выбор.
pub fn preview(chime: &Chime, volume: u8) {
    send(chosen(chime), volume, true);
}

/// Открывает устройство заранее: тогда первый же щелчок по звуку слышен сразу и целиком.
pub fn wake() {
    let _ = SPEAKER.send(None);
}

fn source(file: Option<PathBuf>) -> Source {
    file.map_or_else(|| chosen(&crate::alerts::get().chime), Source::File)
}

/// Пропавший свой файл и незнакомое имя — это звук Windows.
fn chosen(chime: &Chime) -> Source {
    let source = match chime {
        Chime::System => None,
        Chime::Tune(id) => crate::tunes::find(id).map(Source::Tune),
        Chime::File(name) => crate::alerts::sound_path(name).map(Source::File),
    };
    source.unwrap_or(Source::Windows)
}

struct Ask {
    source: Source,
    volume: u8,
    /// Из настроек: такой звук сменяет предыдущий такой же.
    preview: bool,
}

/// Все звуки играет один поток: он держит устройство открытым.
static SPEAKER: LazyLock<mpsc::Sender<Option<Ask>>> = LazyLock::new(|| {
    let (tx, rx) = mpsc::channel();
    // Без потока звука не будет, но и падать не из-за чего.
    let _ = std::thread::Builder::new().name("chime".into()).spawn(move || speaker(rx));
    tx
});

fn send(source: Source, volume: u8, preview: bool) {
    if volume > 0 {
        let _ = SPEAKER.send(Some(Ask { source, volume, preview }));
    }
}

/// `None` в очереди — только открыть устройство.
fn speaker(asks: mpsc::Receiver<Option<Ask>>) {
    let mut device: Option<rodio::MixerDeviceSink> = None;
    // Брошенный плеер замолкает, поэтому звучащие хранятся здесь.
    let mut notes: Vec<rodio::Player> = Vec::new();
    let mut heard: Option<rodio::Player> = None;
    loop {
        let ask = match asks.recv_timeout(AWAKE) {
            Ok(ask) => ask,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                notes.retain(|p| !p.empty());
                if notes.is_empty() && heard.as_ref().is_none_or(|p| p.empty()) {
                    // Следующий звук откроет то устройство, которое выбрано тогда.
                    heard = None;
                    device = None;
                }
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        let woken = device.is_none();
        if woken {
            device = rodio::DeviceSinkBuilder::open_default_sink().ok().map(|mut d| {
                d.log_on_drop(false);
                d
            });
        }
        let Some(ask) = ask else { continue };
        if ask.preview {
            heard = None;
        }
        let clip = match ask.source {
            Source::File(path) => crate::audio::open(&path),
            Source::Tune(tune) => Ok(clip(tune)),
            Source::Windows => match windows_sound() {
                Some(path) => crate::audio::open(&path),
                None => {
                    system();
                    continue;
                }
            },
        };
        // Файл не разобран или нет устройства: лучше системный звук, чем тишина.
        let (Ok(clip), Some(device)) = (clip, &device) else {
            system();
            continue;
        };
        let player = rodio::Player::connect_new(device.mixer());
        player.set_volume(gain(ask.volume));
        let clip = clip.take_duration(LONGEST);
        if woken {
            player.append(clip.delay(WAKING));
        } else {
            player.append(clip);
        }
        if ask.preview {
            heard = Some(player);
        } else {
            notes.retain(|p| !p.empty());
            notes.push(player);
        }
    }
}

fn clip(tune: &crate::tunes::Tune) -> crate::audio::Clip {
    let rate = std::num::NonZero::new(crate::tunes::RATE).unwrap_or(std::num::NonZero::<u32>::MIN);
    Box::new(rodio::buffer::SamplesBuffer::new(std::num::NonZero::<u16>::MIN, rate, tune.samples()))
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
