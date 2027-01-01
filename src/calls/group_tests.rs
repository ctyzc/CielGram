//! Правила списка участников и вход настоящей ntgcalls в звонок придуманного сервера.
//! Соединяться там не с чем: проверяется всё до самого соединения и выход.

use super::{Ask, Change, FULL, Fit, Hall, Host, Info, Input, News, Person, Room, Roster, Sound, Voices, broadcast, complete, run, source_of};
use crate::calls::Stage;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

fn person(id: i64) -> Person {
    Person { id, name: format!("n{id}"), source: id as u32, date: id as i32, ..Default::default() }
}

fn versioned(p: Person) -> Person {
    Person { versioned: true, ..p }
}

#[test]
fn the_list_follows_versions() {
    let mut r = Roster::default();
    r.fill(5, vec![person(1), person(2)]);
    assert_eq!(r.apply(5, vec![versioned(person(3))]), Fit::Stale);
    assert_eq!(r.apply(6, vec![versioned(person(3))]), Fit::Applied);
    // Изменение без новой версии: номер остаётся прежним.
    assert_eq!(r.apply(6, vec![Person { muted: true, ..person(2) }]), Fit::Applied);
    assert_eq!(r.apply(9, vec![versioned(person(4))]), Fit::Gap);
    assert_eq!(r.apply(7, vec![versioned(Person { left: true, ..person(1) })]), Fit::Applied);
    assert_eq!(r.people.keys().copied().collect::<Vec<_>>(), [2, 3]);
    assert!(r.people[&2].muted);
}

#[test]
fn a_short_update_does_not_lose_what_was_known() {
    let mut r = Roster::default();
    r.fill(1, vec![Person { volume: Some(5000), silenced: true, active: 9, ..person(1) }]);
    r.apply(1, vec![Person { name: String::new(), min: true, ..person(1) }]);
    let p = &r.people[&1];
    assert_eq!((p.name.as_str(), p.volume, p.silenced, p.active), ("n1", Some(5000), true, 9));
    // Полное описание громкость меняет.
    r.apply(1, vec![person(1)]);
    assert_eq!((r.people[&1].volume, r.people[&1].silenced), (None, false));
}

#[test]
fn raised_hands_and_recent_speakers_come_first() {
    let mut r = Roster::default();
    r.fill(1, vec![person(1), Person { hand: true, ..person(2) }, Person { active: 50, ..person(3) }, Person { me: true, ..person(4) }]);
    assert_eq!(r.order().iter().map(|p| p.id).collect::<Vec<_>>(), [4, 2, 3, 1]);
}

#[test]
fn voices_are_mixed_with_their_volume() {
    let pcm = |v: i16| v.to_le_bytes().repeat(4);
    let mut v = Voices::default();
    v.gains.insert(2, 0.5);
    v.gains.insert(3, 0.);
    let now = Instant::now();
    let (one, two, three) = (pcm(10_000), pcm(20_000), pcm(9000));
    let mixed = v.mix([(1, one.as_slice()), (2, &two), (3, &three)].into_iter(), now);
    assert_eq!(mixed, pcm(20_000));
    assert!(v.talks(1, now) && v.talks(3, now) && !v.talks(4, now));
    assert!(!v.talks(1, now + Duration::from_secs(2)));
    // Громкое не заворачивается в шум, тихое не считается речью.
    let (loud, quiet) = (pcm(30_000), pcm(100));
    assert_eq!(v.mix([(1, loud.as_slice()), (5, &loud)].into_iter(), now), pcm(i16::MAX));
    v.mix([(6, quiet.as_slice())].into_iter(), now);
    assert!(!v.talks(6, now));
}

