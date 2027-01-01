//! Уведомления, как их хранит Telegram: общие настройки, исключения, реакции и свои звуки.
//! Перед каждой переменой нынешние настройки спрашиваются заново: что не прислать обратно,
//! то сервер сбрасывает, и пропал бы, например, свой звук чата.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};

use anyhow::Context as _;
use grammers_client::{Client, media::Media, tl};
use grammers_session::types::PeerRef;

use super::{Refs, Tx, live};
use crate::{
    alerts::{Change, Exception, From, Own, Reactions, Reply, Request, Ringtone, Whose, explain},
    lang::tr,
    model::Event,
    notify::{Scope, Tone, whole},
};

/// Свои звуки аккаунта: без описания файла их не скачать и не убрать.
static TONES: LazyLock<Mutex<HashMap<i64, tl::types::Document>>> = LazyLock::new(Default::default);

pub(super) fn reset() {
    if let Ok(mut t) = TONES.lock() {
        t.clear();
    }
}

fn folder() -> PathBuf {
    crate::data_dir().join("ringtones")
}

/// Скачанный раньше звук.
pub fn tone_file(id: i64) -> Option<PathBuf> {
    Some(folder().join(id.to_string())).filter(|p| p.is_file())
}

pub(super) async fn run(client: Client, tx: Tx, refs: Refs, request: Request) {
    let refs = refs.lock().map(|r| r.clone()).unwrap_or_default();
    if let Err(e) = handle(&client, &tx, &refs, request).await {
        let _ = tx.send(Event::Alerts(Reply::Failed(explain(&e.to_string())))).await;
    }
}

async fn handle(client: &Client, tx: &Tx, refs: &HashMap<i64, PeerRef>, request: Request) -> anyhow::Result<()> {
    let say = async |reply| {
        let _ = tx.send(Event::Alerts(reply)).await;
    };
    match request {
        Request::Load => {
            live::load_shared(client).await;
            say(Reply::Changed).await;
            // Каждая часть сама по себе: не ответила одна — остальные всё равно видны.
            start(client, tx).await;
            if let Ok(tl::enums::account::Authorizations::Authorizations(all)) = client.invoke(&tl::functions::account::GetAuthorizations {}).await {
                let here = all.authorizations.into_iter().map(|tl::enums::Authorization::Authorization(a)| a).find(|a| a.current);
                if let Some(here) = here {
                    say(Reply::Calls(!here.call_requests_disabled)).await;
                }
            }
            say(Reply::Tones(tones(client).await?)).await;
        }
        Request::Exceptions(scope) => say(Reply::Exceptions(scope, exceptions(client, scope).await?)).await,
        Request::Ask(whose) => {
            let peer = place(refs, whose)?;
            let tl::enums::PeerNotifySettings::Settings(s) = client.invoke(&tl::functions::account::GetNotifySettings { peer }).await?;
            say(Reply::Own(whose, own(&s))).await;
        }
        Request::Set(whose, change) => {
            set(client, tx, refs, whose, change).await?;
            say(Reply::Changed).await;
            if let Whose::Chat(_) = whose {
                for scope in Scope::ALL {
                    if let Ok(list) = exceptions(client, scope).await {
                        say(Reply::Exceptions(scope, list)).await;
                    }
                }
            }
        }
        Request::Forget(scope, chats) => {
            for chat in chats {
                set(client, tx, refs, Whose::Chat(chat), Change::Reset).await?;
            }
            say(Reply::Exceptions(scope, exceptions(client, scope).await?)).await;
        }
        Request::ResetAll => {
            client.invoke(&tl::functions::account::ResetNotifySettings {}).await?;
            live::load_shared(client).await;
            let _ = tx.send(Event::Muted(live::forget_own())).await;
            say(Reply::Changed).await;
            for scope in Scope::ALL {
                say(Reply::Exceptions(scope, exceptions(client, scope).await?)).await;
            }
        }
        Request::Reactions(r) => {
            let settings = write_reactions(&r);
            let now = client.invoke(&tl::functions::account::SetReactionsNotifySettings { settings }).await?;
            say(Reply::Reactions(read_reactions(now))).await;
        }
        Request::SignUp(on) => {
            client.invoke(&tl::functions::account::SetContactSignUpNotification { silent: !on }).await?;
            say(Reply::SignUp(on)).await;
        }
        Request::Calls(on) => {
            // Номер 0 — этот самый сеанс.
            let ask = tl::functions::account::ChangeAuthorizationSettings { confirmed: false, hash: 0, encrypted_requests_disabled: None, call_requests_disabled: Some(!on) };
            client.invoke(&ask).await?;
            say(Reply::Calls(on)).await;
        }
        Request::AddTone(path) => {
            add_tone(client, &path).await?;
            say(Reply::Tones(tones(client).await?)).await;
        }
        Request::RemoveTone(id) => {
            let doc = TONES.lock().ok().and_then(|t| t.get(&id).cloned()).context(tr("звук не найден", "sound not found"))?;
            let input = tl::types::InputDocument { id: doc.id, access_hash: doc.access_hash, file_reference: doc.file_reference };
            client.invoke(&tl::functions::account::SaveRingtone { id: input.into(), unsave: true }).await?;
            let _ = std::fs::remove_file(folder().join(id.to_string()));
            say(Reply::Tones(tones(client).await?)).await;
        }
        Request::FetchTone(id) => {
            let path = fetch_tone(client, id).await?;
            say(Reply::Tone(id, path)).await;
        }
    }
    Ok(())
}

