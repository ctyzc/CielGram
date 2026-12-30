//! Голосовые чаты групп на стороне Telegram: запросы `phone.*GroupCall*` и разбор обновлений.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use grammers_client::{Client, tl};
use grammers_session::types::PeerKind;
use tl::enums::{InputPeer, Update as U, Updates};

use super::{Refs, Tx, account, groups, live};
use crate::{
    calls::{
        Stage,
        group::{Ask, Brief, Change, FULL, Hall, Host, Info, News, Person, Room, Screen, Seat, Video},
        picture::{self, Face, Picture},
    },
    camera,
    lang::tr,
    model::Event,
};

/// Сколько участников спрашиваем разом и всего. В окне больше и не пролистать.
const PAGE: i32 = 100;
const MOST: usize = 500;

pub(super) struct Telegram {
    pub(super) client: Client,
    pub(super) refs: Refs,
    pub(super) tx: Tx,
}

/// Голосовые чаты, которые сейчас идут: по ним узнаём, к какому чату относится обновление.
fn halls() -> MutexGuard<'static, HashMap<i64, i64>> {
    static HALLS: std::sync::OnceLock<Mutex<HashMap<i64, i64>>> = std::sync::OnceLock::new();
    HALLS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Имена тех, кого видели в голосовых чатах: в обновлениях приходят одни номера.
fn names() -> MutexGuard<'static, HashMap<i64, String>> {
    static NAMES: std::sync::OnceLock<Mutex<HashMap<i64, String>>> = std::sync::OnceLock::new();
    NAMES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

fn input(hall: Hall) -> tl::enums::InputGroupCall {
    tl::types::InputGroupCall { id: hall.id, access_hash: hall.access_hash }.into()
}

fn hall(call: &tl::enums::InputGroupCall) -> Option<Hall> {
    match call {
        tl::enums::InputGroupCall::Call(c) => Some(Hall { id: c.id, access_hash: c.access_hash }),
        _ => None,
    }
}

fn video(v: tl::enums::GroupCallParticipantVideo) -> Video {
    let tl::enums::GroupCallParticipantVideo::Video(v) = v;
    let groups = v
        .source_groups
        .into_iter()
        .map(|g| {
            let tl::enums::GroupCallParticipantVideoSourceGroup::Group(g) = g;
            // Номера потоков Telegram присылает знаковыми.
            (g.semantics, g.sources.into_iter().map(|s| s as u32).collect())
        })
        .collect();
    Video { endpoint: v.endpoint, groups, paused: v.paused }
}

fn person(p: tl::enums::GroupCallParticipant) -> Person {
    let tl::enums::GroupCallParticipant::Participant(p) = p;
    let id = live::peer_id(&p.peer);
    Person {
        id,
        name: names().get(&id).cloned().unwrap_or_default(),
        me: p.is_self,
        left: p.left,
        muted: p.muted,
        can_unmute: p.can_self_unmute,
        hand: p.raise_hand_rating.is_some(),
        volume: p.volume,
        silenced: p.muted_by_you,
        source: p.source as u32,
        date: p.date,
        active: p.active_date.unwrap_or(0),
        video: p.video.map(video),
        screen: p.presentation.map(video),
        versioned: p.versioned,
        min: p.min,
    }
}

fn learn(users: Vec<tl::enums::User>, chats: Vec<tl::enums::Chat>) {
    names().extend(account::names(users, chats));
}

fn inside(answer: Updates) -> Vec<U> {
    let (updates, users, chats) = match answer {
        Updates::Updates(x) => (x.updates, x.users, x.chats),
        Updates::Combined(x) => (x.updates, x.users, x.chats),
        Updates::UpdateShort(x) => return vec![x.update],
        _ => return Vec::new(),
    };
    learn(users, chats);
    updates
}

/// Обновление Telegram, относящееся к голосовому чату.
pub(super) fn update(u: &U) -> Option<News> {
    match u {
        U::GroupCall(x) if !x.live_story => {
            let news = match &x.call {
                tl::enums::GroupCall::Call(c) => News::Info { hall: Hall { id: c.id, access_hash: c.access_hash }, title: c.title.clone().unwrap_or_default(), count: c.participants_count },
                tl::enums::GroupCall::Discarded(c) => News::Ended { id: c.id },
            };
            Some(news)
        }
        U::GroupCallParticipants(x) => Some(News::People { id: hall(&x.call)?.id, version: x.version, people: x.participants.iter().cloned().map(person).collect() }),
        _ => None,
    }
}

