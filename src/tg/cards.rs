//! Контакт, место и кубик: разбор, картинка карты и бросок, отправка.

use std::{collections::HashMap, sync::Mutex};

use anyhow::Context as _;
use grammers_client::{Client, message::InputMessage, tl};
use grammers_session::types::PeerRef;

use super::{Previews, Tx, manner, stickers};
use crate::{
    cards::{Card, Place, Reply, Request},
    lang::tr,
    model::Event,
};

/// Размер картинки карты в точках окна; приходит вдвое крупнее, чтобы была чёткой.
pub(super) const MAP: (i32, i32) = (320, 180);

fn place(geo: &tl::enums::GeoPoint) -> Option<Place> {
    let tl::enums::GeoPoint::Point(p) = geo else { return None };
    Some(Place::point(p.lat, p.long))
}

pub(super) fn of(media: &tl::enums::MessageMedia, date: i32) -> Option<Card> {
    use tl::enums::MessageMedia as M;
    Some(match media {
        M::Contact(x) => {
            let name = [x.first_name.trim(), x.last_name.trim()].join(" ").trim().to_string();
            Card::Contact { name, phone: x.phone_number.clone(), user: x.user_id }
        }
        M::Geo(x) => Card::Place { place: place(&x.geo)?, until: 0 },
        M::GeoLive(x) => Card::Place { place: place(&x.geo)?, until: i64::from(date) + i64::from(x.period) },
        M::Venue(x) => Card::Place { place: venue(&x.geo, &x.title, &x.address, &x.provider, &x.venue_id, &x.venue_type)?, until: 0 },
        M::ToDo(x) => Card::Todo(super::todo::of(x)),
        M::Dice(x) => Card::Dice { emoji: x.emoticon.clone(), value: x.value },
        _ => return None,
    })
}

fn venue(geo: &tl::enums::GeoPoint, title: &str, address: &str, provider: &str, id: &str, kind: &str) -> Option<Place> {
    Some(Place { title: title.into(), address: address.into(), provider: provider.into(), venue: id.into(), venue_type: kind.into(), ..place(geo)? })
}

fn geo_of(media: &tl::enums::MessageMedia) -> Option<&tl::types::GeoPoint> {
    use tl::enums::MessageMedia as M;
    let geo = match media {
        M::Geo(x) => &x.geo,
        M::GeoLive(x) => &x.geo,
        M::Venue(x) => &x.geo,
        _ => return None,
    };
    match geo {
        tl::enums::GeoPoint::Point(p) => Some(p),
        _ => None,
    }
}

/// Карта для места и движение кубика: приходят в окно так же, как картинки остальных вложений.
pub(super) fn want(previews: &Previews, client: &Client, tx: &Tx, chat: i64, id: i32, media: &tl::enums::MessageMedia) {
    let base = match (geo_of(media), media) {
        // Точка живой трансляции сдвигается: у каждого положения своя картинка.
        (Some(p), _) => previews.dir.join(format!("{chat}_{id}_map{:x}", (p.lat.to_bits() ^ p.long.to_bits().rotate_left(17)) & 0xffff_ffff)),
        (None, tl::enums::MessageMedia::Dice(_)) => previews.dir.join(format!("{chat}_{id}_dice")),
        _ => return,
    };
    if !previews.asked.lock().is_ok_and(|mut a| a.insert((chat, id))) {
        return;
    }
    let (client, tx, media, asked) = (client.clone(), tx.clone(), media.clone(), previews.asked.clone());
    tokio::spawn(async move {
        let ready = ["png", "jpg", "tgs"].into_iter().map(|e| base.with_extension(e)).find(|p| p.exists());
        let path = match ready {
            Some(path) => Some(path),
            None => match (&media, geo_of(&media)) {
                (_, Some(p)) => map(&client, p, &base).await.ok(),
                (tl::enums::MessageMedia::Dice(x), _) => throw(&client, &x.emoticon, x.value, &base).await.ok(),
                _ => None,
            },
        };
        if let Ok(mut a) = asked.lock() {
            a.remove(&(chat, id));
        }
        if let Some(path) = path {
            let _ = tx.send(Event::MediaReady { chat, id, path }).await;
        }
    });
}

/// Готовую картинку карты рисует Telegram: до сервиса карт адрес пользователя не доходит.
async fn map(client: &Client, p: &tl::types::GeoPoint, base: &std::path::Path) -> anyhow::Result<std::path::PathBuf> {
    static GATE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let _permit = GATE.acquire().await?;
    let location = tl::types::InputWebFileGeoPointLocation {
        geo_point: point(p.lat, p.long),
        access_hash: p.access_hash,
        w: MAP.0,
        h: MAP.1,
        zoom: 15,
        scale: 2,
    };
    let bytes = web_file(client, location.into()).await?;
    let ext = match image::guess_format(&bytes)? {
        image::ImageFormat::Png => "png",
        image::ImageFormat::Jpeg => "jpg",
        _ => anyhow::bail!("not a picture"),
    };
    seal(&base.with_extension(ext), &bytes)
}