/// Адрес чата: из списка чатов или из ответа об исключениях.
fn address(refs: &HashMap<i64, PeerRef>, chat: i64) -> anyhow::Result<PeerRef> {
    refs.get(&chat).copied().or_else(|| super::account::address(chat)).context(tr("чат не найден", "chat not found"))
}

fn scope_peer(scope: Scope) -> tl::enums::InputNotifyPeer {
    use tl::enums::InputNotifyPeer as P;
    match scope {
        Scope::Users => P::InputNotifyUsers,
        Scope::Groups => P::InputNotifyChats,
        Scope::Channels => P::InputNotifyBroadcasts,
    }
}

fn edit(s: &mut tl::types::InputPeerNotifySettings, change: Change) {
    match change {
        Change::Until(until) => s.mute_until = until,
        Change::Previews(show) => s.show_previews = show,
        Change::Tone(tone) => {
            s.sound = tone.as_ref().map(Tone::raw);
            // Старая пометка «тихо» спорила бы с выбранным звуком.
            s.silent = None;
        }
        Change::Reset => {
            *s = tl::types::InputPeerNotifySettings {
                show_previews: None,
                silent: None,
                mute_until: None,
                sound: None,
                stories_muted: s.stories_muted,
                stories_hide_sender: s.stories_hide_sender,
                stories_sound: s.stories_sound.clone(),
            }
        }
    }
}

fn place(refs: &HashMap<i64, PeerRef>, whose: Whose) -> anyhow::Result<tl::enums::InputNotifyPeer> {
    use tl::enums::InputNotifyPeer as P;
    Ok(match whose {
        Whose::Scope(scope) => scope_peer(scope),
        Whose::Chat(chat) => P::Peer(tl::types::InputNotifyPeer { peer: address(refs, chat)?.into() }),
        Whose::Topic(chat, topic) => tl::types::InputNotifyForumTopic { peer: address(refs, chat)?.into(), top_msg_id: topic }.into(),
    })
}

fn own(s: &tl::types::PeerNotifySettings) -> Own {
    let tone = if s.silent == Some(true) { Some(Tone::None) } else { s.other_sound.as_ref().map(Tone::read) };
    Own { until: s.mute_until.map(live_until), previews: s.show_previews, tone }
}

/// Кончившийся срок — это уже «со звуком».
fn live_until(until: i32) -> i32 {
    if i64::from(until) > crate::days::now() { until } else { 0 }
}

pub(super) async fn set(client: &Client, tx: &Tx, refs: &HashMap<i64, PeerRef>, whose: Whose, change: Change) -> anyhow::Result<()> {
    let peer = place(refs, whose)?;
    let tl::enums::PeerNotifySettings::Settings(now) = client.invoke(&tl::functions::account::GetNotifySettings { peer: peer.clone() }).await?;
    let mut settings = whole(now.clone());
    edit(&mut settings, change);
    client.invoke(&tl::functions::account::UpdateNotifySettings { peer, settings: settings.clone().into() }).await?;
    // То же самое пришлют и другим устройствам, а нам — нет: применяем сами.
    let now = tl::types::PeerNotifySettings { show_previews: settings.show_previews, silent: settings.silent, mute_until: settings.mute_until, other_sound: settings.sound, ..now };
    let event = match whose {
        Whose::Scope(scope) => Event::Muted(live::shared_changed(scope, &now)),
        Whose::Chat(chat) => Event::Muted(vec![(chat, live::own_changed(chat, &now))]),
        Whose::Topic(chat, topic) => Event::TopicSound { chat, topic, quiet: now.mute_until },
    };
    let _ = tx.send(event).await;
    if !matches!(whose, Whose::Scope(_)) {
        let _ = tx.send(Event::Alerts(Reply::Own(whose, own(&now)))).await;
    }
    Ok(())
}