/// То же для плашки в чате: где начался, изменился или закончился голосовой чат.
pub(super) fn event(u: &U) -> Option<Event> {
    let U::GroupCall(x) = u else { return None };
    if x.live_story {
        return None;
    }
    let mut halls = halls();
    let known = |id: i64| halls.iter().find(|(_, hall)| **hall == id).map(|(chat, _)| *chat);
    match &x.call {
        tl::enums::GroupCall::Call(c) => {
            let chat = x.peer.as_ref().map(live::peer_id).or_else(|| known(c.id))?;
            let brief = brief(c)?;
            halls.insert(chat, c.id);
            Some(Event::Hall { chat, hall: Some(brief) })
        }
        tl::enums::GroupCall::Discarded(c) => {
            let chat = known(c.id)?;
            halls.remove(&chat);
            Some(Event::Hall { chat, hall: None })
        }
    }
}

/// Запланированный ещё не идёт: войти в него нельзя.
fn brief(c: &tl::types::GroupCall) -> Option<Brief> {
    c.schedule_date.is_none().then(|| Brief { title: c.title.clone().unwrap_or_default(), count: c.participants_count })
}

impl Telegram {
    fn peer(&self, chat: i64) -> anyhow::Result<grammers_session::types::PeerRef> {
        let peer = self.refs.lock().ok().and_then(|r| r.get(&chat).copied());
        peer.ok_or_else(|| anyhow::anyhow!(tr("чат не найден", "chat not found")))
    }

    async fn details(&self, hall: Hall, limit: i32) -> anyhow::Result<(tl::types::GroupCall, Vec<Person>, String)> {
        let tl::enums::phone::GroupCall::Call(answer) = self.client.invoke(&tl::functions::phone::GetGroupCall { call: input(hall), limit }).await?;
        groups::want_photos(&self.client, &self.tx, &answer.users);
        learn(answer.users, answer.chats);
        let tl::enums::GroupCall::Call(call) = answer.call else { anyhow::bail!("GROUPCALL_INVALID") };
        Ok((call, answer.participants.into_iter().map(person).collect(), answer.participants_next_offset))
    }

    /// Идёт ли в чате голосовой чат.
    pub(super) async fn look(&self, chat: i64) -> anyhow::Result<Option<Brief>> {
        let Ok(hall) = self.find(chat).await else { return Ok(None) };
        let (call, ..) = self.details(hall, 1).await?;
        let brief = brief(&call);
        if brief.is_some() {
            halls().insert(chat, hall.id);
        }
        Ok(brief)
    }
}

impl Host for Telegram {
    async fn find(&self, chat: i64) -> anyhow::Result<Hall> {
        use tl::enums::ChatFull as F;
        let peer = self.peer(chat)?;
        let answer = match peer.id.kind() {
            PeerKind::Channel => self.client.invoke(&tl::functions::channels::GetFullChannel { channel: peer.into() }).await?,
            PeerKind::Chat => self.client.invoke(&tl::functions::messages::GetFullChat { chat_id: peer.id.bare_id().unwrap_or_default() }).await?,
            PeerKind::User => anyhow::bail!("GROUPCALL_INVALID"),
        };
        let tl::enums::messages::ChatFull::Full(full) = answer;
        let call = match &full.full_chat {
            F::Full(f) => f.call.as_ref(),
            F::ChannelFull(f) => f.call.as_ref(),
            _ => None,
        };
        call.and_then(hall).ok_or_else(|| anyhow::anyhow!("GROUPCALL_INVALID"))
    }

    async fn create(&self, chat: i64) -> anyhow::Result<Hall> {
        let ask = tl::functions::phone::CreateGroupCall { rtmp_stream: false, peer: self.peer(chat)?.into(), random_id: super::outbox::random_id() as i32, title: None, schedule_date: None };
        for u in inside(self.client.invoke(&ask).await?) {
            if let U::GroupCall(x) = &u
                && let tl::enums::GroupCall::Call(c) = &x.call
            {
                halls().insert(chat, c.id);
                return Ok(Hall { id: c.id, access_hash: c.access_hash });
            }
        }
        // Обновление могло прийти отдельно от ответа.
        self.find(chat).await
    }

    async fn load(&self, hall: Hall) -> anyhow::Result<Info> {
        let (call, mut people, mut offset) = self.details(hall, PAGE).await?;
        let mut version = call.version;
        while !offset.is_empty() && people.len() < MOST {
            let ask = tl::functions::phone::GetGroupParticipants { call: input(hall), ids: Vec::new(), sources: Vec::new(), offset, limit: PAGE };
            let tl::enums::phone::GroupParticipants::Participants(more) = self.client.invoke(&ask).await?;
            if more.participants.is_empty() {
                break;
            }
            groups::want_photos(&self.client, &self.tx, &more.users);
            learn(more.users, more.chats);
            people.extend(more.participants.into_iter().map(person));
            (offset, version) = (more.next_offset, more.version);
        }
        for p in &mut people {
            // Имя уже выучено из этого же ответа; нет и там — больше спрашивать не у кого.
            p.name = names().get(&p.id).cloned().filter(|n| !n.is_empty()).unwrap_or_else(|| tr("Неизвестный", "Unknown").to_string());
        }
        Ok(Info { title: call.title.unwrap_or_default(), count: call.participants_count, version, manage: call.creator || call.can_change_join_muted, people })
    }

