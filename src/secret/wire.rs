//! Что лежит внутри зашифрованного сообщения: язык TL секретных чатов, слои 73–144.
//! Этой схемы нет в grammers, поэтому запись и чтение здесь свои; базовые типы — оттуда.

use grammers_client::tl::{Cursor, Deserializable, Serializable, enums::MessageEntity, types as t};

use super::crypt::FileKey;

/// До какого слоя мы понимаем собеседника.
pub const LAYER: i32 = 144;
/// Старше этого слоя — MTProto 2.0; прежнее шифрование не поддерживаем.
pub const OLDEST: i32 = 73;

const VECTOR: u32 = 0x1cb5c415;

/// Расшифрованная посылка.
#[derive(Clone, Debug, PartialEq)]
pub struct Parcel {
    pub layer: i32,
    pub in_seq: i32,
    pub out_seq: i32,
    pub body: Body,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Letter(Box<Letter>),
    Service { random: i64, action: Action },
    /// Не разобрали: место в переписке оно всё равно занимает.
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Letter {
    pub random: i64,
    pub silent: bool,
    /// Через сколько секунд после просмотра сообщение исчезает; 0 — не исчезает.
    pub ttl: i32,
    pub text: String,
    pub media: Option<Media>,
    pub marks: Vec<MessageEntity>,
    pub reply: Option<i64>,
    pub album: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Media {
    File(Box<File>),
    Geo { lat: f64, long: f64 },
    Venue { lat: f64, long: f64, title: String, address: String },
    Contact { phone: String, first: String, last: String },
    Link(String),
    /// Стикер из набора: он лежит у Telegram открыто, зашифрована только ссылка на него.
    Sticker { id: i64, hash: i64, dc: i32, mime: String, size: i32, w: i32, h: i32, emoji: String },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Sort {
    Photo,
    Video,
    Round,
    Gif,
    Voice,
    Audio,
    #[default]
    File,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct File {
    pub sort: Sort,
    /// Мелкая картинка в JPEG, пока файл не скачан.
    pub thumb: Vec<u8>,
    pub thumb_w: i32,
    pub thumb_h: i32,
    pub w: i32,
    pub h: i32,
    pub duration: i32,
    pub size: i64,
    pub mime: String,
    pub name: String,
    pub wave: Vec<u8>,
    pub key: FileKey,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Action {
    Timer(i32),
    Read(Vec<i64>),
    Delete(Vec<i64>),
    Screenshot(Vec<i64>),
    Flush,
    Resend { from: i32, to: i32 },
    Layer(i32),
    Typing(bool),
    RequestKey { exchange: i64, half: Vec<u8> },
    AcceptKey { exchange: i64, half: Vec<u8>, print: i64 },
    AbortKey(i64),
    CommitKey { exchange: i64, print: i64 },
    Noop,
}

fn put(out: &mut Vec<u8>, x: impl Serializable) {
    x.serialize(&mut |b: &[u8]| out.extend_from_slice(b));
}

pub fn write(parcel: &Parcel) -> Vec<u8> {
    let mut out = Vec::new();
    put(&mut out, 0x1be31789u32);
    // Случайная приставка: два одинаковых сообщения шифруются в разное.
    put(&mut out, super::crypt::random::<31>().to_vec());
    put(&mut out, LAYER);
    put(&mut out, parcel.in_seq);
    put(&mut out, parcel.out_seq);
    match &parcel.body {
        Body::Letter(letter) => letter.write(&mut out, parcel.layer),
        Body::Service { random, action } => {
            put(&mut out, 0x73164160u32);
            put(&mut out, *random);
            action.write(&mut out);
        }
        Body::Unknown => {}
    }
    out
}

impl Letter {
    /// `layer` — что понимает собеседник.
    fn write(&self, out: &mut Vec<u8>, layer: i32) {
        let marks: Vec<&MessageEntity> = self.marks.iter().filter(|m| known(m, layer)).collect();
        let mut flags = 0u32;
        for (bit, on) in [(3, self.reply.is_some()), (5, self.silent), (7, !marks.is_empty()), (9, self.media.is_some()), (17, self.album.is_some())] {
            flags |= u32::from(on) << bit;
        }
        put(out, 0x91cc4674u32);
        put(out, flags);
        put(out, self.random);
        put(out, self.ttl);
        put(out, self.text.clone());
        if let Some(media) = &self.media {
            media.write(out, layer);
        }
        if !marks.is_empty() {
            put(out, VECTOR);
            put(out, marks.len() as i32);
            for mark in marks {
                match mark {
                    // В секретных чатах своя, старая запись цитаты.
                    MessageEntity::Blockquote(q) => {
                        put(out, 0x20df5d0u32);
                        put(out, q.offset);
                        put(out, q.length);
                    }
                    other => put(out, (*other).clone()),
                }
            }
        }
        if let Some(reply) = self.reply {
            put(out, reply);
        }
        if let Some(album) = self.album {
            put(out, album);
        }
    }
}

fn known(mark: &MessageEntity, layer: i32) -> bool {
    use MessageEntity as E;
    match mark {
        E::Bold(_) | E::Italic(_) | E::Code(_) | E::Pre(_) | E::TextUrl(_) => true,
        E::Underline(_) | E::Strike(_) | E::Blockquote(_) => layer >= 101,
        E::Spoiler(_) | E::CustomEmoji(_) => layer >= 144,
        _ => false,
    }
}

impl Media {
    fn write(&self, out: &mut Vec<u8>, layer: i32) {
        match self {
            Media::File(file) => file.write(out, layer),
            Media::Geo { lat, long } => {
                put(out, 0x35480a59u32);
                put(out, *lat);
                put(out, *long);
            }
            Media::Venue { lat, long, title, address } => {
                put(out, 0x8a0df56fu32);
                put(out, *lat);
                put(out, *long);
                for s in [title.as_str(), address, "", ""] {
                    put(out, s.to_string());
                }
            }
            Media::Contact { phone, first, last } => {
                put(out, 0x588a0a97u32);
                for s in [phone, first, last] {
                    put(out, s.clone());
                }
                put(out, 0i32);
            }
            Media::Link(url) => {
                put(out, 0xe50511d8u32);
                put(out, url.clone());
            }
            // Сами стикеров из наборов не шлём.
            Media::Sticker { .. } => put(out, 0x89f5c4au32),
        }
    }
}

impl File {
    fn write(&self, out: &mut Vec<u8>, layer: i32) {
        let big = layer >= 143;
        let head = |out: &mut Vec<u8>, id: u32| {
            put(out, id);
            put(out, self.thumb.clone());
            put(out, self.thumb_w);
            put(out, self.thumb_h);
        };
        let key = |out: &mut Vec<u8>| {
            put(out, self.key.key.to_vec());
            put(out, self.key.iv.to_vec());
        };
        if self.sort == Sort::Photo {
            head(out, 0xf1fa8d78);
            for n in [self.w, self.h, self.size as i32] {
                put(out, n);
            }
            key(out);
            put(out, String::new());
            return;
        }
        head(out, if big { 0x6abd9782 } else { 0x7afe8ae2 });
        put(out, self.mime.clone());
        if big {
            put(out, self.size);
        } else {
            put(out, self.size as i32);
        }
        key(out);
        let mut attributes: Vec<Vec<u8>> = Vec::new();
        let mut add = |write: &dyn Fn(&mut Vec<u8>)| {
            let mut a = Vec::new();
            write(&mut a);
            attributes.push(a);
        };
        if !self.name.is_empty() {
            add(&|a| {
                put(a, 0x15590068u32);
                put(a, self.name.clone());
            });
        }
        match self.sort {
            Sort::Video | Sort::Round | Sort::Gif => add(&|a| {
                put(a, 0xef02ce6u32);
                put(a, u32::from(self.sort == Sort::Round));
                for n in [self.duration, self.w, self.h] {
                    put(a, n);
                }
            }),
            Sort::Voice | Sort::Audio => add(&|a| {
                let voice = self.sort == Sort::Voice;
                put(a, 0x9852f9c6u32);
                put(a, u32::from(voice) << 10 | u32::from(!self.wave.is_empty()) << 2);
                put(a, self.duration);
                if !self.wave.is_empty() {
                    put(a, self.wave.clone());
                }
            }),
            _ if self.w > 0 => add(&|a| {
                put(a, 0x6c37c15cu32);
                put(a, self.w);
                put(a, self.h);
            }),
            _ => {}
        }
        if self.sort == Sort::Gif {
            add(&|a| put(a, 0x11b58939u32));
        }
        put(out, VECTOR);
        put(out, attributes.len() as i32);
        out.extend(attributes.concat());
        put(out, String::new());
    }
}

impl Action {
    fn write(&self, out: &mut Vec<u8>) {
        let list = |out: &mut Vec<u8>, id: u32, ids: &[i64]| {
            put(out, id);
            put(out, VECTOR);
            put(out, ids.len() as i32);
            ids.iter().for_each(|i| put(out, *i));
        };
        match self {
            Action::Timer(seconds) => {
                put(out, 0xa1733aecu32);
                put(out, *seconds);
            }
            Action::Read(ids) => list(out, 0xc4f40be, ids),
            Action::Delete(ids) => list(out, 0x65614304, ids),
            Action::Screenshot(ids) => list(out, 0x8ac1f475, ids),
            Action::Flush => put(out, 0x6719e45cu32),
            Action::Resend { from, to } => {
                put(out, 0x511110b0u32);
                put(out, *from);
                put(out, *to);
            }
            Action::Layer(layer) => {
                put(out, 0xf3048883u32);
                put(out, *layer);
            }
            Action::Typing(on) => {
                put(out, 0xccb27641u32);
                put(out, if *on { 0x16bf744eu32 } else { 0xfd5ec8f5 });
            }
            Action::RequestKey { exchange, half } => {
                put(out, 0xf3c9611bu32);
                put(out, *exchange);
                put(out, half.clone());
            }
            Action::AcceptKey { exchange, half, print } => {
                put(out, 0x6fe1735bu32);
                put(out, *exchange);
                put(out, half.clone());
                put(out, *print);
            }
            Action::AbortKey(exchange) => {
                put(out, 0xdd05ec6bu32);
                put(out, *exchange);
            }
            Action::CommitKey { exchange, print } => {
                put(out, 0xec2e0b9bu32);
                put(out, *exchange);
                put(out, *print);
            }
            Action::Noop => put(out, 0xa82fdd63u32),
        }
    }
}

fn get<T: Deserializable>(from: &mut Cursor<'_>) -> anyhow::Result<T> {
    Ok(T::deserialize(from)?)
}

pub fn read(plain: &[u8]) -> anyhow::Result<Parcel> {
    let from = &mut Cursor::from_slice(plain);
    anyhow::ensure!(get::<u32>(from)? == 0x1be31789, "not a layered message");
    anyhow::ensure!(get::<Vec<u8>>(from)?.len() >= 15, "too few random bytes");
    let (layer, in_seq, out_seq) = (get(from)?, get(from)?, get(from)?);
    let body = body(from).unwrap_or(Body::Unknown);
    Ok(Parcel { layer, in_seq, out_seq, body })
}

fn body(from: &mut Cursor<'_>) -> anyhow::Result<Body> {
    let id: u32 = get(from)?;
    Ok(match id {
        // 46 и 73 отличаются лишь набором флагов.
        0x36b091de | 0x91cc4674 => {
            let flags: u32 = get(from)?;
            let has = |bit: u32| flags >> bit & 1 == 1;
            let mut letter = Letter { silent: has(5), random: get(from)?, ttl: get::<i32>(from)?.max(0), text: get(from)?, ..Letter::default() };
            if has(9) {
                let (media, caption) = media(from)?;
                letter.media = media;
                // Подпись раньше ехала внутри вложения.
                if letter.text.is_empty() {
                    letter.text = caption;
                }
            }
            if has(7) {
                letter.marks = vector(from, mark)?.into_iter().flatten().collect();
            }
            if has(11) {
                let _: String = get(from)?;
            }
            if has(3) {
                letter.reply = Some(get(from)?);
            }
            if has(17) && id == 0x91cc4674 {
                letter.album = Some(get(from)?);
            }
            Body::Letter(Box::new(letter))
        }
        0x204d3878 => {
            let mut letter = Letter { random: get(from)?, ttl: get::<i32>(from)?.max(0), text: get(from)?, ..Letter::default() };
            let (media, caption) = media(from)?;
            letter.media = media;
            if letter.text.is_empty() {
                letter.text = caption;
            }
            Body::Letter(Box::new(letter))
        }
        0x73164160 => Body::Service { random: get(from)?, action: action(from)? },
        _ => Body::Unknown,
    })
}

fn vector<T>(from: &mut Cursor<'_>, mut one: impl FnMut(&mut Cursor<'_>) -> anyhow::Result<T>) -> anyhow::Result<Vec<T>> {
    anyhow::ensure!(get::<u32>(from)? == VECTOR, "not a vector");
    let len: i32 = get(from)?;
    // Память под чужое число не выделяем заранее.
    (0..len).map(|_| one(from)).collect()
}

fn mark(from: &mut Cursor<'_>) -> anyhow::Result<Option<MessageEntity>> {
    let (id, offset, length): (u32, i32, i32) = (get(from)?, get(from)?, get(from)?);
    Ok(Some(match id {
        0xbd610bc9 => t::MessageEntityBold { offset, length }.into(),
        0x826f8b60 => t::MessageEntityItalic { offset, length }.into(),
        0x28a20571 => t::MessageEntityCode { offset, length }.into(),
        0x73924be0 => t::MessageEntityPre { offset, length, language: get(from)? }.into(),
        0x76a6d327 => t::MessageEntityTextUrl { offset, length, url: get(from)? }.into(),
        0x352dca58 => t::MessageEntityMentionName { offset, length, user_id: i64::from(get::<i32>(from)?) }.into(),
        0x9c4e7e8b => t::MessageEntityUnderline { offset, length }.into(),
        0xbf0693d4 => t::MessageEntityStrike { offset, length }.into(),
        0x20df5d0 => t::MessageEntityBlockquote { collapsed: false, offset, length }.into(),
        0x32ca960f => t::MessageEntitySpoiler { offset, length }.into(),
        0xc8cf05f8 => t::MessageEntityCustomEmoji { offset, length, document_id: get(from)? }.into(),
        0xfa04579d => t::MessageEntityMention { offset, length }.into(),
        0x6f635b0d => t::MessageEntityHashtag { offset, length }.into(),
        0x6ed02538 => t::MessageEntityUrl { offset, length }.into(),
        // Команды ботов, почта, телефоны, карты и «неизвестное»: в тексте и так всё видно.
        0x6cef8ac7 | 0x64e475c2 | 0x9b69e34b | 0x4c4e743f | 0x761e6af4 | 0xbb92ba95 => return Ok(None),
        id => anyhow::bail!("unknown mark {id:x}"),
    }))
}

fn media(from: &mut Cursor<'_>) -> anyhow::Result<(Option<Media>, String)> {
    let id: u32 = get(from)?;
    let mut caption = String::new();
    let media = match id {
        0x89f5c4a => return Ok((None, caption)),
        0xf1fa8d78 | 0x32798a8c => {
            let (thumb, thumb_w, thumb_h, w, h) = (get(from)?, get(from)?, get(from)?, get(from)?, get(from)?);
            let size = i64::from(get::<i32>(from)?);
            let key = file_key(from)?;
            if id == 0xf1fa8d78 {
                caption = get(from)?;
            }
            Media::File(Box::new(File { sort: Sort::Photo, thumb, thumb_w, thumb_h, w, h, duration: 0, size, mime: "image/jpeg".into(), name: String::new(), wave: Vec::new(), key }))
        }
        0x970c8c0e | 0x524a415d => {
            let (thumb, thumb_w, thumb_h, duration, mime, w, h) = (get(from)?, get(from)?, get(from)?, get(from)?, get(from)?, get(from)?, get(from)?);
            let size = i64::from(get::<i32>(from)?);
            let key = file_key(from)?;
            if id == 0x970c8c0e {
                caption = get(from)?;
            }
            Media::File(Box::new(File { sort: Sort::Video, thumb, thumb_w, thumb_h, w, h, duration, size, mime, name: String::new(), wave: Vec::new(), key }))
        }
        0x57e0a9cb => {
            let (duration, mime) = (get(from)?, get(from)?);
            let size = i64::from(get::<i32>(from)?);
            Media::File(Box::new(File { sort: Sort::Voice, thumb: Vec::new(), thumb_w: 0, thumb_h: 0, w: 0, h: 0, duration, size, mime, name: String::new(), wave: Vec::new(), key: file_key(from)? }))
        }
        0x6abd9782 | 0x7afe8ae2 => {
            let (thumb, thumb_w, thumb_h, mime) = (get(from)?, get(from)?, get(from)?, get(from)?);
            let size = if id == 0x6abd9782 { get(from)? } else { i64::from(get::<i32>(from)?) };
            let key = file_key(from)?;
            let mut file = File { sort: Sort::File, thumb, thumb_w, thumb_h, w: 0, h: 0, duration: 0, size, mime, name: String::new(), wave: Vec::new(), key };
            vector(from, |from| attribute(from, &mut file).map(|_| ()))?;
            caption = get(from)?;
            Media::File(Box::new(file))
        }
        0x35480a59 => Media::Geo { lat: get(from)?, long: get(from)? },
        0x8a0df56f => {
            let place = Media::Venue { lat: get(from)?, long: get(from)?, title: get(from)?, address: get(from)? };
            let _: (String, String) = (get(from)?, get(from)?);
            place
        }
        0x588a0a97 => {
            let who = Media::Contact { phone: get(from)?, first: get(from)?, last: get(from)? };
            let _: i32 = get(from)?;
            who
        }
        0xe50511d8 => Media::Link(get(from)?),
        0xfa95b0dd => {
            let (id, hash) = (get(from)?, get(from)?);
            let _: i32 = get(from)?;
            let (mime, size) = (get(from)?, get(from)?);
            old_thumb(from)?;
            let dc = get(from)?;
            let mut file = File { sort: Sort::File, thumb: Vec::new(), thumb_w: 0, thumb_h: 0, w: 0, h: 0, duration: 0, size: 0, mime: String::new(), name: String::new(), wave: Vec::new(), key: FileKey { key: [0; 32], iv: [0; 32] } };
            let mut emoji = String::new();
            vector(from, |from| {
                if let Some(e) = attribute(from, &mut file)? {
                    emoji = e;
                }
                Ok(())
            })?;
            Media::Sticker { id, hash, dc, mime, size, w: file.w, h: file.h, emoji }
        }
        _ => anyhow::bail!("unknown media {id:x}"),
    };
    if let Media::File(file) = &media {
        anyhow::ensure!(file.size >= 0, "bad size");
    }
    Ok((Some(media), caption))
}

fn file_key(from: &mut Cursor<'_>) -> anyhow::Result<FileKey> {
    let (key, iv): (Vec<u8>, Vec<u8>) = (get(from)?, get(from)?);
    FileKey::from(&key, &iv)
}

/// Размер картинки из старых слоёв: нам он не нужен, но его надо пройти.
fn old_thumb(from: &mut Cursor<'_>) -> anyhow::Result<()> {
    let id: u32 = get(from)?;
    let _: String = get(from)?;
    if id == 0xe17e23c {
        return Ok(());
    }
    anyhow::ensure!(matches!(id, 0x77bfb61b | 0xe9a734fa), "unknown size");
    let place: u32 = get(from)?;
    if place == 0x53d69076 {
        let _: i32 = get(from)?;
    }
    let _: (i64, i32, i64) = (get(from)?, get(from)?, get(from)?);
    let _: (i32, i32) = (get(from)?, get(from)?);
    if id == 0x77bfb61b {
        let _: i32 = get(from)?;
    } else {
        let _: Vec<u8> = get(from)?;
    }
    Ok(())
}

/// Дописывает сведения о файле; у стикера возвращает его эмодзи.
fn attribute(from: &mut Cursor<'_>, file: &mut File) -> anyhow::Result<Option<String>> {
    match get::<u32>(from)? {
        0x6c37c15c => (file.w, file.h) = (get(from)?, get(from)?),
        0x11b58939 => file.sort = Sort::Gif,
        0x15590068 => file.name = get(from)?,
        0x5910cccb => (file.sort, file.duration, file.w, file.h) = (video(file.sort, false), get(from)?, get(from)?, get(from)?),
        0xef02ce6 => {
            let round = get::<u32>(from)? & 1 == 1;
            (file.sort, file.duration, file.w, file.h) = (video(file.sort, round), get(from)?, get(from)?, get(from)?);
        }
        0x51448e5 => (file.sort, file.duration) = (Sort::Audio, get(from)?),
        0xded218e0 => {
            (file.sort, file.duration) = (Sort::Audio, get(from)?);
            let _: (String, String) = (get(from)?, get(from)?);
        }
        0x9852f9c6 => {
            let flags: u32 = get(from)?;
            (file.sort, file.duration) = (if flags >> 10 & 1 == 1 { Sort::Voice } else { Sort::Audio }, get(from)?);
            for bit in [0, 1] {
                if flags >> bit & 1 == 1 {
                    let text: String = get(from)?;
                    if bit == 0 && file.name.is_empty() {
                        file.name = text;
                    }
                }
            }
            if flags >> 2 & 1 == 1 {
                file.wave = get(from)?;
            }
        }
        0xfb0a5727 => return Ok(Some(String::new())),
        0x3a556302 => {
            let emoji = get(from)?;
            if get::<u32>(from)? == 0x861cc8a0 {
                let _: String = get(from)?;
            }
            return Ok(Some(emoji));
        }
        id => anyhow::bail!("unknown attribute {id:x}"),
    }
    Ok(None)
}

/// Пометка «анимация» может прийти и до, и после размеров.
fn video(now: Sort, round: bool) -> Sort {
    match now {
        Sort::Gif => Sort::Gif,
        _ if round => Sort::Round,
        _ => Sort::Video,
    }
}

fn action(from: &mut Cursor<'_>) -> anyhow::Result<Action> {
    let ids = |from: &mut Cursor<'_>| vector(from, get::<i64>);
    Ok(match get::<u32>(from)? {
        0xa1733aec => Action::Timer(get(from)?),
        0xc4f40be => Action::Read(ids(from)?),
        0x65614304 => Action::Delete(ids(from)?),
        0x8ac1f475 => Action::Screenshot(ids(from)?),
        0x6719e45c => Action::Flush,
        0x511110b0 => Action::Resend { from: get(from)?, to: get(from)? },
        0xf3048883 => Action::Layer(get(from)?),
        0xccb27641 => Action::Typing(get::<u32>(from)? != 0xfd5ec8f5),
        0xf3c9611b => Action::RequestKey { exchange: get(from)?, half: get(from)? },
        0x6fe1735b => Action::AcceptKey { exchange: get(from)?, half: get(from)?, print: get(from)? },
        0xdd05ec6b => Action::AbortKey(get(from)?),
        0xec2e0b9b => Action::CommitKey { exchange: get(from)?, print: get(from)? },
        0xa82fdd63 => Action::Noop,
        id => anyhow::bail!("unknown action {id:x}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there_and_back(body: Body) {
        let parcel = Parcel { layer: LAYER, in_seq: 4, out_seq: 7, body };
        assert_eq!(read(&write(&parcel)).unwrap(), parcel);
    }

    fn file(sort: Sort) -> Media {
        let (name, mime) = if sort == Sort::Photo { ("", "image/jpeg") } else { ("a.bin", "x/y") };
        let sound = matches!(sort, Sort::Voice | Sort::Audio);
        let (w, h) = if sound || sort == Sort::File { (0, 0) } else { (640, 480) };
        let duration = if matches!(sort, Sort::Photo | Sort::File) { 0 } else { 5 };
        Media::File(Box::new(File { sort, thumb: vec![1, 2, 3], thumb_w: 9, thumb_h: 8, w, h, duration, size: 70_000, mime: mime.into(), name: name.into(), wave: if sound { vec![3; 7] } else { Vec::new() }, key: FileKey::fresh() }))
    }

    #[test]
    fn letters_survive_the_trip() {
        there_and_back(Body::Letter(Box::new(Letter { random: -5, text: "Привет".into(), ..Letter::default() })));
        let marks = vec![t::MessageEntityBold { offset: 0, length: 2 }.into(), t::MessageEntityBlockquote { collapsed: false, offset: 1, length: 1 }.into(), t::MessageEntitySpoiler { offset: 0, length: 1 }.into()];
        there_and_back(Body::Letter(Box::new(Letter { random: 1, silent: true, ttl: 30, text: "текст".into(), marks, reply: Some(77), album: Some(-3), media: Some(file(Sort::Photo)) })));
        for sort in [Sort::Photo, Sort::Video, Sort::Round, Sort::Gif, Sort::Voice, Sort::Audio, Sort::File] {
            there_and_back(Body::Letter(Box::new(Letter { media: Some(file(sort)), ..Letter::default() })));
        }
        for media in [
            Media::Geo { lat: 1.5, long: -2. },
            Media::Venue { lat: 1., long: 2., title: "Парк".into(), address: "Улица".into() },
            Media::Contact { phone: "+1".into(), first: "А".into(), last: String::new() },
            Media::Link("https://example.org".into()),
        ] {
            there_and_back(Body::Letter(Box::new(Letter { media: Some(media), ..Letter::default() })));
        }
    }

    #[test]
    fn actions_survive_the_trip() {
        for action in [
            Action::Timer(60),
            Action::Read(vec![1, -2]),
            Action::Delete(vec![]),
            Action::Screenshot(vec![5]),
            Action::Flush,
            Action::Resend { from: 2, to: 8 },
            Action::Layer(144),
            Action::Typing(true),
            Action::Typing(false),
            Action::RequestKey { exchange: 5, half: vec![1; 256] },
            Action::AcceptKey { exchange: 5, half: vec![1; 256], print: -9 },
            Action::AbortKey(1),
            Action::CommitKey { exchange: 2, print: 3 },
            Action::Noop,
        ] {
            there_and_back(Body::Service { random: 8, action });
        }
    }

    #[test]
    fn an_older_client_gets_only_what_it_knows() {
        let marks = vec![t::MessageEntityBold { offset: 0, length: 1 }.into(), t::MessageEntitySpoiler { offset: 0, length: 1 }.into()];
        let letter = Letter { text: "а".into(), marks: marks.clone(), media: Some(file(Sort::Video)), ..Letter::default() };
        let parcel = Parcel { layer: OLDEST, in_seq: 0, out_seq: 1, body: Body::Letter(Box::new(letter)) };
        let Body::Letter(got) = read(&write(&parcel)).unwrap().body else { panic!() };
        assert_eq!((got.marks, got.media.is_some()), (marks[..1].to_vec(), true));
    }

    #[test]
    fn an_unknown_body_keeps_its_place() {
        let mut bytes = write(&Parcel { layer: 200, in_seq: 2, out_seq: 5, body: Body::Unknown });
        bytes.extend(0xdeadbeefu32.to_le_bytes());
        let got = read(&bytes).unwrap();
        assert_eq!((got.in_seq, got.out_seq, got.body), (2, 5, Body::Unknown));
        assert!(read(&bytes[..20]).is_err() && read(&[]).is_err());
    }
}
