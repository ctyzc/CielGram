//! Голосовой чат группы: вход, участники, звук и видео.
//!
//! Порядок (https://core.telegram.org/api/group-calls): ntgcalls готовит описание соединения →
//! phone.joinGroupCall → ответ сервера отдаётся обратно в ntgcalls. Дальше раз в несколько секунд
//! спрашиваем, числимся ли мы ещё в звонке: после обрыва сервер молча нас выписывает.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use ntgcalls as ntg;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout};

use super::Stage;
use super::audio::{Audio, Far, Source};
use super::engine::{SERVER, Sound, ask, capture, picture_of, playback};
use super::picture::{self, Face, Faces, Picture};
use crate::camera::{self, Feed};
use crate::lang::tr;

/// Как часто спрашиваем, числимся ли ещё в звонке.
const CHECK: Duration = Duration::from_secs(10);
/// Столько ждём соединения после входа.
const CONNECT: Duration = Duration::from_secs(20);
/// Сколько раз подряд входим заново, прежде чем сдаться.
const TRIES: u32 = 3;
/// Сколько держится отметка «говорит» после последнего громкого куска.
const TALKS: Duration = Duration::from_millis(600);
/// Тише этого — дыхание и шум комнаты.
const LOUD: i32 = 500;
/// Больше видео разом не принимаем: каждое — отдельный декодер.
const VIDEOS: usize = 9;
/// Обычная громкость участника, как её считает Telegram: сотые доли процента.
pub const FULL: i32 = 10_000;

/// Звонок группы на стороне Telegram.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hall {
    pub id: i64,
    pub access_hash: i64,
}

/// Одно видео участника: камера или экран.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Video {
    pub endpoint: String,
    pub groups: Vec<(String, Vec<u32>)>,
    pub paused: bool,
}

/// Участник, как о нём сообщает Telegram.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    pub id: i64,
    /// Пусто — Telegram прислал участника без имени, его надо спросить.
    pub name: String,
    pub me: bool,
    pub left: bool,
    pub muted: bool,
    pub can_unmute: bool,
    pub hand: bool,
    /// Громкость у нас; `None` — обычная.
    pub volume: Option<i32>,
    /// Заглушён только у нас.
    pub silenced: bool,
    /// Номер звукового потока.
    pub source: u32,
    pub date: i32,
    pub active: i32,
    pub video: Option<Video>,
    pub screen: Option<Video>,
    /// Обновление меняет номер версии списка.
    pub versioned: bool,
    /// Урезанный: громкость и «заглушён у нас» в нём не настоящие.
    pub min: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub title: String,
    pub count: i32,
    pub version: i32,
    /// Можно управлять: заглушать других, закончить для всех.
    pub manage: bool,
    pub people: Vec<Person>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Muted(bool),
    Volume(i32),
    Hand(bool),
    Camera(bool),
}

/// Голосовой чат, который идёт в группе, для плашки под шапкой.
#[derive(Clone, Debug, PartialEq)]
pub struct Brief {
    pub title: String,
    pub count: i32,
}

/// Что просит окно.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Узнать, идёт ли в чате голосовой чат. Отвечает сразу слой Telegram, ядру это не нужно.
    Look { chat: i64 },
    /// Войти в идущий голосовой чат этой группы.
    Join { chat: i64 },
    /// Начать новый и войти.
    Create { chat: i64 },
    Leave,
    /// Закончить для всех.
    End,
    Mute(bool),
    Hand(bool),
    Camera(bool),
    Devices,
    /// Заглушить другого: для всех, если управляем звонком, иначе только у себя.
    Silence { user: i64, on: bool },
    Volume { user: i64, volume: i32 },
}

/// Что пришло от Telegram.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Info { hall: Hall, title: String, count: i32 },
    Ended { id: i64 },
    People { id: i64, version: i32, people: Vec<Person> },
}

