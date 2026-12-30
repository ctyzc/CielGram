//! Звуки уведомлений, вшитые в программу: из Ubuntu Touch и Ubuntu, под лицензиями Creative
//! Commons. Откуда каждый и кто автор — в `assets/sounds/LICENSE.md`.

/// Звук из набора: под `id` он записан в настройках.
pub struct Tune {
    pub id: &'static str,
    /// Название, как его дал автор.
    pub name: &'static str,
    /// Ogg Vorbis.
    pub data: &'static [u8],
    /// Выравнивает громкость: записаны звуки очень по-разному.
    pub gain: f32,
}

macro_rules! tunes {
    ($($id:literal $name:literal $gain:literal;)*) => {
        &[$(Tune { id: $id, name: $name, data: include_bytes!(concat!("../assets/sounds/", $id, ".ogg")), gain: $gain }),*]
    };
}

pub const ALL: &[Tune] = tunes![
    "message-new-instant" "Message" 1.5;
    "message" "Pop" 2.0;
    "bell" "Bell" 1.7;
    "complete" "Complete" 0.85;
    "positive" "Positive" 1.4;
    "amsterdam" "Amsterdam" 1.5;
    "blip" "Blip" 1.9;
    "mallet" "Mallet" 1.4;
    "rhodes" "Rhodes" 2.0;
    "slick" "Slick" 1.4;
    "soft-delay" "Soft delay" 1.4;
    "xylo" "Xylo" 2.3;
    "sintesis" "Sintesis" 2.7;
    "sintonia" "Sintonia" 2.6;
    "ede" "Ede" 0.75;
];

pub fn find(id: &str) -> Option<&'static Tune> {
    ALL.iter().find(|t| t.id == id)
}

#[cfg(test)]
mod tests {
    use rodio::Source as _;

    use super::*;

    #[test]
    fn every_tune_opens_and_is_heard() {
        for tune in ALL {
            let clip = rodio::Decoder::new(std::io::Cursor::new(tune.data)).unwrap_or_else(|e| panic!("{}: {e}", tune.id));
            let (channels, rate) = (clip.channels().get(), clip.sample_rate().get());
            let samples: Vec<f32> = clip.collect();
            let seconds = samples.len() as f32 / f32::from(channels) / rate as f32;
            let peak = samples.iter().fold(0f32, |m, s| m.max(s.abs())) * tune.gain;
            assert!((0.2..5.).contains(&seconds), "{}: {seconds} s", tune.id);
            assert!((0.4..=1.05).contains(&peak), "{}: peak {peak}", tune.id);
        }
        assert!(find("message").is_some() && find("drop").is_none());
    }
}