    async fn join(&self, hall: Hall, params: String, muted: bool, camera: bool) -> anyhow::Result<String> {
        let ask = tl::functions::phone::JoinGroupCall {
            muted,
            video_stopped: !camera,
            call: input(hall),
            // От своего имени, даже если в группе пишете анонимно: участники увидят вас.
            join_as: InputPeer::PeerSelf,
            invite_hash: None,
            public_key: None,
            block: None,
            params: tl::types::DataJson { data: params }.into(),
        };
        let answer = inside(self.client.invoke(&ask).await?).into_iter().find_map(|u| match u {
            U::GroupCallConnection(x) if !x.presentation => {
                let tl::enums::DataJson::Json(j) = x.params;
                Some(j.data)
            }
            _ => None,
        });
        answer.ok_or_else(|| anyhow::anyhow!("phone.joinGroupCall: no connection"))
    }

    async fn leave(&self, hall: Hall, source: u32) -> anyhow::Result<()> {
        self.client.invoke(&tl::functions::phone::LeaveGroupCall { call: input(hall), source: source as i32 }).await?;
        Ok(())
    }

    async fn end(&self, hall: Hall) -> anyhow::Result<()> {
        self.client.invoke(&tl::functions::phone::DiscardGroupCall { call: input(hall) }).await?;
        Ok(())
    }

    async fn check(&self, hall: Hall, source: u32) -> anyhow::Result<bool> {
        let source = source as i32;
        Ok(self.client.invoke(&tl::functions::phone::CheckGroupCall { call: input(hall), sources: vec![source] }).await?.contains(&source))
    }

    async fn edit(&self, hall: Hall, who: Option<i64>, change: Change) -> anyhow::Result<Vec<News>> {
        let participant = match who {
            None => InputPeer::PeerSelf,
            Some(id) => account::address(id).map(Into::into).ok_or_else(|| anyhow::anyhow!(tr("участник не найден", "participant not found")))?,
        };
        let mut ask = tl::functions::phone::EditGroupCallParticipant {
            call: input(hall),
            participant,
            muted: None,
            volume: None,
            raise_hand: None,
            video_stopped: None,
            video_paused: None,
            presentation_paused: None,
        };
        match change {
            Change::Muted(on) => ask.muted = Some(on),
            Change::Volume(v) => ask.volume = Some(v),
            Change::Hand(on) => ask.raise_hand = Some(on),
            Change::Camera(on) => ask.video_stopped = Some(!on),
        }
        Ok(inside(self.client.invoke(&ask).await?).iter().filter_map(update).collect())
    }
}

/// Голосовой чат демо-режима: в сеть ничего не идёт, говорят и показывают себя придуманные люди.
#[derive(Default)]
pub(super) struct Demo {
    room: Option<Room>,
    calls: u64,
    near: Option<camera::Feed>,
    far: Option<camera::Feed>,
}

impl Demo {
    pub(super) fn look(chat: i64) -> Option<Brief> {
        (chat == 2 && std::env::var_os("CIEL_DEMO_HALL").is_some()).then(|| Brief { title: tr("Планёрка", "Stand-up").into(), count: 5 })
    }

    async fn show(&self, tx: &Tx) {
        if let Some(r) = &self.room {
            let _ = tx.send(Event::Talk(r.clone())).await;
        }
    }