/// Запросы к Telegram.
pub trait Host: Send + Sync + 'static {
    fn find(&self, chat: i64) -> impl Future<Output = anyhow::Result<Hall>> + Send;
    fn create(&self, chat: i64) -> impl Future<Output = anyhow::Result<Hall>> + Send;
    fn load(&self, hall: Hall) -> impl Future<Output = anyhow::Result<Info>> + Send;
    /// Ответ — описание соединения для ntgcalls.
    fn join(&self, hall: Hall, params: String, muted: bool, camera: bool) -> impl Future<Output = anyhow::Result<String>> + Send;
    fn leave(&self, hall: Hall, source: u32) -> impl Future<Output = anyhow::Result<()>> + Send;
    fn end(&self, hall: Hall) -> impl Future<Output = anyhow::Result<()>> + Send;
    /// Числится ли в звонке этот наш поток.
    fn check(&self, hall: Hall, source: u32) -> impl Future<Output = anyhow::Result<bool>> + Send;
    /// `who` — `None`, если меняем себя. Ответ — новости, пришедшие с ним.
    fn edit(&self, hall: Hall, who: Option<i64>, change: Change) -> impl Future<Output = anyhow::Result<Vec<News>>> + Send;
}

pub enum Input {
    Ask(Ask),
    News(News),
    Shutdown(std::sync::mpsc::Sender<()>),
}

/// Участник для окна.
#[derive(Clone, Debug, PartialEq)]
pub struct Seat {
    pub id: i64,
    pub name: String,
    pub me: bool,
    pub muted: bool,
    /// Сам включить микрофон не может.
    pub forced: bool,
    pub hand: bool,
    pub speaking: bool,
    pub silenced: bool,
    pub volume: i32,
}

/// Одно видео для окна: чьё, экран ли это и под каким именем лежат кадры.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub user: i64,
    pub screen: bool,
    pub face: Face,
}

/// Голосовой чат для окна. Присылается целиком при каждом изменении.
#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub call: u64,
    pub chat: i64,
    pub title: String,
    pub count: i32,
    pub seats: Vec<Seat>,
    pub stage: Stage,
    pub muted: bool,
    /// Микрофон можно включить самому; иначе можно только поднять руку.
    pub can_speak: bool,
    pub hand: bool,
    pub camera: bool,
    pub manage: bool,
    pub videos: Vec<Screen>,
    pub since: Option<std::time::Instant>,
    pub trouble: Option<String>,
    pub faces: Arc<Faces>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Список участников и его версия.
#[derive(Default)]
struct Roster {
    version: i32,
    people: BTreeMap<i64, Person>,
}

#[derive(Debug, PartialEq)]
enum Fit {
    Applied,
    Stale,
    /// Что-то пропустили: список надо спросить заново.
    Gap,
}

impl Roster {
    fn fill(&mut self, version: i32, people: Vec<Person>) {
        let mut old = std::mem::take(&mut self.people);
        self.version = version;
        self.people = people.into_iter().filter(|p| !p.left).map(|p| (p.id, keep(old.remove(&p.id), p))).collect();
    }

    fn apply(&mut self, version: i32, people: Vec<Person>) -> Fit {
        let next = self.version + i32::from(people.iter().any(|p| p.versioned));
        if version < next {
            return Fit::Stale;
        }
        if version > next {
            return Fit::Gap;
        }
        self.version = version;
        for p in people {
            let old = self.people.remove(&p.id);
            if !p.left {
                self.people.insert(p.id, keep(old, p));
            }
        }
        Fit::Applied
    }

    fn me(&self) -> Option<&Person> {
        self.people.values().find(|p| p.me)
    }

    /// Порядок, как у Telegram: поднявшие руку, говорившие недавно, потом по времени входа.
    fn order(&self) -> Vec<&Person> {
        let mut list: Vec<&Person> = self.people.values().collect();
        list.sort_by_key(|p| (!p.me, !p.hand, std::cmp::Reverse(p.active), std::cmp::Reverse(p.date), p.id));
        list
    }
}

/// Чего нет в новом описании, берётся из прежнего.
fn keep(old: Option<Person>, mut new: Person) -> Person {
    if let Some(old) = old {
        if new.name.is_empty() {
            new.name = old.name;
        }
        if new.min {
            (new.volume, new.silenced, new.me) = (old.volume, old.silenced, new.me || old.me);
        }
        new.active = new.active.max(old.active);
    }
    new
}

/// Кто сейчас звучит и насколько громко каждого играть. Пишет сюда поток библиотеки.
#[derive(Default)]
struct Voices {
    gains: HashMap<u32, f32>,
    heard: HashMap<u32, std::time::Instant>,
}

