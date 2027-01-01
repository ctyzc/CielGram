//! Собеседники для демо-режима: настоящий второй участник секретного чата, только живёт он тут же.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use super::{
    Tx,
    background::now_secs,
    secret::{Arrived, Secrets, Server},
};
use crate::secret::{
    crypt::{FileKey, Group},
    talk::{News, Packet, Place, Say, Sent, Talk, Upload},
    wire::{File, Media, Sort},
};

#[derive(Default)]
struct Hidden {
    others: HashMap<i32, Talk>,
    files: HashMap<i64, (Vec<u8>, i32)>,
    asked: HashMap<i32, Vec<u8>>,
}

#[derive(Clone)]
pub(super) struct Demo {
    hidden: Arc<Mutex<Hidden>>,
    to_us: UnboundedSender<Arrived>,
}

const FRIEND: i32 = 1;
const STRANGER: i32 = 2;

impl Demo {
    /// Простое число, которое раздаёт сам Telegram.
    pub(super) fn group() -> Group {
        let p = "C71CAEB9C6B1C9048E6C522F70F13F73980D40238E3E21C14934D037563D930F48198A0AA7C14058229493D22530F4DBFA336F6E0AC925139543AED44CCE7C3720FD51F69458705AC68CD4FE6B6B13ABDC9746512969328454F18FAF8C595F642477FE96BB2A941D5BCD1D4AC8CC49880708FA9B378E3C4F3A9060BEE67CF9A4A4A695811051907E162753B56B0F6B410DBA74D8A84B2A14B3144E0EF1284754FD17ED950D5965B4B9DD46582DB1178D169C6BC465B0D6FF9CA3928FEF5B9AE4E418FC15E83EBEA0F87FA9FF5EED70050DED2849F47BF959D956850CE929851F0D8115F635B105EE2E4E15D04B2454BF6F4FADF034B10403119CD8E3B92FCC5B";
        Group { g: 3, p: grammers_crypto::hex::from_hex(p), version: 1 }
    }

    fn hidden(&self) -> MutexGuard<'_, Hidden> {
        self.hidden.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `furnished`: чат с одним собеседником уже идёт, второй только предлагает.
    pub(super) fn spawn(tx: &Tx, furnished: bool) -> Secrets {
        Self::spawn_in(tx, furnished, None)
    }

    /// `dir` — папка, куда чаты записываются, как у настоящего аккаунта.
    fn spawn_in(tx: &Tx, furnished: bool, dir: Option<&std::path::Path>) -> Secrets {
        let (to_us, from_them) = tokio::sync::mpsc::unbounded_channel();
        let demo = Self { hidden: Default::default(), to_us };
        let (secrets, _) = Secrets::spawn(Server::Demo(demo.clone()), tx.clone(), dir, false);
        tokio::spawn(deliver(secrets.clone(), from_them));
        if furnished {
            demo.furnish(&secrets);
        }
        secrets
    }

    fn furnish(&self, secrets: &Secrets) {
        let now = now_secs();
        let Ok((mut us, half)) = Talk::start(7, "Анна Петрова".into(), Self::group(), &[]) else { return };
        (us.id, us.date) = (FRIEND, now - 600);
        let mut friend = Talk::asked(FRIEND, 1, 1, "Я".into(), half, now - 600);
        let Ok((half, print)) = friend.agree(Self::group(), &[], now - 600) else { return };
        let _ = us.agreed(&half, print, now - 600);
        for (text, at) in [("Ключ у меня совпал", now - 500), ("Дальше пишу только здесь", now - 480)] {
            friend.say(Say { text: text.into(), ..Say::default() }, at);
        }
        friend.set_timer(30, now - 470);
        friend.say(self.photo(), now - 460);
        self.hidden().others.insert(FRIEND, friend);
        secrets.insert(us);
        self.speak(FRIEND, now - 500);
        if let Ok((stranger, half)) = Talk::start(1, String::new(), Self::group(), &[]) {
            self.hidden().others.insert(STRANGER, stranger);
            let _ = self.to_us.send(Arrived::Asked { id: STRANGER, hash: 1, user: 6, half, date: now - 60 });
        }
    }

    fn photo(&self) -> Say {
        let pic = image::RgbImage::from_fn(640, 420, |x, y| image::Rgb([(x / 4) as u8, (y / 2) as u8, 170]));
        let mut body = Vec::new();
        let _ = image::codecs::jpeg::JpegEncoder::new(&mut body).encode_image(&pic);
        let size = body.len() as i64;
        let key = FileKey::fresh();
        key.seal(&mut body);
        let file = self.keep(body, key.print());
        let media = File { sort: Sort::Photo, thumb: Vec::new(), thumb_w: 0, thumb_h: 0, w: 640, h: 420, duration: 0, size, mime: "image/jpeg".into(), name: String::new(), wave: Vec::new(), key };
        Say { media: Some(Media::File(Box::new(media))), file: Some(file), ..Say::default() }
    }

