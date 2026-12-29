//! Стикеры для панели: недавние, установленные наборы, картинки для сетки и отправка.

use crate::lang::tr;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use anyhow::Context as _;
use grammers_client::{Client, media::Document, message::InputMessage, tl};
use grammers_session::types::PeerRef;

use super::{Previews, Tx, previews, to_msg};
use crate::model::{Cmd, Event, Sticker};

/// Всё, что Telegram прислал о стикерах за этот запуск: без этого их не скачать и не отправить.
#[derive(Default)]
struct Known {
    documents: HashMap<i64, tl::types::Document>,
    /// Ключи доступа наборов.
    sets: HashMap<i64, i64>,
    /// Картинки, которые сейчас качаются.
    loading: HashSet<i64>,
}

pub(super) fn reset() {
    *known() = Known::default();
}

fn known() -> MutexGuard<'static, Known> {
    static KNOWN: std::sync::OnceLock<Mutex<Known>> = std::sync::OnceLock::new();
    KNOWN.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Запоминает документы и отдаёт то, что из них является стикерами.
fn remember(documents: Vec<tl::enums::Document>) -> Vec<Sticker> {
    let mut known = known();
    documents
        .into_iter()
        .filter_map(|document| {
            let tl::enums::Document::Document(d) = document else { return None };
            if !matches!(d.mime_type.as_str(), "image/webp" | "application/x-tgsticker" | "video/webm") {
                return None;
            }
            let emoji = d.attributes.iter().find_map(|a| match a {
                tl::enums::DocumentAttribute::Sticker(s) => Some(s.alt.clone()),
                _ => None,
            })?;
            let id = d.id;
            known.documents.insert(id, d);
            Some(Sticker { id, emoji })
        })
        .collect()
}

