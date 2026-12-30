//! Звонки один на один, голосом и с видео, и голосовые чаты групп (`group`).
//!
//! Протокол Telegram (запрос, ключи, сигнальные пакеты) ведёт `engine`, шифрование и сеть —
//! библиотека ntgcalls, звук — `audio`, кадры — `picture`. Про grammers и GPUI эти модули не знают.

pub mod audio;
pub mod engine;
pub mod group;
mod nocodec;
pub mod picture;

/// Что окно просит сделать.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Позвонить человеку.
    Start { user: i64, video: bool },
    /// Ответить на входящий: со своей камерой или без неё.
    Accept { video: bool },
    /// Положить трубку, отклонить или отменить.
    Hangup,
    Mute(bool),
    /// Включить или выключить свою камеру.
    Camera(bool),
    /// Выбрали другой микрофон, динамики или камеру.
    Devices,
}

/// На каком шаге звонок.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// Запрос отправлен, у собеседника ещё не звонит.
    Calling,
    /// У собеседника звонит.
    Ringing,
    /// Звонят нам.
    Incoming,
    /// Ключи согласованы, устанавливается соединение.
    Connecting,
    Active,
    /// Кончился; внутри объяснение для человека.
    Ended(String),
}

/// Всё, что окну нужно знать о звонке. Присылается целиком при каждом изменении.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// Номер звонка внутри этого запуска.
    pub call: u64,
    pub user: i64,
    pub outgoing: bool,
    /// Звонок начат как видеозвонок.
    pub video: bool,
    /// Своя камера включена.
    pub camera: bool,
    /// Собеседник показывает себя или свой экран.
    pub seen: bool,
    /// Среди этого — экран: он важнее лица.
    pub screen: bool,
    /// Свежие кадры: своя камера и собеседник.
    pub faces: std::sync::Arc<picture::Faces>,
    pub stage: Stage,
    /// Четыре эмодзи для сверки ключа голосом.
    pub emojis: String,
    pub muted: bool,
    /// Когда соединились.
    pub since: Option<std::time::Instant>,
    /// Что не так со звуком или камерой, пока разговор идёт.
    pub trouble: Option<String>,
    /// Кто звонил во время этого разговора и получил «занято».
    pub other: Option<i64>,
}