impl Voices {
    /// Складывает голоса одного мига в общий звук.
    fn mix<'a>(&mut self, parts: impl Iterator<Item = (u32, &'a [u8])>, now: std::time::Instant) -> Vec<u8> {
        let mut sum: Vec<f32> = Vec::new();
        for (source, pcm) in parts {
            let samples = pcm.as_chunks::<2>().0;
            sum.resize(sum.len().max(samples.len()), 0.);
            let gain = self.gains.get(&source).copied().unwrap_or(1.);
            let mut peak = 0;
            for (to, s) in sum.iter_mut().zip(samples) {
                let s = i16::from_le_bytes(*s);
                peak = peak.max(i32::from(s).abs());
                *to += f32::from(s) * gain;
            }
            if peak > LOUD {
                self.heard.insert(source, now);
            }
        }
        sum.iter().flat_map(|s| (s.clamp(-32_768., 32_767.) as i16).to_le_bytes()).collect()
    }

    fn talks(&self, source: u32, now: std::time::Instant) -> bool {
        self.heard.get(&source).is_some_and(|at| now.saturating_duration_since(*at) < TALKS)
    }
}

/// Что сообщают библиотека, звук и камера. `call` отсекает опоздавшее от прошлого звонка.
enum Native {
    Link { call: u64, state: ntg::ConnectionState },
    Mic { call: u64, pcm: Vec<u8> },
    Eye { call: u64, w: u32, h: u32, data: Vec<u8> },
    Blind { call: u64, text: String },
    Trouble { call: u64, text: Option<String> },
}

struct Call {
    room: Room,
    hall: Hall,
    link: ntg::NTgCalls,
    source: u32,
    roster: Roster,
    voices: Arc<Mutex<Voices>>,
    far: Arc<Mutex<Far>>,
    muted: Arc<AtomicBool>,
    audio: Option<Audio>,
    camera: Option<Feed>,
    eyes: Arc<AtomicUsize>,
    /// Какие видео уже принимаем: имя и под каким номером идут кадры.
    taken: HashMap<String, (u32, i64, bool)>,
    connected: bool,
    tries: u32,
    deadline: Option<Instant>,
}

struct Engine<S, E> {
    host: Arc<S>,
    sound: Sound,
    emit: E,
    native: mpsc::UnboundedSender<Native>,
    call: Option<Call>,
    calls: u64,
    stop: watch::Receiver<u64>,
    /// Ещё не дошедшие до Telegram «вышел».
    leaving: JoinSet<()>,
}

/// Номер своего звукового потока из описания, которое готовит ntgcalls.
fn source_of(params: &str) -> Option<u32> {
    let v: serde_json::Value = serde_json::from_str(params).ok()?;
    v.get("ssrc")?.as_i64().map(|n| n as u32)
}

/// Большие трансляции идут не звонком, а кусками файла: их ntgcalls без кодеков FFmpeg не проиграет.
fn broadcast(answer: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(answer).is_ok_and(|v| ["stream", "rtmp"].iter().any(|k| v.get(k).is_some_and(|x| !x.is_null())))
}

/// Названы ли в ответе кодеки. Без них библиотека не отказывает, а роняет всю программу.
fn complete(answer: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(answer) else { return false };
    v["transport"].is_object() && ["audio", "video"].iter().all(|k| v[k]["payload-types"].as_array().is_some_and(|l| !l.is_empty()))
}

/// Ошибка входа понятными словами.
fn explain(e: &anyhow::Error) -> String {
    let text = e.to_string();
    let known = [
        ("GROUPCALL_FORBIDDEN", tr("Голосовой чат уже закончился или закрыт для вас", "The voice chat has ended or is closed to you")),
        ("GROUPCALL_INVALID", tr("Голосовой чат уже закончился", "The voice chat has already ended")),
        ("GROUPCALL_ANONYMOUS_FORBIDDEN", tr("Анонимно войти нельзя", "You cannot join anonymously")),
        ("PARTICIPANTS_TOO_MUCH", tr("В голосовом чате нет свободных мест", "The voice chat is full")),
        ("CHAT_ADMIN_REQUIRED", tr("Начать голосовой чат могут только администраторы", "Only admins can start a voice chat")),
        ("GROUPCALL_ALREADY_STARTED", tr("Голосовой чат уже идёт", "The voice chat is already running")),
    ];
    known.iter().find(|(code, _)| text.contains(code)).map_or_else(|| tf!("Не получилось: {text}", "It did not work: {text}"), |(_, t)| (*t).to_string())
}