    /// Всё, что собеседник хочет сказать, уходит нам.
    fn speak(&self, id: i32, date: i64) {
        let mut hidden = self.hidden();
        let Hidden { others, files, .. } = &mut *hidden;
        let Some(other) = others.get_mut(&id) else { return };
        while let Some(s) = other.next().cloned() {
            other.sent(s.seq, date, None);
            let file = match s.file {
                Some(Upload::Fresh { id, print, .. }) => Some(Place { id, hash: 0, dc: 2, size: files.get(&id).map_or(0, |f| f.0.len() as i64), print }),
                _ => None,
            };
            let _ = self.to_us.send(Arrived::Packet { id, packet: Packet { data: s.data, date, file } });
        }
    }

    pub(super) fn request(&self, _user: i64, half: Vec<u8>) -> (i32, i64, i64) {
        let mut hidden = self.hidden();
        let id = 100 + hidden.asked.len() as i32;
        hidden.asked.insert(id, half);
        (id, 1, now_secs())
    }

    /// Собеседник соглашается через пару секунд.
    pub(super) fn answer(&self, id: i32) {
        let me = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(3)).await;
            let Some(half) = me.hidden().asked.get(&id).cloned() else { return };
            let mut other = Talk::asked(id, 1, 1, "Я".into(), half, now_secs());
            let Ok((half, print)) = other.agree(Self::group(), &[], now_secs()) else { return };
            me.hidden().others.insert(id, other);
            let _ = me.to_us.send(Arrived::Agreed { id, hash: 1, half, print });
            me.speak(id, now_secs());
        });
    }

    pub(super) fn accept(&self, id: i32, half: &[u8], print: i64) {
        if let Some(other) = self.hidden().others.get_mut(&id) {
            let _ = other.agreed(half, print, now_secs());
            other.say(Say { text: "Спасибо, что приняли чат".into(), ..Say::default() }, now_secs());
        }
        let me = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(1)).await;
            me.speak(id, now_secs());
        });
    }

    pub(super) fn send(&self, id: i32, s: &Sent) -> (i64, Option<Place>) {
        let now = now_secs();
        let mut heard = Vec::new();
        if let Some(other) = self.hidden().others.get_mut(&id) {
            let news = other.receive(Packet { data: s.data.clone(), date: now, file: None }, now).unwrap_or_default();
            heard = news.iter().filter_map(|n| if let News::Added(n) = n { other.find(*n).map(|n| n.text.clone()) } else { None }).filter(|t| !t.is_empty()).collect();
        }
        let me = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(900)).await;
            if !heard.is_empty() {
                let _ = me.to_us.send(Arrived::Read { id, max: now_secs(), at: now_secs() });
                let _ = me.to_us.send(Arrived::Typing { id });
                tokio::time::sleep(Duration::from_millis(1200)).await;
            }
            for text in heard {
                if let Some(other) = me.hidden().others.get_mut(&id) {
                    other.say(Say { text: format!("Прочитал: {text}"), ..Say::default() }, now_secs());
                }
            }
            me.speak(id, now_secs());
        });
        (now, None)
    }

    pub(super) fn keep(&self, data: Vec<u8>, print: i32) -> Upload {
        let mut hidden = self.hidden();
        let id = hidden.files.len() as i64 + 1;
        hidden.files.insert(id, (data, print));
        Upload::Fresh { id, parts: 1, md5: Some(String::new()), print }
    }

    pub(super) fn bytes(&self, id: i64) -> Vec<u8> {
        self.hidden().files.get(&id).map(|f| f.0.clone()).unwrap_or_default()
    }
}