/// То, без чего не решить, сообщать ли о реакциях и новых контактах.
pub(super) async fn start(client: &Client, tx: &Tx) {
    if let Ok(r) = client.invoke(&tl::functions::account::GetReactionsNotifySettings {}).await {
        let _ = tx.send(Event::Alerts(Reply::Reactions(read_reactions(r)))).await;
    }
    if let Ok(silent) = client.invoke(&tl::functions::account::GetContactSignUpNotification {}).await {
        let _ = tx.send(Event::Alerts(Reply::SignUp(!silent))).await;
    }
}

async fn exceptions(client: &Client, scope: Scope) -> anyhow::Result<Vec<Exception>> {
    let ask = tl::functions::account::GetNotifyExceptions { compare_sound: true, compare_stories: false, peer: Some(scope_peer(scope)) };
    let (updates, users, chats) = match client.invoke(&ask).await? {
        tl::enums::Updates::Updates(x) => (x.updates, x.users, x.chats),
        tl::enums::Updates::Combined(x) => (x.updates, x.users, x.chats),
        _ => return Ok(Vec::new()),
    };
    let names: HashMap<i64, String> = super::account::names(users, chats);
    Ok(updates
        .into_iter()
        .filter_map(|u| {
            let tl::enums::Update::NotifySettings(x) = u else { return None };
            let tl::enums::NotifyPeer::Peer(p) = x.peer else { return None };
            let tl::enums::PeerNotifySettings::Settings(s) = x.notify_settings;
            let chat = live::peer_id(&p.peer);
            Some(Exception { chat, name: names.get(&chat).cloned().unwrap_or_default(), own: own(&s) })
        })
        .collect())
}

fn read_from(from: &Option<tl::enums::ReactionNotificationsFrom>) -> From {
    use tl::enums::ReactionNotificationsFrom as F;
    match from {
        None => From::Nobody,
        Some(F::Contacts) => From::Contacts,
        Some(F::All) => From::Everybody,
    }
}

fn write_from(from: From) -> Option<tl::enums::ReactionNotificationsFrom> {
    use tl::enums::ReactionNotificationsFrom as F;
    match from {
        From::Nobody => None,
        From::Contacts => Some(F::Contacts),
        From::Everybody => Some(F::All),
    }
}

fn read_reactions(r: tl::enums::ReactionsNotifySettings) -> Reactions {
    let tl::enums::ReactionsNotifySettings::Settings(r) = r;
    Reactions { messages: read_from(&r.messages_notify_from), stories: read_from(&r.stories_notify_from), votes: read_from(&r.poll_votes_notify_from), tone: Tone::read(&r.sound), previews: r.show_previews }
}

fn write_reactions(r: &Reactions) -> tl::enums::ReactionsNotifySettings {
    tl::types::ReactionsNotifySettings {
        messages_notify_from: write_from(r.messages),
        stories_notify_from: write_from(r.stories),
        poll_votes_notify_from: write_from(r.votes),
        sound: r.tone.raw(),
        show_previews: r.previews,
    }
    .into()
}

async fn tones(client: &Client) -> anyhow::Result<Vec<Ringtone>> {
    let tl::enums::account::SavedRingtones::Ringtones(all) = client.invoke(&tl::functions::account::GetSavedRingtones { hash: 0 }).await? else { return Ok(Vec::new()) };
    let docs: Vec<tl::types::Document> = all.ringtones.into_iter().filter_map(|d| if let tl::enums::Document::Document(d) = d { Some(d) } else { None }).collect();
    let list = docs.iter().map(|d| Ringtone { id: d.id, title: title(d) }).collect();
    if let Ok(mut known) = TONES.lock() {
        *known = docs.into_iter().map(|d| (d.id, d)).collect();
    }
    Ok(list)
}