#[test]
fn the_answer_tells_a_call_from_a_broadcast() {
    assert!(broadcast(r#"{"stream":true}"#) && broadcast(r#"{"rtmp":true}"#));
    assert!(!broadcast(ANSWER) && !broadcast("nonsense"));
    assert!(complete(ANSWER) && !complete("nonsense"));
    assert!(!complete(&ANSWER.replace("VP8", "").replace(r#""video":{"#, r#""other":{"#)));
    // Сервер зовёт поток знаковым числом.
    assert_eq!(source_of(r#"{"ssrc":-1}"#), Some(u32::MAX));
}

/// Похоже на настоящий ответ, но по этому адресу никого нет.
const ANSWER: &str = r#"{"transport":{"ufrag":"abcd","pwd":"0123456789abcdef01234567","fingerprints":[{"hash":"sha-256","setup":"active","fingerprint":"00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF"}],"candidates":[{"id":"1","port":"9","ip":"127.0.0.1","foundation":"1","component":"1","protocol":"udp","priority":"2130706431","type":"host","generation":"0","network":"1"}]},"video":{"endpoint":"","server_sources":[],"payload-types":[{"id":100,"name":"VP8","clockrate":90000,"channels":1,"parameters":{},"rtcp-fbs":[]}],"rtp-hdrexts":[]},"audio":{"payload-types":[{"id":111,"name":"opus","clockrate":48000,"channels":2,"parameters":{},"rtcp-fbs":[]}],"rtp-hdrexts":[]}}"#;

const HALL: Hall = Hall { id: 7, access_hash: 8 };

#[derive(Default)]
struct Fake {
    log: Mutex<Vec<String>>,
    joined: Mutex<u32>,
}

impl Fake {
    fn note(&self, s: String) {
        self.log.lock().unwrap().push(s);
    }
}

impl Host for Fake {
    async fn find(&self, chat: i64) -> anyhow::Result<Hall> {
        anyhow::ensure!(chat == -1, "GROUPCALL_INVALID");
        Ok(HALL)
    }
    async fn create(&self, _: i64) -> anyhow::Result<Hall> {
        anyhow::bail!("CHAT_ADMIN_REQUIRED")
    }
    async fn load(&self, _: Hall) -> anyhow::Result<Info> {
        let me = Person { me: true, muted: true, can_unmute: true, source: *self.joined.lock().unwrap(), ..person(100) };
        Ok(Info { title: "t".into(), count: 3, version: 1, manage: false, people: vec![me, person(1), person(2)] })
    }
    async fn join(&self, _: Hall, params: String, muted: bool, camera: bool) -> anyhow::Result<String> {
        *self.joined.lock().unwrap() = source_of(&params).unwrap();
        self.note(format!("join {muted} {camera}"));
        Ok(ANSWER.into())
    }
    async fn leave(&self, hall: Hall, source: u32) -> anyhow::Result<()> {
        assert_eq!((hall, source), (HALL, *self.joined.lock().unwrap()));
        self.note("leave".into());
        Ok(())
    }
    async fn end(&self, _: Hall) -> anyhow::Result<()> {
        anyhow::bail!("CHAT_ADMIN_REQUIRED")
    }
    async fn check(&self, _: Hall, _: u32) -> anyhow::Result<bool> {
        Ok(true)
    }
    async fn edit(&self, _: Hall, who: Option<i64>, change: Change) -> anyhow::Result<Vec<News>> {
        self.note(format!("{who:?} {change:?}"));
        match (who, change) {
            (Some(id), Change::Volume(v)) => Ok(vec![News::People { id: 7, version: 1, people: vec![Person { volume: Some(v), ..person(id) }] }]),
            (None, Change::Muted(false)) => anyhow::bail!("GROUPCALL_FORBIDDEN"),
            _ => Ok(Vec::new()),
        }
    }
}

struct Test {
    host: Arc<Fake>,
    input: mpsc::UnboundedSender<Input>,
    rooms: Arc<Mutex<Vec<Room>>>,
}

impl Test {
    fn new() -> Self {
        let (input, inputs) = mpsc::unbounded_channel();
        let (host, rooms): (Arc<Fake>, Arc<Mutex<Vec<Room>>>) = Default::default();
        let (h, r) = (host.clone(), rooms.clone());
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            rt.block_on(run(h, Sound::Synthetic(Default::default()), inputs, move |room| r.lock().unwrap().push(room)));
        });
        Self { host, input, rooms }
    }

    fn ask(&self, a: Ask) {
        let _ = self.input.send(Input::Ask(a));
    }

    fn wait(&self, what: &str, ok: impl Fn(&Room) -> bool) -> Room {
        let started = Instant::now();
        loop {
            let last = self.rooms.lock().unwrap().last().cloned();
            if let Some(room) = last.clone().filter(&ok) {
                return room;
            }
            assert!(started.elapsed() < Duration::from_secs(60), "waiting for {what}, last: {last:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        let (done, wait) = std::sync::mpsc::channel();
        let _ = self.input.send(Input::Shutdown(done));
        let _ = wait.recv_timeout(Duration::from_secs(60));
    }
}

#[test]
fn joining_shows_people_and_leaving_tells_the_server() {
    let t = Test::new();
    t.ask(Ask::Join { chat: -1 });
    let room = t.wait("the list", |r| r.seats.len() == 3);
    // Входим всегда с выключенным микрофоном и камерой.
    assert!(room.muted && !room.camera && room.can_speak && room.seats[0].me);
    assert_eq!((room.title.as_str(), room.count), ("t", 3));

    t.ask(Ask::Volume { user: 2, volume: 3000 });
    t.wait("the volume", |r| r.seats.iter().any(|s| s.id == 2 && s.volume == 3000));
    // Чужой звонок список не трогает.
    let _ = t.input.send(Input::News(News::Ended { id: 1 }));
    let news = News::People { id: 7, version: 2, people: vec![versioned(Person { left: true, ..person(1) })] };
    let _ = t.input.send(Input::News(news));
    t.wait("one left", |r| r.seats.len() == 2 && r.seats.iter().all(|s| s.id != 1));

    // Микрофон не дали включить: окно не показывает его включённым.
    t.ask(Ask::Mute(false));
    assert!(t.wait("refused", |r| r.trouble.is_some()).muted);

    t.ask(Ask::Leave);
    t.wait("the end", |r| matches!(r.stage, Stage::Ended(_)));
    let started = Instant::now();
    while !t.host.log.lock().unwrap().contains(&"leave".to_string()) {
        assert!(started.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(t.host.log.lock().unwrap()[0], "join true false");
    assert!(room.seats.iter().all(|s| s.volume == FULL));
}

#[test]
fn a_finished_or_forbidden_chat_is_explained() {
    let t = Test::new();
    t.ask(Ask::Join { chat: -5 });
    assert_eq!(t.wait("no call", |r| matches!(r.stage, Stage::Ended(_))).stage, Stage::Ended("Голосовой чат уже закончился".into()));
    t.ask(Ask::Create { chat: -5 });
    t.wait("not an admin", |r| r.stage == Stage::Ended("Начать голосовой чат могут только администраторы".into()));
    // Звонок закончили другие.
    t.ask(Ask::Join { chat: -1 });
    t.wait("the list", |r| r.seats.len() == 3);
    let _ = t.input.send(Input::News(News::Ended { id: 7 }));
    t.wait("ended by others", |r| r.stage == Stage::Ended("Голосовой чат закончен".into()));
}
