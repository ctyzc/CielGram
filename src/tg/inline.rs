//! Ответы ботов в поле ввода на стороне Telegram: вопрос, картинки к ответам и отправка.

use std::{
    collections::HashMap,
    hash::{Hash as _, Hasher as _},
};

use anyhow::Context as _;
use grammers_client::{Client, tl};
use grammers_session::types::PeerRef;

use super::{Tx, cards, manner, outbox, previews, stickers};
use crate::{
    inline::{Found, Item, Reply, Request},
    lang::tr,
    model::{Event, Sticker},
};

pub(super) async fn run(client: &Client, tx: &Tx, refs: &HashMap<i64, PeerRef>, request: Request) -> anyhow::Result<()> {
    let reply = match request {
        Request::Ask { chat, bot, query, offset } => {
            let peer = refs.get(&chat).copied();
            // Отказ бота — не ошибка человека: под полем просто ничего не появится.
            let found = ask(client, tx, peer, &bot, &query, &offset).await.ok();
            Reply::Found { chat, bot, query, offset, found }
        }
        Request::Send { chat, reply_to, query_id, id } => {
            let peer = *refs.get(&chat).context(tr("чат не найден", "chat not found"))?;
            return send(client, tx, peer, chat, reply_to, query_id, id).await;
        }
        Request::Gifs { query, offset } => {
            let (list, next) = gifs(client, &query, &offset).await.unwrap_or_default();
            Reply::Gifs { query, offset, list, next }
        }
        Request::Stickers { emoji } => {
            let list = stickers::by_emoji(client, &emoji).await.unwrap_or_default();
            Reply::Stickers { emoji, list }
        }
    };
    let _ = tx.send(Event::Inline(reply)).await;
    Ok(())
}

/// Боты этого запуска. `None` — имя занято не ботом или бот так не умеет.
static BOTS: std::sync::Mutex<Option<HashMap<String, Option<PeerRef>>>> = std::sync::Mutex::new(None);

pub(super) fn reset() {
    if let Ok(mut b) = BOTS.lock() {
        *b = None;
    }
}

async fn bot(client: &Client, name: &str) -> anyhow::Result<PeerRef> {
    let name = name.to_lowercase();
    let known = BOTS.lock().ok().and_then(|b| b.as_ref()?.get(&name).copied());
    let found = match known {
        Some(found) => found,
        None => {
            let peer = client.resolve_username(&name).await?;
            let found = match &peer {
                Some(p @ grammers_client::peer::Peer::User(user)) if matches!(&user.raw, tl::enums::User::User(u) if u.bot_inline_placeholder.is_some()) => p.to_ref().await.ok().flatten(),
                _ => None,
            };
            if let Ok(mut b) = BOTS.lock() {
                b.get_or_insert_default().insert(name, found);
            }
            found
        }
    };
    found.context("not an inline bot")
}

async fn results(client: &Client, bot: PeerRef, peer: Option<PeerRef>, query: &str, offset: &str) -> anyhow::Result<tl::types::messages::BotResults> {
    let request = tl::functions::messages::GetInlineBotResults {
        bot: bot.into(),
        peer: peer.map_or(tl::enums::InputPeer::Empty, Into::into),
        geo_point: None,
        query: query.to_string(),
        offset: offset.to_string(),
    };
    let tl::enums::messages::BotResults::Results(found) = client.invoke(&request).await?;
    Ok(found)
}

async fn ask(client: &Client, tx: &Tx, peer: Option<PeerRef>, name: &str, query: &str, offset: &str) -> anyhow::Result<Found> {
    let answer = results(client, bot(client, name).await?, peer, query, offset).await?;
    let query_id = answer.query_id;
    let mut pictures = Vec::new();
    let items = answer.results.into_iter().map(|r| Item { query_id, ..item(r, &mut pictures) }).collect();
    fetch(client, tx, pictures);
    let switch = answer.switch_pm.map(|tl::enums::InlineBotSwitchPm::Pm(s)| (s.text, s.start_param));
    Ok(Found { gallery: answer.gallery, items, next: answer.next_offset.unwrap_or_default(), switch })
}

/// Картинка, которой нет среди документов: фото или файл с чужого сайта.
enum Picture {
    Photo(tl::types::Photo),
    Web(tl::enums::InputWebFileLocation),
}

fn item(result: tl::enums::BotInlineResult, pictures: &mut Vec<(i64, Picture)>) -> Item {
    match result {
        tl::enums::BotInlineResult::BotInlineMediaResult(r) => {
            let thumb = match (r.document, r.photo) {
                (Some(tl::enums::Document::Document(d)), _) => Some(stickers::learn(d)),
                (_, Some(tl::enums::Photo::Photo(p))) => {
                    let id = p.id;
                    pictures.push((id, Picture::Photo(p)));
                    Some(id)
                }
                _ => None,
            };
            Item { query_id: 0, id: r.id, title: r.title.unwrap_or_default(), note: r.description.unwrap_or_default(), thumb }
        }
        tl::enums::BotInlineResult::Result(r) => {
            let picture = r.content.filter(|c| kind(c).is_some_and(|m| matches!(m, "image/jpeg" | "image/png")));
            let thumb = r.thumb.or(picture).and_then(|web| {
                // Без посредника картинку пришлось бы просить у чужого сайта, а он увидел бы наш адрес.
                let tl::enums::WebDocument::Document(w) = web else { return None };
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                w.url.hash(&mut hasher);
                let id = hasher.finish() as i64;
                pictures.push((id, Picture::Web(tl::types::InputWebFileLocation { url: w.url, access_hash: w.access_hash }.into())));
                Some(id)
            });
            let title = r.title.or(r.url).unwrap_or_default();
            Item { query_id: 0, id: r.id, title, note: r.description.unwrap_or_default(), thumb }
        }
    }
}