/// Ведёт голосовые чаты, пока открыт канал. Живёт в одном потоке с ядром личных звонков.
pub async fn run<S: Host>(host: Arc<S>, sound: Sound, mut outside: mpsc::UnboundedReceiver<Input>, emit: impl Fn(Room)) {
    let (queued, mut inputs) = mpsc::unbounded_channel();
    let (hangups, stop) = watch::channel(0u64);
    tokio::spawn(async move {
        while let Some(input) = outside.recv().await {
            if matches!(input, Input::Ask(Ask::Leave | Ask::End) | Input::Shutdown(_)) {
                hangups.send_modify(|n| *n += 1);
            }
            if queued.send(input).is_err() {
                break;
            }
        }
    });
    let (native, mut from_native) = mpsc::unbounded_channel();
    let mut engine = Engine { host, sound, emit, native, call: None, calls: 0, stop, leaving: JoinSet::new() };
    let mut pulse = tokio::time::interval(Duration::from_millis(200));
    pulse.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut checked = Instant::now();
    loop {
        let deadline = engine.call.as_ref().and_then(|c| c.deadline);
        tokio::select! {
            input = inputs.recv() => {
                engine.stop.borrow_and_update();
                match input {
                    Some(Input::Ask(a)) => engine.asked(a).await,
                    Some(Input::News(n)) => engine.news(n).await,
                    Some(Input::Shutdown(done)) => {
                        engine.close().await;
                        let _ = done.send(());
                        return;
                    }
                    None => return engine.close().await,
                }
            }
            _ = pulse.tick(), if engine.call.is_some() => {
                engine.show();
                if checked.elapsed() > CHECK {
                    checked = Instant::now();
                    engine.check().await;
                }
                while engine.leaving.try_join_next().is_some() {}
            }
            Some(event) = from_native.recv() => engine.native(event).await,
            _ = tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => engine.again(None).await,
        }
    }
}

impl<S: Host, E: Fn(Room)> Engine<S, E> {
    /// Собирает вид для окна и отдаёт его, если что-то изменилось.
    fn show(&mut self) {
        let Some(c) = &mut self.call else { return };
        let now = std::time::Instant::now();
        let voices = lock(&c.voices);
        let me = c.roster.me();
        let seats: Vec<Seat> = c
            .roster
            .order()
            .into_iter()
            .map(|p| Seat {
                id: p.id,
                name: p.name.clone(),
                me: p.me,
                muted: if p.me { c.room.muted } else { p.muted },
                forced: p.muted && !p.can_unmute,
                hand: p.hand,
                speaking: voices.talks(if p.me { 0 } else { p.source }, now),
                silenced: p.silenced,
                volume: p.volume.unwrap_or(FULL),
            })
            .collect();
        drop(voices);
        let mut videos: Vec<Screen> = c.taken.values().map(|(ssrc, user, screen)| Screen { user: *user, screen: *screen, face: Face::Far(i64::from(*ssrc)) }).collect();
        videos.sort_by_key(|v| (!v.screen, v.user));
        let room = Room {
            can_speak: me.is_none_or(|p| !p.muted || p.can_unmute) || c.room.manage,
            hand: me.is_some_and(|p| p.hand),
            count: c.room.count.max(seats.len() as i32),
            seats,
            videos,
            ..c.room.clone()
        };
        if room != c.room {
            c.room = room.clone();
            (self.emit)(room);
        }
    }

    /// Прислать вид, даже если в нём то же самое.
    fn tell(&mut self) {
        if let Some(c) = &self.call {
            (self.emit)(c.room.clone());
        }
        self.show();
    }

    async fn asked(&mut self, a: Ask) {
        match a {
            Ask::Look { .. } => {}
            Ask::Join { chat } => self.enter(chat, false).await,
            Ask::Create { chat } => self.enter(chat, true).await,
            Ask::Leave => self.leave(tr("Вы вышли из голосового чата", "You left the voice chat").into()).await,
            Ask::End => {
                if let Some(hall) = self.call.as_ref().map(|c| c.hall)
                    && let Ok(Ok(())) = timeout(SERVER, self.host.end(hall)).await
                {
                    self.over(tr("Голосовой чат закончен", "The voice chat has ended").into());
                } else {
                    self.leave(tr("Вы вышли, но закончить чат для всех не удалось", "You left, but the chat could not be ended for everyone").into()).await;
                }
            }
            Ask::Mute(on) => self.mute(on).await,
            Ask::Hand(on) => self.edit(None, Change::Hand(on)).await,
            Ask::Camera(on) => {
                self.look(on);
                self.offer_camera().await;
                self.edit(None, Change::Camera(on)).await;
            }
            Ask::Devices => {
                let Some(c) = &mut self.call else { return };
                c.room.trouble = None;
                if c.audio.take().is_some() {
                    self.start_audio();
                }
                if self.call.as_ref().is_some_and(|c| c.camera.is_some()) {
                    self.look(false);
                    self.look(true);
                }
                self.tell();
            }
            Ask::Silence { user, on } => self.edit(Some(user), Change::Muted(on)).await,
            Ask::Volume { user, volume } => self.edit(Some(user), Change::Volume(volume.clamp(1, 2 * FULL))).await,
        }
    }