/// Файл из интернета, который для нас качает сам Telegram: чужой сайт нашего адреса не видит.
pub(super) async fn web_file(client: &Client, location: tl::enums::InputWebFileLocation) -> anyhow::Result<Vec<u8>> {
    static DC: tokio::sync::OnceCell<i32> = tokio::sync::OnceCell::const_new();
    let dc = *DC
        .get_or_try_init(|| async {
            let tl::enums::Config::Config(config) = client.invoke(&tl::functions::help::GetConfig {}).await?;
            anyhow::Ok(config.webfile_dc_id)
        })
        .await?;
    let request = tl::functions::upload::GetWebFile { location, offset: 0, limit: 1 << 20 };
    let file = match client.invoke_in_dc(dc, &request).await {
        Err(e) if e.is("AUTH_KEY_UNREGISTERED") => {
            let tl::enums::auth::ExportedAuthorization::Authorization(a) = client.invoke(&tl::functions::auth::ExportAuthorization { dc_id: dc }).await?;
            client.invoke_in_dc(dc, &tl::functions::auth::ImportAuthorization { id: a.id, bytes: a.bytes }).await?;
            client.invoke_in_dc(dc, &request).await?
        }
        got => got?,
    };
    let tl::enums::upload::WebFile::File(file) = file;
    Ok(file.bytes)
}

pub(super) fn seal(path: &std::path::Path, bytes: &[u8]) -> anyhow::Result<std::path::PathBuf> {
    use std::io::Write as _;
    let part = path.with_extension("part");
    let mut out = crate::vault::Writer::create(&part)?;
    out.write_all(bytes)?;
    drop(out);
    std::fs::rename(&part, path)?;
    Ok(path.to_path_buf())
}

/// Наборы бросков за этот запуск: у каждого эмодзи свой, по порядку значений.
static THROWS: Mutex<Option<HashMap<String, Vec<tl::types::Document>>>> = Mutex::new(None);

async fn throw(client: &Client, emoji: &str, value: i32, base: &std::path::Path) -> anyhow::Result<std::path::PathBuf> {
    // Автомат собирается из десятка слоёв: его окно рисует само.
    anyhow::ensure!(emoji != "🎰", "drawn by the window");
    let known = || THROWS.lock().ok().and_then(|t| t.as_ref()?.get(emoji).cloned());
    let list = match known() {
        Some(list) => list,
        None => {
            let stickerset = tl::types::InputStickerSetDice { emoticon: emoji.into() }.into();
            let found = client.invoke(&tl::functions::messages::GetStickerSet { stickerset, hash: 0 }).await?;
            let tl::enums::messages::StickerSet::Set(set) = found else { anyhow::bail!("no set") };
            let list = in_order(&set);
            if let Ok(mut t) = THROWS.lock() {
                t.get_or_insert_default().insert(emoji.into(), list.clone());
            }
            list
        }
    };
    let d = usize::try_from(value).ok().and_then(|v| list.get(v)).context("no such value")?.clone();
    anyhow::ensure!(d.mime_type == "application/x-tgsticker" && d.size < 1 << 20, "not an animation");
    let (path, size) = (base.with_extension("tgs"), d.size as usize);
    let part = base.with_extension("part");
    super::save_small(client, &stickers::document(d), size, &part).await?;
    std::fs::rename(&part, &path)?;
    Ok(path)
}

/// Анимации по значениям: номер значения стоит в подписи стикера («1️⃣»), «#» — ещё не упал.
fn in_order(set: &tl::types::messages::StickerSet) -> Vec<tl::types::Document> {
    let documents: HashMap<i64, &tl::types::Document> = set
        .documents
        .iter()
        .filter_map(|d| match d {
            tl::enums::Document::Document(d) => Some((d.id, d)),
            _ => None,
        })
        .collect();
    let mut by_value: Vec<(usize, tl::types::Document)> = set
        .packs
        .iter()
        .filter_map(|tl::enums::StickerPack::Pack(p)| {
            let value = match p.emoticon.chars().next()? {
                '#' => 0,
                c => c.to_digit(10)? as usize,
            };
            Some((value, (*documents.get(p.documents.first()?)?).clone()))
        })
        .collect();
    by_value.sort_by_key(|(v, _)| *v);
    by_value.dedup_by_key(|(v, _)| *v);
    if by_value.iter().enumerate().all(|(i, (v, _))| i == *v) && !by_value.is_empty() {
        return by_value.into_iter().map(|(_, d)| d).collect();
    }
    // Подписи другие — остаётся порядок в наборе.
    set.documents.iter().filter_map(|d| if let tl::enums::Document::Document(d) = d { Some(d.clone()) } else { None }).collect()
}

fn point(lat: f64, long: f64) -> tl::enums::InputGeoPoint {
    tl::types::InputGeoPoint { lat, long, accuracy_radius: None }.into()
}