/// Название звука: из тегов, а без них — имя файла без расширения.
fn title(d: &tl::types::Document) -> String {
    use tl::enums::DocumentAttribute as A;
    let tag = d.attributes.iter().find_map(|a| if let A::Audio(x) = a { x.title.clone().filter(|t| !t.is_empty()) } else { None });
    let file = d.attributes.iter().find_map(|a| if let A::Filename(x) = a { Path::new(&x.file_name).file_stem().map(|s| s.to_string_lossy().into_owned()) } else { None });
    tag.or(file).unwrap_or_else(|| tr("Без названия", "Untitled").into())
}

async fn add_tone(client: &Client, path: &Path) -> anyhow::Result<()> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mime_type = match ext.as_str() {
        "mp3" => "audio/mpeg",
        "ogg" | "oga" | "opus" => "audio/ogg",
        _ => anyhow::bail!(tr("подходит только MP3 или OGG", "only MP3 or OGG will do")),
    };
    // Предел самого Telegram — 300 КБ; большой файл незачем и отправлять.
    anyhow::ensure!(std::fs::metadata(path)?.len() <= 300 * 1024, tr("звук больше 300 КБ", "the sound is larger than 300 KB"));
    let file = client.upload_file(path).await?.raw;
    let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    client.invoke(&tl::functions::account::UploadRingtone { file, file_name, mime_type: mime_type.into() }).await?;
    Ok(())
}

async fn fetch_tone(client: &Client, id: i64) -> anyhow::Result<PathBuf> {
    if let Some(ready) = tone_file(id) {
        return Ok(ready);
    }
    let known = || TONES.lock().ok().and_then(|t| t.get(&id).cloned());
    let doc = match known() {
        Some(doc) => doc,
        None => {
            tones(client).await?;
            known().context(tr("звук не найден", "sound not found"))?
        }
    };
    let media = Media::Document(super::stickers::document(doc));
    let mut bytes = Vec::new();
    let mut parts = client.iter_download(&media);
    while let Some(part) = parts.next().await? {
        bytes.extend_from_slice(&part);
        anyhow::ensure!(bytes.len() <= 4 << 20, "too large");
    }
    std::fs::create_dir_all(folder())?;
    let path = folder().join(id.to_string());
    crate::atomic::write(&path, bytes)?;
    Ok(path)
}

/// Новая чужая реакция на моё сообщение: чат, сообщение, кто и какая.
pub(super) fn reacted(u: &tl::enums::Update) -> Option<(i64, i32, i64, String)> {
    let tl::enums::Update::MessageReactions(x) = u else { return None };
    let tl::enums::MessageReactions::Reactions(r) = &x.reactions;
    let tl::enums::MessagePeerReaction::Reaction(new) = r.recent_reactions.iter().flatten().find(|r| {
        let tl::enums::MessagePeerReaction::Reaction(r) = r;
        r.unread && !r.my
    })?;
    Some((live::peer_id(&x.peer), x.msg_id, live::peer_id(&new.peer_id), super::reactions::name(&new.reaction)?))
}

/// Уведомления в демо: живут до закрытия программы.
pub(super) mod demo {
    use super::*;

    static OWN: LazyLock<Mutex<HashMap<Whose, tl::types::InputPeerNotifySettings>>> = LazyLock::new(Default::default);

    fn blank() -> tl::types::InputPeerNotifySettings {
        tl::types::InputPeerNotifySettings { show_previews: None, silent: None, mute_until: None, sound: None, stories_muted: None, stories_hide_sender: None, stories_sound: None }
    }

    /// То, что сервер ответил бы на запрос этих настроек.
    fn stored(s: &tl::types::InputPeerNotifySettings) -> tl::types::PeerNotifySettings {
        tl::types::PeerNotifySettings {
            show_previews: s.show_previews,
            silent: s.silent,
            mute_until: s.mute_until,
            ios_sound: None,
            android_sound: None,
            other_sound: s.sound.clone(),
            stories_muted: None,
            stories_hide_sender: None,
            stories_ios_sound: None,
            stories_android_sound: None,
            stories_other_sound: None,
        }
    }