    async fn enter(&mut self, chat: i64, create: bool) {
        if self.call.is_some() {
            return;
        }
        self.calls += 1;
        let call = self.calls;
        let mut room = Room {
            call,
            chat,
            title: String::new(),
            count: 0,
            seats: Vec::new(),
            stage: Stage::Connecting,
            muted: true,
            can_speak: true,
            hand: false,
            camera: false,
            manage: false,
            videos: Vec::new(),
            since: None,
            trouble: None,
            faces: Default::default(),
        };
        (self.emit)(room.clone());
        let voices: Arc<Mutex<Voices>> = Default::default();
        let far: Arc<Mutex<Far>> = Default::default();
        let link = self.open_link(call, voices.clone(), far.clone(), room.faces.clone());
        let host = self.host.clone();
        let hall = ask(&mut self.stop, async { if create { host.create(chat).await } else { host.find(chat).await } }).await;
        let hall = match hall {
            Ok(hall) => hall,
            Err(e) => {
                room.stage = Stage::Ended(explain(&e));
                return (self.emit)(room);
            }
        };
        self.call = Some(Call {
            room,
            hall,
            link,
            source: 0,
            roster: Roster::default(),
            voices,
            far,
            muted: Arc::new(AtomicBool::new(true)),
            audio: None,
            camera: None,
            eyes: Default::default(),
            taken: HashMap::new(),
            connected: false,
            tries: 0,
            deadline: None,
        });
        if let Err(e) = self.connect(true).await {
            self.failed(e).await;
        }
    }

    fn open_link(&self, call: u64, voices: Arc<Mutex<Voices>>, far: Arc<Mutex<Far>>, faces: Arc<Faces>) -> ntg::NTgCalls {
        let mut link = ntg::NTgCalls::new();
        let to = self.native.clone();
        link.on_connection_change(move |_, info| {
            let _ = to.send(Native::Link { call, state: info.state });
        });
        link.on_frames(move |_, mode, device, frames| {
            if mode != ntg::StreamMode::Playback {
                return;
            }
            match device {
                ntg::StreamDevice::Microphone => {
                    let mixed = lock(&voices).mix(frames.iter().map(|f| (f.ssrc as u32, f.data.as_slice())), std::time::Instant::now());
                    lock(&far).push(&mixed);
                }
                ntg::StreamDevice::Camera | ntg::StreamDevice::Screen => {
                    for f in frames {
                        let face = Face::Far(i64::from(f.ssrc as u32));
                        if !faces.waiting(face)
                            && let Some(p) = picture_of(&f)
                        {
                            faces.put(face, p);
                        }
                    }
                }
                ntg::StreamDevice::Speaker => {}
            }
        });
        link
    }

    /// Входит в звонок: первый раз или заново после обрыва.
    async fn connect(&mut self, first: bool) -> anyhow::Result<()> {
        let Some(c) = &mut self.call else { return Ok(()) };
        let chat = c.room.chat;
        c.connected = false;
        c.taken.clear();
        c.room.stage = Stage::Connecting;
        c.deadline = Some(Instant::now() + CONNECT);
        let params = if first { c.link.create_call(chat).await? } else { c.link.rejoin(chat).await? };
        c.source = source_of(&params).ok_or_else(|| anyhow::anyhow!("no ssrc"))?;
        c.link.set_stream_sources(chat, ntg::StreamMode::Capture, &capture(c.camera.is_some())).await?;
        c.link.set_stream_sources(chat, ntg::StreamMode::Playback, &playback()).await?;
        let (hall, muted, camera) = (c.hall, c.room.muted, c.camera.is_some());
        let host = self.host.clone();
        let answer = ask(&mut self.stop, host.join(hall, params, muted, camera)).await?;
        anyhow::ensure!(!broadcast(&answer), tr("это трансляция для слушателей, CielGram их пока не воспроизводит", "this is a broadcast for listeners, CielGram cannot play those yet"));
        anyhow::ensure!(complete(&answer), tr("сервер прислал непонятный ответ", "the server sent an answer that makes no sense"));
        if let Some(c) = &self.call {
            c.link.connect(chat, &answer, false).await?;
        }
        self.reload().await;
        self.tell();
        Ok(())
    }