async fn deliver(secrets: Secrets, mut from_them: UnboundedReceiver<Arrived>) {
    while let Some(arrived) = from_them.recv().await {
        secrets.arrive(arrived).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{Event, Msg},
        secret::{Ask, Row, Stage},
    };

    type Events = async_channel::Receiver<Event>;

    /// Ждёт событие, которое подойдёт.
    async fn until<T>(events: &Events, mut fits: impl FnMut(Event) -> Option<T>) -> T {
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                if let Some(found) = fits(events.recv().await.expect("events")) {
                    return found;
                }
            }
        })
        .await
        .expect("no such event")
    }

    async fn stage(events: &Events, wanted: Stage) -> Row {
        until(events, |e| if let Event::Secret(rows) = e { rows.into_iter().find(|r| r.stage == wanted) } else { None }).await
    }

    async fn incoming(events: &Events) -> Msg {
        until(events, |e| if let Event::New(m) = e { Some(m).filter(|m| !m.outgoing) } else { None }).await
    }

    async fn history(secrets: &Secrets, events: &Events, chat: i64) -> Vec<Msg> {
        secrets.take(Ask::Load { chat }).await;
        until(events, |e| if let Event::History { msgs, .. } = e { Some(msgs) } else { None }).await
    }

    fn text(chat: i64, text: &str) -> Ask {
        Ask::Text { chat, text: text.into(), reply: None, plain: false }
    }

    fn files(dir: &std::path::Path) -> usize {
        std::fs::read_dir(dir.join("secret")).map_or(0, |d| d.flatten().filter(|f| !f.file_name().to_string_lossy().ends_with(".bin")).count())
    }

    #[tokio::test]
    async fn a_chat_is_started_used_and_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("cielgram-secret-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (tx, events) = async_channel::unbounded();
        let secrets = Demo::spawn_in(&tx, false, Some(&dir));
        secrets.take(Ask::Start { user: 7 }).await;
        let chat = stage(&events, Stage::Waiting).await.chat.id;
        let row = stage(&events, Stage::Ready).await;
        assert_eq!((row.chat.id, row.user, row.mine, row.picture.len()), (chat, 7, true, 36));

        secrets.take(text(chat, "**привет**")).await;
        let answer = incoming(&events).await;
        assert_eq!((answer.chat_id, answer.text.as_str()), (chat, "Прочитал: привет"));

        let picture = dir.join("picture.jpg");
        image::RgbImage::from_pixel(64, 48, image::Rgb([200, 30, 30])).save(&picture).unwrap();
        secrets.take(Ask::Files { chat, paths: vec![picture], caption: "фото".into(), reply: None }).await;
        assert_eq!(incoming(&events).await.text, "Прочитал: фото");
        let list = history(&secrets, &events, chat).await;
        assert_eq!(list.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["привет", "Прочитал: привет", "фото", "Прочитал: фото"]);
        assert!(list[2].media.is_some() && files(&dir) > 0);

        // На диске ни текста, ни ключей открытыми.
        let saved: Vec<u8> = std::fs::read_dir(dir.join("secret")).unwrap().flatten().flat_map(|f| std::fs::read(f.path()).unwrap()).collect();
        assert!(!saved.windows(12).any(|w| w == "привет".as_bytes()));

        // Другой запуск видит ту же переписку.
        let (tx, events) = async_channel::unbounded();
        let again = Demo::spawn_in(&tx, false, Some(&dir));
        assert_eq!(stage(&events, Stage::Ready).await.chat.id, chat);
        assert_eq!(history(&again, &events, chat).await.len(), 4);

        // Удалённое уходит вместе с файлами, а с чатом пропадает всё.
        again.take(Ask::Delete { chat, ids: vec![list[2].id] }).await;
        until(&events, |e| matches!(e, Event::Deleted { ids, .. } if ids == [list[2].id]).then_some(())).await;
        assert_eq!(files(&dir), 0);
        again.take(Ask::Close { chat, delete: true }).await;
        until(&events, |e| matches!(e, Event::Secret(rows) if rows.is_empty()).then_some(())).await;
        assert_eq!(std::fs::read_dir(dir.join("secret")).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn an_offer_waits_for_a_yes_and_a_read_message_burns() {
        let (tx, events) = async_channel::unbounded();
        let secrets = Demo::spawn(&tx, true);
        let offer = stage(&events, Stage::Asked).await.chat.id;
        secrets.take(Ask::Agree { chat: offer }).await;
        let hello = until(&events, |e| if let Event::New(m) = e { Some(m).filter(|m| m.chat_id == offer) } else { None }).await;
        assert_eq!(hello.text, "Спасибо, что приняли чат");
        secrets.take(Ask::Timer { chat: offer, seconds: 1 }).await;
        secrets.take(text(offer, "исчезнет")).await;
        let mine = until(&events, |e| if let Event::New(m) = e { Some(m).filter(|m| m.text == "исчезнет") } else { None }).await;
        // Собеседник прочитал — через секунду сообщения нет и у нас.
        until(&events, |e| matches!(e, Event::Deleted { ids, .. } if ids.contains(&mine.id)).then_some(())).await;
        assert!(history(&secrets, &events, offer).await.iter().all(|m| m.text != "исчезнет"));
    }
}