    pub(super) async fn run(&mut self, tx: &Tx, ask: Ask) {
        match ask {
            Ask::Join { chat } | Ask::Create { chat } => {
                self.calls += 1;
                let alone = matches!(ask, Ask::Create { .. });
                let seat = |id: i64, name: &str| Seat { id, name: name.into(), me: false, muted: true, forced: false, hand: false, speaking: false, silenced: false, volume: FULL };
                let mut seats = vec![Seat { me: true, ..seat(900, tr("Вы", "You")) }];
                if !alone {
                    seats.extend([
                        Seat { muted: false, speaking: true, ..seat(1, tr("Анна", "Anna")) },
                        Seat { forced: true, hand: true, ..seat(5, tr("Борис", "Boris")) },
                        Seat { muted: false, volume: 6000, ..seat(7, tr("Вера", "Vera")) },
                        Seat { forced: true, ..seat(9, tr("Глеб", "Gleb")) },
                    ]);
                }
                let face = Face::Far(77);
                let faces: Arc<picture::Faces> = Default::default();
                if !alone {
                    let to = faces.clone();
                    self.far = Some(camera::watch(true, move |w, h, data| to.put(face, Picture { w, h, data }), |_| {}));
                }
                self.room = Some(Room {
                    call: self.calls,
                    chat,
                    title: if alone { String::new() } else { tr("Планёрка", "Stand-up").into() },
                    count: seats.len() as i32,
                    seats,
                    stage: Stage::Active,
                    muted: true,
                    can_speak: true,
                    hand: false,
                    camera: false,
                    manage: true,
                    videos: if alone { Vec::new() } else { vec![Screen { user: 1, screen: false, face }] },
                    since: Some(std::time::Instant::now()),
                    trouble: None,
                    faces,
                });
                let _ = tx.send(Event::Hall { chat, hall: Some(Brief { title: String::new(), count: if alone { 1 } else { 5 } }) }).await;
            }
            Ask::Leave | Ask::End => {
                (self.near, self.far) = (None, None);
                let Some(r) = &mut self.room else { return };
                r.stage = Stage::Ended(if ask == Ask::End { tr("Голосовой чат закончен", "The voice chat has ended") } else { tr("Вы вышли из голосового чата", "You left the voice chat") }.into());
                (r.camera, r.videos) = (false, Vec::new());
                self.show(tx).await;
                let chat = self.room.take().map_or(0, |r| r.chat);
                if ask == Ask::End {
                    let _ = tx.send(Event::Hall { chat, hall: None }).await;
                }
                return;
            }
            Ask::Mute(on) => {
                let Some(r) = &mut self.room else { return };
                r.muted = on;
                (r.seats[0].muted, r.seats[0].speaking) = (on, !on);
            }
            Ask::Hand(on) => {
                let Some(r) = &mut self.room else { return };
                (r.hand, r.seats[0].hand) = (on, on);
            }
            Ask::Camera(on) => {
                let Some(r) = &mut self.room else { return };
                r.camera = on;
                let faces = r.faces.clone();
                self.near = on.then(|| camera::watch(true, move |w, h, data| faces.put(Face::Near, Picture { w, h, data: picture::mirrored(&data, w) }), |_| {}));
            }
            Ask::Silence { user, on } => {
                for s in self.room.iter_mut().flat_map(|r| &mut r.seats).filter(|s| s.id == user) {
                    (s.muted, s.forced, s.speaking, s.hand) = (true, on, false, false);
                }
            }
            Ask::Volume { user, volume } => {
                for s in self.room.iter_mut().flat_map(|r| &mut r.seats).filter(|s| s.id == user) {
                    s.volume = volume;
                }
            }
            Ask::Look { .. } | Ask::Devices => {}
        }
        self.show(tx).await;
    }
}

#[cfg(test)]
mod tests {
    use super::{brief, event, update};
    use crate::{calls::group::News, model::Event};
    use grammers_client::tl;

    fn call(id: i64, schedule_date: Option<i32>) -> tl::types::GroupCall {
        tl::types::GroupCall {
            join_muted: false,
            can_change_join_muted: false,
            join_date_asc: false,
            schedule_start_subscribed: false,
            can_start_video: true,
            record_video_active: false,
            rtmp_stream: false,
            listeners_hidden: false,
            conference: false,
            creator: false,
            messages_enabled: false,
            can_change_messages_enabled: false,
            min: false,
            id,
            access_hash: 2,
            participants_count: 4,
            title: None,
            stream_dc_id: None,
            record_start_date: None,
            schedule_date,
            unmuted_video_count: None,
            unmuted_video_limit: 0,
            version: 1,
            invite_link: None,
            send_paid_messages_stars: None,
            default_send_as: None,
        }
    }

    fn changed(call: tl::enums::GroupCall, chat: Option<i64>) -> tl::enums::Update {
        let peer = chat.map(|chat_id| tl::types::PeerChat { chat_id }.into());
        tl::types::UpdateGroupCall { live_story: false, peer, call }.into()
    }

    #[test]
    fn a_voice_chat_is_tied_to_its_group() {
        let on = changed(call(501, None).into(), Some(33));
        assert!(matches!(event(&on), Some(Event::Hall { chat: -33, hall: Some(b) }) if b.count == 4));
        // Дальше Telegram может прислать обновление уже без группы.
        assert!(matches!(event(&changed(call(501, None).into(), None)), Some(Event::Hall { chat: -33, hall: Some(_) })));
        let over = changed(tl::types::GroupCallDiscarded { id: 501, access_hash: 2, duration: 5 }.into(), None);
        assert_eq!(update(&over), Some(News::Ended { id: 501 }));
        assert!(matches!(event(&over), Some(Event::Hall { chat: -33, hall: None })));
        assert!(event(&over).is_none(), "an unknown call belongs to no chat");
        assert!(brief(&call(1, Some(99))).is_none(), "a scheduled call is not running yet");
    }
}