fn kind(web: &tl::enums::WebDocument) -> Option<&str> {
    match web {
        tl::enums::WebDocument::Document(w) => Some(&w.mime_type),
        tl::enums::WebDocument::NoProxy(_) => None,
    }
}

/// Картинки к ответам. Приходят по одной, как миниатюры стикеров.
fn fetch(client: &Client, tx: &Tx, pictures: Vec<(i64, Picture)>) {
    static GATE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(6);
    let Some(previews) = previews() else { return };
    for (id, picture) in pictures {
        let (client, tx, base) = (client.clone(), tx.clone(), previews.dir.join(format!("inline_{id:x}")));
        tokio::spawn(async move {
            let path = match stickers::cached(&base) {
                Some(path) => Some(path),
                None => {
                    let Ok(_permit) = GATE.acquire().await else { return };
                    save(&client, picture, &base).await.ok()
                }
            };
            if let Some(path) = path {
                let _ = tx.send(Event::StickerThumb { id, path }).await;
            }
        });
    }
}

async fn save(client: &Client, picture: Picture, base: &std::path::Path) -> anyhow::Result<std::path::PathBuf> {
    let part = base.with_extension("part");
    match picture {
        Picture::Photo(p) => {
            let photo = grammers_client::media::Photo::from_raw(p.into());
            let mut sizes: Vec<_> = photo.thumbs().into_iter().filter(|s| s.size() > 0).collect();
            sizes.sort_by_key(|s| s.size());
            let at = sizes.iter().position(|s| s.size() > 8 << 10).unwrap_or(sizes.len().saturating_sub(1));
            let size = sizes.get(at).context("no sizes")?;
            super::save_small(client, size, size.size(), &part).await?;
        }
        Picture::Web(location) => drop(cards::seal(&part, &cards::web_file(client, location).await?)?),
    }
    let ext = stickers::picture_kind(&part);
    let Some(ext) = ext else {
        let _ = std::fs::remove_file(&part);
        anyhow::bail!("not a picture");
    };
    let path = base.with_extension(ext);
    std::fs::rename(&part, &path)?;
    Ok(path)
}

async fn send(client: &Client, tx: &Tx, peer: PeerRef, chat: i64, reply_to: Option<i32>, query_id: i64, id: String) -> anyhow::Result<()> {
    let way = manner::Way::now(client).await?;
    let random_id = outbox::random_id();
    let request = tl::functions::messages::SendInlineBotResult {
        silent: way.silent,
        background: false,
        clear_draft: false,
        hide_via: false,
        peer: peer.into(),
        reply_to: reply_to.map(super::schedule::answers),
        random_id,
        query_id,
        id,
        schedule_date: way.at,
        send_as: None,
        quick_reply_shortcut: None,
        allow_paid_stars: None,
    };
    let answer = client.invoke(&request).await?;
    if way.at.is_some() {
        manner::waits(tx, chat).await;
        return Ok(());
    }
    let sent: Vec<i32> = outbox::sent_id(&answer, random_id).into_iter().collect();
    for m in client.get_messages_by_id(peer, &sent).await?.into_iter().flatten() {
        manner::finish(client, tx, chat, &m, way).await;
    }
    Ok(())
}

/// Поиск GIF: бота для него назначает сам Telegram.
async fn gifs(client: &Client, query: &str, offset: &str) -> anyhow::Result<(Vec<Sticker>, String)> {
    static NAME: tokio::sync::OnceCell<String> = tokio::sync::OnceCell::const_new();
    let name = NAME
        .get_or_try_init(|| async {
            let tl::enums::Config::Config(config) = client.invoke(&tl::functions::help::GetConfig {}).await?;
            config.gif_search_username.context("no gif bot")
        })
        .await?;
    let answer = results(client, bot(client, name).await?, None, query, offset).await?;
    let list = answer
        .results
        .into_iter()
        .filter_map(|r| match r {
            tl::enums::BotInlineResult::BotInlineMediaResult(r) => match r.document {
                Some(tl::enums::Document::Document(d)) => Some(Sticker { id: stickers::learn(d), emoji: "GIF".into() }),
                _ => None,
            },
            _ => None,
        })
        .collect();
    Ok((list, answer.next_offset.unwrap_or_default()))
}

/// Демо: @gif и @pic отвечают плиткой, @wiki — строками, остальные — не боты.
pub(super) fn demo(request: Request) -> Vec<Event> {
    let reply = match request {
        Request::Ask { chat, bot, query, offset } => {
            let from = offset.parse::<i64>().unwrap_or(0);
            let gallery = matches!(bot.as_str(), "gif" | "pic");
            let items = (from..from + 12).map(|i| Item { query_id: 1, id: i.to_string(), title: tf!("Статья {i}: {query}", "Article {i}: {query}"), note: tr("Короткое описание, которое прислал бот", "A short description sent by the bot").into(), thumb: Some(500 + i) }).collect();
            let found = (gallery || bot == "wiki").then(|| Found { gallery, items, next: if from < 24 { (from + 12).to_string() } else { String::new() }, switch: (!gallery).then(|| (tr("Настроить бота", "Set up the bot").into(), "start".into())) });
            Reply::Found { chat, bot, query, offset, found }
        }
        Request::Gifs { query, offset } => Reply::Gifs { query, offset, list: (520..535).map(|id| Sticker { id, emoji: "GIF".into() }).collect(), next: String::new() },
        Request::Stickers { emoji } => {
            let list = (540..552).map(|id| Sticker { id, emoji: emoji.clone() }).collect();
            Reply::Stickers { emoji, list }
        }
        Request::Send { .. } => return Vec::new(),
    };
    vec![Event::Inline(reply)]
}
