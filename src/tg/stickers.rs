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

use super::{Previews, Tx, previews};
use crate::model::{Cmd, Event, Sticker};

/// Всё, что Telegram прислал о стикерах за этот запуск: без этого их не скачать и не отправить.
#[derive(Default)]
struct Known {
    documents: HashMap<i64, tl::types::Document>,
    /// Ключи доступа наборов.
    sets: HashMap<i64, i64>,
    /// Картинки, которые сейчас качаются или ждут очереди.
    loading: HashSet<i64>,
    /// Очередь картинок для сетки: берём с конца, чтобы первым появлялось то, что на экране сейчас.
    queue: Vec<i64>,
    workers: usize,
    /// Меняется при смене аккаунта: прежние загрузки по нему останавливаются.
    epoch: u64,
}

/// Сколько картинок для сетки качается разом.
const PARALLEL: usize = 12;
/// Картинка мельче этого в сетке выглядит мутной.
const GRID_SIDE: i32 = 160;

pub(super) fn reset() {
    let mut known = known();
    *known = Known { epoch: known.epoch + 1, ..Default::default() };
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
            thumbs(previews, client, tx, ids);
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
    let installed = tl::functions::messages::GetAllStickers { hash: 0 };
    let (faved, recent, all) = tokio::join!(faved(client), recent(client), client.invoke(&installed));
    let (faved, recent, all) = (faved?, recent?, all?);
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

/// Запоминает файл, который предложил бот: по номеру его потом показывают и отправляют.
pub(super) fn learn(d: tl::types::Document) -> i64 {
    let id = d.id;
    known().documents.insert(id, d);
    id
}

pub(super) async fn by_emoji(client: &Client, emoji: &str) -> anyhow::Result<Vec<Sticker>> {
    use tl::enums::messages::Stickers;
    Ok(match client.invoke(&tl::functions::messages::GetStickers { emoticon: emoji.to_string(), hash: 0 }).await? {
        Stickers::Stickers(found) => remember(found.stickers),
        Stickers::NotModified => Vec::new(),
    })
}

pub(super) fn document(raw: tl::types::Document) -> Document {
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

pub(super) fn cached(base: &Path) -> Option<PathBuf> {
    ["webp", "jpg", "png"].into_iter().map(|e| base.with_extension(e)).find(|p| p.exists())
}

/// Маленькие неподвижные картинки стикеров для сетки.
fn thumbs(previews: &'static Previews, client: &Client, tx: &Tx, ids: Vec<i64>) {
    let base = |id: i64| previews.dir.join(format!("sticker_{id}"));
    let (ready, missing): (Vec<_>, Vec<_>) = ids.into_iter().map(|id| (id, cached(&base(id)))).partition(|(_, path)| path.is_some());
    if !ready.is_empty() {
        let tx = tx.clone();
        tokio::spawn(async move {
            for (id, path) in ready {
                let Some(path) = path else { continue };
                let _ = tx.send(Event::StickerThumb { id, path }).await;
            }
        });
    }
    let mut known = known();
    let missing: Vec<i64> = missing.into_iter().map(|(id, _)| id).filter(|id| known.documents.contains_key(id)).collect();
    known.enqueue(&missing);
    let more = known.queue.len().min(PARALLEL.saturating_sub(known.workers));
    known.workers += more;
    let epoch = known.epoch;
    for _ in 0..more {
        let (client, tx) = (client.clone(), tx.clone());
        tokio::spawn(async move {
            while let Some(id) = take(epoch) {
                let path = fetch_thumb(&client, id, &base(id)).await;
                {
                    let mut known = self::known();
                    if known.epoch != epoch {
                        return;
                    }
                    known.loading.remove(&id);
                }
                if let Some(path) = path {
                    let _ = tx.send(Event::StickerThumb { id, path }).await;
                }
            }
        });
    }
}

impl Known {
    /// Новое встаёт в конец очереди, первый в `ids` будет взят первым. То, что уже качается, не повторяем.
    fn enqueue(&mut self, ids: &[i64]) {
        for id in ids.iter().rev() {
            let waiting = self.queue.iter().position(|q| q == id).map(|at| self.queue.remove(at)).is_some();
            if self.loading.insert(*id) || waiting {
                self.queue.push(*id);
            }
        }
    }
}

/// Следующая картинка из очереди. `None`: работы нет или аккаунт сменился.
fn take(epoch: u64) -> Option<i64> {
    let mut known = known();
    if known.epoch != epoch {
        return None;
    }
    let id = known.queue.pop();
    if id.is_none() {
        known.workers -= 1;
    }
    id
}

/// Картинка с повтором: без него один сбой оставлял вместо стикера эмодзи.
async fn fetch_thumb(client: &Client, id: i64, base: &Path) -> Option<PathBuf> {
    for pause in [1, 3, 0] {
        let raw = known().documents.get(&id).cloned()?;
        let used = raw.file_reference.clone();
        match download_thumb(client, raw, base, GRID_SIDE).await {
            Ok(path) => return path,
            Err(e) if e.to_string().contains("FILE_REFERENCE") => {
                // Соседняя загрузка могла уже обновить весь набор.
                let stale = known().documents.get(&id).is_some_and(|d| d.file_reference == used);
                if stale {
                    refresh(client, id).await.ok()?;
                }
            }
            Err(_) => tokio::time::sleep(std::time::Duration::from_secs(pause)).await,
        }
    }
    None
}

/// Неподвижная картинка анимированного стикера в переписке. Нужна, если в Windows нет
/// декодера VP9, файл не разобрался или на экране больше стикеров, чем проигрывается разом.
pub(super) fn still(previews: &Previews, client: &Client, tx: &Tx, chat: i64, id: i32, raw: tl::types::Document) {
    let base = previews.dir.join(format!("{chat}_{id}_still"));
    let cached = cached(&base);
    let (client, tx, gate) = (client.clone(), tx.clone(), previews.small.clone());
    tokio::spawn(async move {
        let path = match cached {
            Some(path) => path,
            None => {
                let Ok(_permit) = gate.acquire().await else { return };
                let Ok(Some(path)) = download_thumb(&client, raw, &base, i32::MAX).await else { return };
                path
            }
        };
        let _ = tx.send(Event::StillReady { chat, id, path }).await;
    });
}

/// Самая маленькая миниатюра со стороной не меньше `side`, а если таких нет — самая крупная.
/// `None` — показать нечего.
async fn download_thumb(client: &Client, raw: tl::types::Document, base: &Path, side: i32) -> anyhow::Result<Option<PathBuf>> {
    use grammers_client::media::PhotoSize as S;
    let (still, whole) = (raw.mime_type == "image/webp" && raw.size < 1 << 20, raw.size as usize);
    let document = document(raw);
    let mut sizes: Vec<_> = document
        .thumbs()
        .into_iter()
        .filter_map(|s| {
            let longest = match &s {
                S::Size(s) => s.width.max(s.height),
                S::Progressive(s) => s.width.max(s.height),
                S::Cached(s) => s.width.max(s.height),
                _ => return None,
            };
            Some((longest, s))
        })
        .collect();
    sizes.sort_by_key(|(longest, _)| *longest);
    let at = fitting(&sizes.iter().map(|(longest, _)| *longest).collect::<Vec<_>>(), side);
    let part = base.with_extension("part");
    match at.map(|at| &sizes[at].1) {
        Some(size) => super::save_small(client, size, size.size(), &part).await?,
        // Без миниатюры обычный стикер показывается собой, а анимированный — своим эмодзи.
        None if still => super::save_small(client, &document, whole, &part).await?,
        None => return Ok(None),
    }
    let path = picture_kind(&part).map(|ext| base.with_extension(ext));
    Ok(match path {
        Some(path) => std::fs::rename(&part, &path).ok().map(|_| path),
        None => {
            let _ = std::fs::remove_file(&part);
            None
        }
    })
}

/// Какую из сторон по возрастанию взять: первую не меньше `side`, иначе последнюю.
fn fitting(sides: &[i32], side: i32) -> Option<usize> {
    sides.iter().position(|s| *s >= side).or(sides.len().checked_sub(1))
}

/// Расширение для картинки, которую можно отдать окну: размер проверяется до разбора.
pub(super) fn picture_kind(path: &Path) -> Option<&'static str> {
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
    let way = super::manner::Way::now(client).await?;
    let sent = match client.send_message(peer, way.apply(message()?)).await {
        Err(e) if e.to_string().contains("FILE_REFERENCE") => {
            refresh(client, id).await?;
            client.send_message(peer, way.apply(message()?)).await?
        }
        sent => sent?,
    };
    super::manner::finish(client, tx, chat, &sent, way).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    // Не `*`: вместе с ним мог бы прийти чужой макрос `test`.
    use super::{Known, fitting, picture_kind};

    #[test]
    fn what_is_on_screen_loads_first() {
        let mut known = Known::default();
        known.enqueue(&[1, 2, 3]);
        assert_eq!(known.queue.pop(), Some(1), "начинаем с первого видимого");
        // Прокрутили: новое вперёд, `1` уже качается, `3` снова понадобился.
        known.enqueue(&[1, 7, 3]);
        assert_eq!(known.queue, [2, 3, 7]);
    }

    #[test]
    fn the_smallest_sharp_picture_is_chosen() {
        assert_eq!(fitting(&[100, 320, 512], 160), Some(1));
        assert_eq!(fitting(&[100, 128], 160), Some(1));
        assert_eq!(fitting(&[100, 320], i32::MAX), Some(1));
        assert_eq!(fitting(&[], 160), None);
    }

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