    /// Спрашивает заново название и список участников.
    async fn reload(&mut self) {
        let Some(hall) = self.call.as_ref().map(|c| c.hall) else { return };
        let host = self.host.clone();
        let Ok(info) = ask(&mut self.stop, host.load(hall)).await else { return };
        let Some(c) = &mut self.call else { return };
        c.room.title = info.title;
        c.room.count = info.count;
        c.room.manage = info.manage;
        c.roster.fill(info.version, info.people);
        self.settle().await;
    }

    /// Список участников изменился: громкость, видео и свой микрофон приводятся в соответствие.
    async fn settle(&mut self) {
        let Some(c) = &mut self.call else { return };
        lock(&c.voices).gains = c.roster.people.values().filter(|p| !p.me).map(|p| (p.source, if p.silenced { 0. } else { p.volume.unwrap_or(FULL) as f32 / FULL as f32 })).collect();
        // Микрофон выключил администратор.
        if !c.room.muted && c.roster.me().is_some_and(|p| p.muted && !p.can_unmute) {
            c.room.muted = true;
            c.muted.store(true, Ordering::Relaxed);
            let _ = c.link.mute(c.room.chat).await;
        }
        if c.connected {
            let mut wanted: Vec<(&Video, i64, bool)> = Vec::new();
            for p in c.roster.order().into_iter().filter(|p| !p.me) {
                wanted.extend(p.screen.iter().map(|v| (v, p.id, true)).chain(p.video.iter().map(|v| (v, p.id, false))).filter(|(v, ..)| !v.paused));
            }
            wanted.sort_by_key(|(_, _, screen)| !screen);
            wanted.truncate(VIDEOS);
            let gone: Vec<String> = c.taken.keys().filter(|e| !wanted.iter().any(|(v, ..)| v.endpoint == **e)).cloned().collect();
            for endpoint in gone {
                let _ = c.link.remove_incoming_video(c.room.chat, &endpoint).await;
                if let Some((ssrc, ..)) = c.taken.remove(&endpoint) {
                    c.room.faces.take(Face::Far(i64::from(ssrc)));
                }
            }
            for (v, user, screen) in wanted {
                if c.taken.contains_key(&v.endpoint) {
                    continue;
                }
                let groups: Vec<ntg::SsrcGroup> = v.groups.iter().map(|(semantics, ssrcs)| ntg::SsrcGroup { semantics: semantics.clone(), ssrcs: ssrcs.clone() }).collect();
                if let Ok(ssrc) = c.link.add_incoming_video(c.room.chat, user, &v.endpoint, &groups).await
                    && ssrc != 0
                {
                    c.taken.insert(v.endpoint.clone(), (ssrc, user, screen));
                }
            }
        }
        self.show();
    }

    async fn news(&mut self, news: News) {
        let Some(c) = &mut self.call else { return };
        match news {
            News::Info { hall, title, count } if hall.id == c.hall.id => {
                (c.room.title, c.room.count) = (title, count);
                self.tell();
            }
            News::Ended { id } if id == c.hall.id => self.over(tr("Голосовой чат закончен", "The voice chat has ended").into()),
            News::People { id, version, people } if id == c.hall.id => {
                let mine = c.source;
                // Тот же человек вошёл с другого устройства: Telegram оставляет одного.
                if people.iter().any(|p| p.me && !p.left && p.source != mine && p.versioned) && c.connected {
                    return self.over(tr("Вы вошли в этот чат с другого устройства", "You joined this chat from another device").into());
                }
                match c.roster.apply(version, people) {
                    Fit::Stale => {}
                    Fit::Gap => self.reload().await,
                    Fit::Applied if c.roster.people.values().any(|p| p.name.is_empty()) => self.reload().await,
                    Fit::Applied => self.settle().await,
                }
            }
            _ => {}
        }
    }

    async fn mute(&mut self, on: bool) {
        let Some(c) = &mut self.call else { return };
        c.room.muted = on;
        c.muted.store(on, Ordering::Relaxed);
        if c.connected {
            let _ = if on { c.link.mute(c.room.chat).await } else { c.link.unmute(c.room.chat).await };
        }
        self.tell();
        self.edit(None, Change::Muted(on)).await;
    }