pub(super) async fn run(client: &Client, tx: &Tx, refs: &HashMap<i64, PeerRef>, request: Request) -> anyhow::Result<()> {
    let (chat, reply_to, media): (_, _, tl::enums::InputMedia) = match request {
        Request::Contact { chat, reply_to, user } => {
            let (first_name, last_name, phone_number) = super::contact::details(client, user).await?;
            (chat, reply_to, tl::types::InputMediaContact { phone_number, first_name, last_name, vcard: String::new() }.into())
        }
        Request::Place { chat, reply_to, place: p } => {
            let geo_point = point(p.lat, p.lon);
            let media = if p.title.is_empty() {
                tl::types::InputMediaGeoPoint { geo_point }.into()
            } else {
                tl::types::InputMediaVenue { geo_point, title: p.title, address: p.address, provider: p.provider, venue_id: p.venue, venue_type: p.venue_type }.into()
            };
            (chat, reply_to, media)
        }
        Request::Dice { chat, reply_to, emoji } => (chat, reply_to, tl::types::InputMediaDice { emoticon: emoji.into() }.into()),
        Request::Nearby { lat, lon, query } => {
            let list = nearby(client, lat, lon, &query).await?;
            let _ = tx.send(Event::Cards(Reply::Nearby { query, list })).await;
            return Ok(());
        }
    };
    let peer = *refs.get(&chat).context(tr("чат не найден", "chat not found"))?;
    let way = manner::Way::now(client).await?;
    let sent = client.send_message(peer, way.apply(InputMessage::new().media(media).reply_to(reply_to))).await?;
    manner::finish(client, tx, chat, &sent, way).await;
    Ok(())
}

/// Заведения рядом: их ищет бот, которого для этого назначил Telegram.
async fn nearby(client: &Client, lat: f64, lon: f64, query: &str) -> anyhow::Result<Vec<Place>> {
    let tl::enums::Config::Config(config) = client.invoke(&tl::functions::help::GetConfig {}).await?;
    let name = config.venue_search_username.context("no venue bot")?;
    let bot = client.resolve_username(&name).await?.context("no venue bot")?;
    let bot = bot.to_ref().await.ok().flatten().context("no venue bot")?;
    let request = tl::functions::messages::GetInlineBotResults {
        bot: bot.into(),
        peer: tl::enums::InputPeer::Empty,
        geo_point: Some(point(lat, lon)),
        query: query.to_string(),
        offset: String::new(),
    };
    let tl::enums::messages::BotResults::Results(found) = client.invoke(&request).await?;
    Ok(found
        .results
        .into_iter()
        .filter_map(|r| {
            let message = match r {
                tl::enums::BotInlineResult::Result(r) => r.send_message,
                tl::enums::BotInlineResult::BotInlineMediaResult(r) => r.send_message,
            };
            let tl::enums::BotInlineMessage::MediaVenue(v) = message else { return None };
            venue(&v.geo, &v.title, &v.address, &v.provider, &v.venue_id, &v.venue_type)
        })
        .collect())
}

// ---- демо ----

/// Карта и бросок для демо: придуманные улицы и вшитая анимация.
pub(super) fn demo_picture(card: &Card) -> Option<std::path::PathBuf> {
    match card {
        Card::Place { .. } => {
            let path = std::env::temp_dir().join("cielgram-rs-demo-map.png");
            if path.exists() {
                return Some(path);
            }
            let (w, h) = (MAP.0 as u32 * 2, MAP.1 as u32 * 2);
            let map = image::RgbImage::from_fn(w, h, |x, y| {
                let (a, b) = ((x + y / 3) % 118, (y + x / 5) % 92);
                let river = (y as f32 - 250. - 40. * (x as f32 / 90.).sin()).abs() < 26.;
                image::Rgb(if river {
                    [152, 196, 224]
                } else if a < 12 || b < 10 {
                    [255, 255, 255]
                } else if (x / 118 + y / 92) % 5 == 0 {
                    [198, 222, 184]
                } else {
                    [234, 230, 222]
                })
            });
            map.save(&path).ok()?;
            Some(path)
        }
        Card::Dice { emoji, .. } if emoji != "🎰" => {
            let (_, from) = crate::sticker::demo().into_iter().find(|(_, p)| p.extension().is_some_and(|e| e == "tgs"))?;
            let to = std::env::temp_dir().join("ciel-demo_dice.tgs");
            std::fs::copy(from, &to).ok()?;
            Some(to)
        }
        _ => None,
    }
}

pub(super) fn demo_nearby(lat: f64, lon: f64, query: &str) -> Vec<Place> {
    [("Кафе «Ciel»", "Кнез Михаилова 12"), ("Библиотека", "Студентски трг 1"), ("Парк", "Калемегдан")]
        .into_iter()
        .zip(1..)
        .filter(|((title, _), _)| title.to_lowercase().contains(&query.to_lowercase()))
        .map(|((title, address), n)| Place { title: title.into(), address: address.into(), ..Place::point(lat + 0.001 * f64::from(n), lon) })
        .collect()
}