    pub async fn run(tx: &Tx, request: Request) {
        let mut out = Vec::new();
        match request {
            Request::Load => {
                let reactions = Reactions { messages: From::Contacts, stories: From::Contacts, votes: From::Everybody, tone: Tone::Default, previews: true };
                out.extend([Reply::Reactions(reactions), Reply::SignUp(true), Reply::Calls(true)]);
                out.push(Reply::Tones(vec![Ringtone { id: 1, title: "Колокольчик".into() }, Ringtone { id: 2, title: "Капля".into() }]));
            }
            Request::Set(whose, change) => {
                let now = match OWN.lock() {
                    Ok(mut own) => {
                        let s = own.entry(whose).or_insert_with(blank);
                        edit(s, change);
                        stored(s)
                    }
                    Err(_) => return,
                };
                let event = match whose {
                    Whose::Scope(scope) => Event::Muted(live::shared_changed(scope, &now)),
                    Whose::Chat(chat) => Event::Muted(vec![(chat, live::own_changed(chat, &now))]),
                    Whose::Topic(chat, topic) => Event::TopicSound { chat, topic, quiet: now.mute_until },
                };
                let _ = tx.send(event).await;
                out.push(match whose {
                    Whose::Scope(_) => Reply::Changed,
                    _ => Reply::Own(whose, own(&now)),
                });
            }
            Request::Ask(whose) => {
                let now = OWN.lock().ok().and_then(|o| o.get(&whose).map(stored)).map(|s| own(&s)).unwrap_or_default();
                out.push(Reply::Own(whose, now));
            }
            Request::Exceptions(scope) => {
                let mut list = vec![Exception { chat: if scope == Scope::Users { 1 } else { 2 }, name: if scope == Scope::Users { "Анна" } else { "Группа" }.into(), own: Own { until: Some(i32::MAX), ..Default::default() } }];
                if scope == Scope::Channels {
                    list.clear();
                }
                out.push(Reply::Exceptions(scope, list));
            }
            Request::Reactions(r) => out.push(Reply::Reactions(r)),
            Request::SignUp(on) => out.push(Reply::SignUp(on)),
            Request::Calls(on) => out.push(Reply::Calls(on)),
            Request::Forget(scope, _) => out.push(Reply::Exceptions(scope, Vec::new())),
            Request::ResetAll => {
                if let Ok(mut own) = OWN.lock() {
                    own.clear();
                }
                out.push(Reply::Changed);
            }
            Request::AddTone(_) | Request::RemoveTone(_) | Request::FetchTone(_) => out.push(Reply::Failed("demo".into())),
        }
        for reply in out {
            let _ = tx.send(Event::Alerts(reply)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> tl::types::InputPeerNotifySettings {
        tl::types::InputPeerNotifySettings {
            show_previews: Some(false),
            silent: Some(true),
            mute_until: Some(5),
            sound: Some(Tone::Ringtone(7).raw()),
            stories_muted: Some(true),
            stories_hide_sender: None,
            stories_sound: None,
        }
    }

    #[test]
    fn a_change_keeps_everything_else() {
        let mut s = full();
        edit(&mut s, Change::Until(Some(0)));
        assert_eq!(s, tl::types::InputPeerNotifySettings { mute_until: Some(0), ..full() });
        edit(&mut s, Change::Tone(Some(Tone::Default)));
        assert!(s.silent.is_none() && s.sound == Some(tl::enums::NotificationSound::Default) && s.show_previews == Some(false));
        edit(&mut s, Change::Reset);
        assert!(s.mute_until.is_none() && s.sound.is_none() && s.show_previews.is_none() && s.stories_muted == Some(true));
    }

    #[test]
    fn reaction_settings_go_there_and_back() {
        let r = Reactions { messages: From::Everybody, stories: From::Nobody, votes: From::Contacts, tone: Tone::Ringtone(4), previews: false };
        assert_eq!(read_reactions(write_reactions(&r)), r);
    }

    #[test]
    fn only_a_new_reaction_of_someone_else_is_news() {
        let user = |id| tl::enums::Peer::User(tl::types::PeerUser { user_id: id });
        let one = |unread, my| tl::types::MessagePeerReaction { big: false, unread, my, peer_id: user(8), date: 0, reaction: tl::types::ReactionEmoji { emoticon: "👍".into() }.into() }.into();
        let update = |recent| -> tl::enums::Update {
            let reactions = tl::types::MessageReactions { min: false, can_see_list: true, reactions_as_tags: false, results: Vec::new(), recent_reactions: Some(recent), top_reactors: None };
            tl::types::UpdateMessageReactions { peer: user(5), msg_id: 3, top_msg_id: None, saved_peer_id: None, reactions: reactions.into() }.into()
        };
        assert_eq!(reacted(&update(vec![one(false, false), one(true, false)])), Some((5, 3, 8, "👍".into())));
        assert_eq!(reacted(&update(vec![one(false, false), one(true, true)])), None);
    }
}