pub(super) async fn run(
    client: &Client,
    tx: &Tx,
    refs: &HashMap<i64, PeerRef>,
    cmd: Cmd,
) -> anyhow::Result<()> {
    match cmd {
        Cmd::Stickers => lists(client, tx).await?,
        Cmd::Gifs => {
            let list = gifs(client).await?;
            let _ = tx.send(Event::Gifs(list)).await;
        }
        Cmd::KeepMedia { chat, id } => {
            let peer = *refs.get(&chat).context(tr("чат не найден", "chat not found"))?;
            let (peer, id) = super::migrated::route(client, chat, peer, id).await?;
            let message = client.get_messages_by_id(peer, &[id]).await?.into_iter().flatten().next();
            let media = message.and_then(|m| m.media()).context(tr("сообщение не найдено", "message not found"))?;
            use grammers_client::media::Media;
            let (raw, gif) = match media {
                Media::Sticker(s) => (s.document.raw.document, false),
                Media::Document(d) => (d.raw.document, true),
                _ => (None, false),
            };
            let Some(tl::enums::Document::Document(d)) = raw else { anyhow::bail!(tr("сообщение не найдено", "message not found")) };
            keep(client, &d, gif, true).await?;
            let _ = tx.send(Event::StickersChanged).await;
            let _ = tx.send(Event::Done(kept_text(gif).into())).await;
        }
        Cmd::ForgetMedia { id, gif } => {
            let find = || known().documents.get(&id).cloned().context(tr("стикер не найден", "sticker not found"));
            match keep(client, &find()?, gif, false).await {
                Err(e) if e.to_string().contains("FILE_REFERENCE") => {
                    refresh(client, id).await?;
                    keep(client, &find()?, gif, false).await?;
                }
                done => done?,
            }
            let _ = tx.send(Event::StickersChanged).await;
        }
        Cmd::StickerSet { set } => {
            let access_hash = *known().sets.get(&set).context(tr("набор не найден", "set not found"))?;
            let input = tl::types::InputStickerSetId { id: set, access_hash }.into();
            let stickers = fetch_set(client, input).await?;
            let _ = tx.send(Event::StickerSet { set, stickers }).await;
        }
        Cmd::StickerThumbs { ids } => {
            let Some(previews) = previews() else { return Ok(()) };
            for id in ids {
                thumb(previews, client, tx, id);
            }
        }
        Cmd::SendSticker { chat, id, reply_to } => {
            let peer = *refs.get(&chat).context(tr("чат не найден", "chat not found"))?;
            send(client, tx, peer, chat, id, reply_to).await?;
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn kept_text(gif: bool) -> &'static str {
    if gif { tr("GIF сохранён", "GIF saved") } else { tr("Стикер в избранных", "Added to favourites") }
}

/// Добавляет стикер в избранные (GIF — в сохранённые) или убирает его оттуда.
async fn keep(client: &Client, d: &tl::types::Document, gif: bool, on: bool) -> anyhow::Result<()> {
    let id = tl::types::InputDocument { id: d.id, access_hash: d.access_hash, file_reference: d.file_reference.clone() }.into();
    if gif {
        client.invoke(&tl::functions::messages::SaveGif { id, unsave: !on }).await?;
    } else {
        client.invoke(&tl::functions::messages::FaveSticker { id, unfave: !on }).await?;
    }
    Ok(())
}

async fn faved(client: &Client) -> anyhow::Result<Vec<Sticker>> {
    use tl::enums::messages::FavedStickers;
    Ok(match client.invoke(&tl::functions::messages::GetFavedStickers { hash: 0 }).await? {
        FavedStickers::Stickers(f) => remember(f.stickers),
        FavedStickers::NotModified => Vec::new(),
    })
}

async fn recent(client: &Client) -> anyhow::Result<Vec<Sticker>> {
    use tl::enums::messages::RecentStickers;
    Ok(match client.invoke(&tl::functions::messages::GetRecentStickers { attached: false, hash: 0 }).await? {
        RecentStickers::Stickers(r) => remember(r.stickers),
        RecentStickers::NotModified => Vec::new(),
    })
}

async fn gifs(client: &Client) -> anyhow::Result<Vec<Sticker>> {
    use tl::enums::messages::SavedGifs;
    let list = match client.invoke(&tl::functions::messages::GetSavedGifs { hash: 0 }).await? {
        SavedGifs::Gifs(g) => g.gifs,
        SavedGifs::NotModified => Vec::new(),
    };
    let mut known = known();
    Ok(list
        .into_iter()
        .filter_map(|document| {
            let tl::enums::Document::Document(d) = document else { return None };
            let id = d.id;
            known.documents.insert(id, d);
            Some(Sticker { id, emoji: "GIF".into() })
        })
        .collect())
}

/// Ссылка на файл со временем устаревает: перечитываем то место, откуда он взялся.
async fn refresh(client: &Client, id: i64) -> anyhow::Result<()> {
    let set = known().documents.get(&id).and_then(|d| {
        d.attributes.iter().find_map(|a| match a {
            tl::enums::DocumentAttribute::Sticker(s) => Some(s.stickerset.clone()),
            _ => None,
        })
    });
    match set {
        None => drop(gifs(client).await?),
        // Стикер без набора бывает только в избранных и недавних.
        Some(tl::enums::InputStickerSet::Empty) => {
            faved(client).await?;
            recent(client).await?;
        }
        Some(set) => drop(fetch_set(client, set).await?),
    }
    Ok(())
}

async fn lists(client: &Client, tx: &Tx) -> anyhow::Result<()> {
    use tl::enums::messages::AllStickers;
    let faved = faved(client).await?;
    let recent = recent(client).await?;
    let all = client.invoke(&tl::functions::messages::GetAllStickers { hash: 0 }).await?;
    let mut sets = Vec::new();
    if let AllStickers::Stickers(all) = all {
        let mut known = known();
        for tl::enums::StickerSet::Set(s) in all.sets {
            if !s.archived && !s.masks && !s.emojis {
                known.sets.insert(s.id, s.access_hash);
                sets.push((s.id, s.title));
            }
        }
    }
    let _ = tx.send(Event::StickerLists { faved, recent, sets }).await;
    Ok(())
}

async fn fetch_set(client: &Client, stickerset: tl::enums::InputStickerSet) -> anyhow::Result<Vec<Sticker>> {
    use tl::enums::messages::StickerSet;
    let found = client.invoke(&tl::functions::messages::GetStickerSet { stickerset, hash: 0 }).await?;
    Ok(match found {
        StickerSet::Set(s) => remember(s.documents),
        StickerSet::NotModified => Vec::new(),
    })
}

fn document(raw: tl::types::Document) -> Document {
    Document::from_raw_media(tl::types::MessageMediaDocument {
        nopremium: false,
        spoiler: false,
        video: false,
        round: false,
        voice: false,
        document: Some(raw.into()),
        alt_documents: None,
        video_cover: None,
        video_timestamp: None,
        ttl_seconds: None,
    })
}

/// Маленькая неподвижная картинка стикера для сетки.
fn thumb(previews: &Previews, client: &Client, tx: &Tx, id: i64) {
    let base = previews.dir.join(format!("sticker_{id}"));
    let cached = ["webp", "jpg", "png"].into_iter().map(|e| base.with_extension(e)).find(|p| p.exists());
    let raw = match cached {
        Some(path) => {
            let tx = tx.clone();
            tokio::spawn(async move {
                let _ = tx.send(Event::StickerThumb { id, path }).await;
            });
            return;
        }
        None => {
            let mut known = known();
            let Some(raw) = known.documents.get(&id).cloned() else { return };
            if !known.loading.insert(id) {
                return;
            }
            raw
        }
    };
    let (client, tx, gate) = (client.clone(), tx.clone(), previews.gate.clone());
    tokio::spawn(async move {
        if let Ok(_permit) = gate.acquire().await {
            if let Some(path) = download_thumb(&client, raw, &base).await {
                let _ = tx.send(Event::StickerThumb { id, path }).await;
            }
        }
        known().loading.remove(&id);
    });
}

/// Неподвижная картинка анимированного стикера в переписке. Нужна, если в Windows нет
/// декодера VP9, файл не разобрался или на экране больше стикеров, чем проигрывается разом.
pub(super) fn still(previews: &Previews, client: &Client, tx: &Tx, chat: i64, id: i32, raw: tl::types::Document) {
    let base = previews.dir.join(format!("{chat}_{id}_still"));
    let cached = ["webp", "jpg", "png"].into_iter().map(|e| base.with_extension(e)).find(|p| p.exists());
    let (client, tx, gate) = (client.clone(), tx.clone(), previews.gate.clone());
    tokio::spawn(async move {
        let path = match cached {
            Some(path) => path,
            None => {
                let Ok(_permit) = gate.acquire().await else { return };
                let Some(path) = download_thumb(&client, raw, &base).await else { return };
                path
            }
        };
        let _ = tx.send(Event::StillReady { chat, id, path }).await;
    });
}

async fn download_thumb(client: &Client, raw: tl::types::Document, base: &Path) -> Option<PathBuf> {
    use grammers_client::media::PhotoSize as S;
    let still = raw.mime_type == "image/webp" && raw.size < 1 << 20;
    let document = document(raw);
    let size = document
        .thumbs()
        .into_iter()
        .filter(|s| matches!(s, S::Size(_) | S::Progressive(_) | S::Cached(_)))
        .max_by_key(|s| s.size());
    let part = base.with_extension("part");
    match size {
        Some(size) => super::save_sealed(client, &size, &part).await.ok()?,
        // Без миниатюры обычный стикер показывается собой, а анимированный — своим эмодзи.
        None if still => super::save_sealed(client, &document, &part).await.ok()?,
        None => return None,
    }
    let path = picture_kind(&part).map(|ext| base.with_extension(ext));
    match path {
        Some(path) => std::fs::rename(&part, &path).ok().map(|_| path),
        None => {
            let _ = std::fs::remove_file(&part);
            None
        }
    }
}

/// Расширение для картинки, которую можно отдать окну: размер проверяется до разбора.
fn picture_kind(path: &Path) -> Option<&'static str> {
    let file = crate::vault::read(path).ok()?;
    if file.starts_with(b"RIFF") {
        return crate::sticker_check::webp(&file).is_ok().then_some("webp");
    }
    let reader = image::ImageReader::new(std::io::Cursor::new(&file)).with_guessed_format().ok()?;
    let ext = match reader.format()? {
        image::ImageFormat::Jpeg => "jpg",
        image::ImageFormat::Png => "png",
        _ => return None,
    };
    let (w, h) = reader.into_dimensions().ok()?;
    let side = crate::sticker_check::MAX_SIDE;
    (w <= side && h <= side).then_some(ext)
}

async fn send(
    client: &Client,
    tx: &Tx,
    peer: PeerRef,
    chat: i64,
    id: i64,
    reply_to: Option<i32>,
) -> anyhow::Result<()> {
    let message = || -> anyhow::Result<InputMessage> {
        let known = known();
        let d = known.documents.get(&id).context(tr("стикер не найден", "sticker not found"))?;
        let media = tl::types::InputMediaDocument {
            spoiler: false,
            id: tl::types::InputDocument { id: d.id, access_hash: d.access_hash, file_reference: d.file_reference.clone() }.into(),
            video_cover: None,
            video_timestamp: None,
            ttl_seconds: None,
            query: None,
        };
        Ok(InputMessage::new().media(tl::enums::InputMedia::Document(media)).reply_to(reply_to))
    };
    let sent = match client.send_message(peer, message()?).await {
        Err(e) if e.to_string().contains("FILE_REFERENCE") => {
            refresh(client, id).await?;
            client.send_message(peer, message()?).await?
        }
        sent => sent?,
    };
    if let Some(p) = previews() {
        p.want(client, tx, chat, &sent);
    }
    let _ = tx.send(Event::New(to_msg(&sent))).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    // Не `*`: вместе с ним мог бы прийти чужой макрос `test`.
    use super::picture_kind;

    #[test]
    fn only_small_pictures_reach_the_window() {
        let path = std::env::temp_dir().join(format!("ciel-test-thumb-{}", std::process::id()));
        let check = |bytes: &[u8]| {
            std::fs::write(&path, bytes).unwrap();
            picture_kind(&path)
        };
        let png = |side: u32| {
            let mut out = std::io::Cursor::new(Vec::new());
            image::RgbImage::new(side, 1).write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        assert_eq!(check(include_bytes!("../../assets/demo-sticker.webp")), Some("webp"));
        assert_eq!(check(&png(100)), Some("png"));
        assert_eq!(check(&png(5000)), None);
        assert_eq!(check(b"GIF89a\x01\x00\x01\x00"), None);
        assert_eq!(check(b"RIFF\0\0\0\0junk"), None);
        assert_eq!(check(b""), None);
        let _ = std::fs::remove_file(&path);
    }
}