    async fn edit(&mut self, who: Option<i64>, change: Change) {
        let Some(hall) = self.call.as_ref().map(|c| c.hall) else { return };
        let host = self.host.clone();
        match ask(&mut self.stop, host.edit(hall, who, change)).await {
            Ok(list) => {
                for news in list {
                    self.news(news).await;
                }
            }
            Err(e) => {
                let Some(c) = &mut self.call else { return };
                c.room.trouble = Some(explain(&e));
                // Включить микрофон не дали: не делаем вид, что нас слышно.
                if who.is_none() && change == Change::Muted(false) {
                    c.room.muted = true;
                    c.muted.store(true, Ordering::Relaxed);
                    let _ = c.link.mute(c.room.chat).await;
                }
                self.tell();
            }
        }
    }

    async fn native(&mut self, event: Native) {
        let number = match &event {
            Native::Link { call, .. } | Native::Mic { call, .. } | Native::Eye { call, .. } | Native::Blind { call, .. } | Native::Trouble { call, .. } => *call,
        };
        let Some(c) = self.call.as_mut().filter(|c| c.room.call == number) else { return };
        match event {
            Native::Link { state, .. } => match state {
                ntg::ConnectionState::Connected => {
                    (c.connected, c.tries, c.deadline) = (true, 0, None);
                    c.room.stage = Stage::Active;
                    c.room.since.get_or_insert_with(std::time::Instant::now);
                    if c.room.muted {
                        let _ = c.link.mute(c.room.chat).await;
                    }
                    if c.audio.is_none() {
                        self.start_audio();
                    }
                    self.settle().await;
                    self.tell();
                }
                ntg::ConnectionState::Connecting => {
                    c.room.stage = Stage::Connecting;
                    c.deadline.get_or_insert_with(|| Instant::now() + CONNECT);
                    self.tell();
                }
                ntg::ConnectionState::Failed | ntg::ConnectionState::Timeout | ntg::ConnectionState::Closed => self.again(None).await,
            },
            Native::Mic { pcm, .. } => {
                if !c.room.muted {
                    // Свой голос отмечаем под нулём: настоящим потоком он нам не приходит.
                    let _ = lock(&c.voices).mix(std::iter::once((0, pcm.as_slice())), std::time::Instant::now());
                }
                if c.connected {
                    let info = ntg::FrameData { absolute_capture_timestamp_ms: 0, rotation: ntg::VideoRotation::VideoRotation0, width: 0, height: 0, codec: ntg::Codec::Pcm, keyframe: false };
                    let _ = c.link.send_external_frame(c.room.chat, ntg::StreamDevice::Microphone, &pcm, &info).await;
                }
            }
            Native::Eye { w, h, data, .. } => {
                c.eyes.fetch_sub(1, Ordering::Relaxed);
                if c.connected && c.camera.is_some() {
                    let info = ntg::FrameData { absolute_capture_timestamp_ms: 0, rotation: ntg::VideoRotation::VideoRotation0, width: w as u16, height: h as u16, codec: ntg::Codec::I420, keyframe: false };
                    let _ = c.link.send_external_frame(c.room.chat, ntg::StreamDevice::Camera, &data, &info).await;
                }
            }
            Native::Blind { text, .. } => {
                c.room.trouble = Some(text);
                self.look(false);
                self.offer_camera().await;
                self.edit(None, Change::Camera(false)).await;
                self.tell();
            }
            Native::Trouble { text, .. } => {
                c.room.trouble = text;
                self.tell();
            }
        }
    }

    fn start_audio(&mut self) {
        let Some(c) = &mut self.call else { return };
        let source = match &self.sound {
            Sound::Devices => Source::Devices { mic: crate::settings::call_mic(), speaker: crate::settings::call_speaker() },
            Sound::Synthetic(heard) => Source::Synthetic(heard.clone()),
        };
        let call = c.room.call;
        let (mic, trouble) = (self.native.clone(), self.native.clone());
        c.audio = Some(Audio::start(
            source,
            c.far.clone(),
            c.muted.clone(),
            move |pcm| {
                let _ = mic.send(Native::Mic { call, pcm });
            },
            move |text| {
                let _ = trouble.send(Native::Trouble { call, text });
            },
        ));
    }

    fn look(&mut self, on: bool) {
        let synthetic = matches!(self.sound, Sound::Synthetic(_));
        let Some(c) = &mut self.call else { return };
        c.room.camera = on;
        if !on {
            c.camera = None;
            c.room.faces.take(Face::Near);
            return;
        }
        if c.camera.is_none() {
            c.room.trouble = None;
            let (call, faces, eyes) = (c.room.call, c.room.faces.clone(), c.eyes.clone());
            let (to, blind) = (self.native.clone(), self.native.clone());
            c.camera = Some(camera::watch(
                synthetic,
                move |w, h, bgra| {
                    if eyes.load(Ordering::Relaxed) < 2 {
                        eyes.fetch_add(1, Ordering::Relaxed);
                        let _ = to.send(Native::Eye { call, w, h, data: picture::to_i420(w, h, &bgra) });
                    }
                    if !faces.waiting(Face::Near) {
                        faces.put(Face::Near, Picture { w, h, data: picture::mirrored(&bgra, w) });
                    }
                },
                move |text| {
                    let _ = blind.send(Native::Blind { call, text });
                },
            ));
        }
    }

    async fn offer_camera(&mut self) {
        let Some(c) = &mut self.call else { return };
        if let Err(e) = c.link.set_stream_sources(c.room.chat, ntg::StreamMode::Capture, &capture(c.camera.is_some())).await {
            c.camera = None;
            c.room.camera = false;
            c.room.trouble = Some(e.to_string());
        }
        self.tell();
    }

    /// Не выписал ли нас сервер.
    async fn check(&mut self) {
        let Some(c) = self.call.as_ref().filter(|c| c.connected) else { return };
        let (hall, source, host) = (c.hall, c.source, self.host.clone());
        match ask(&mut self.stop, host.check(hall, source)).await {
            Ok(true) => {}
            Ok(false) => self.again(None).await,
            Err(e) if e.to_string().contains("GROUPCALL_JOIN_MISSING") => self.again(None).await,
            Err(e) if e.to_string().contains("GROUPCALL_") => self.over(explain(&e)),
            // Нет сети: библиотека сама скажет, когда связь пропадёт совсем.
            Err(_) => {}
        }
    }

    /// Соединение пропало или не вышло: войти ещё раз, но не бесконечно.
    async fn again(&mut self, why: Option<anyhow::Error>) {
        let mut why = why;
        loop {
            let Some(c) = &mut self.call else { return };
            c.tries += 1;
            if c.tries > TRIES {
                let text = why.map_or_else(|| tr("Соединение оборвалось", "The connection was lost").to_string(), |e| explain(&e));
                return self.leave(text).await;
            }
            match self.connect(false).await {
                Ok(()) => return,
                Err(e) if e.is::<super::engine::Cancelled>() || e.to_string().contains("GROUPCALL_") => return self.failed(e).await,
                Err(e) => why = Some(e),
            }
        }
    }

    async fn failed(&mut self, e: anyhow::Error) {
        let text = if e.is::<super::engine::Cancelled>() { tr("Вы вышли из голосового чата", "You left the voice chat").into() } else { explain(&e) };
        self.leave(text).await;
    }

    /// Убирает звонок у себя. Telegram не трогает.
    fn over(&mut self, text: String) {
        let Some(mut c) = self.call.take() else { return };
        (c.audio, c.camera) = (None, None);
        c.room.camera = false;
        c.room.videos.clear();
        c.room.stage = Stage::Ended(text);
        (self.emit)(c.room);
    }

    /// То же и сообщает Telegram, что вышли.
    async fn leave(&mut self, text: String) {
        let Some((hall, source)) = self.call.as_ref().map(|c| (c.hall, c.source)) else { return };
        self.over(text);
        let host = self.host.clone();
        self.leaving.spawn(async move {
            for attempt in 0..5u32 {
                match timeout(SERVER, host.leave(hall, source)).await {
                    Ok(Ok(())) => return,
                    Ok(Err(e)) if e.to_string().contains("GROUPCALL_") => return,
                    _ => tokio::time::sleep(Duration::from_secs(1 << attempt)).await,
                }
            }
        });
    }

    async fn close(&mut self) {
        self.leave(String::new()).await;
        // Программа закрывается: дольше пары секунд не держим, сервер и сам нас выпишет.
        let _ = timeout(Duration::from_secs(2), async { while self.leaving.join_next().await.is_some() {} }).await;
    }
}

#[cfg(test)]
#[path = "group_tests.rs"]
mod tests;
