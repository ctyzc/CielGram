//! Один секретный чат: ключи, счётчики сообщений, очередь отправки и сама переписка.
//!
//! Здесь нет сети: `receive` разбирает пришедшее, `next` отдаёт то, что пора отправить. Счётчики не дают
//! серверу выкинуть, повторить или переставить сообщение: пропуск запрашивается у собеседника заново,
//! а подмена заканчивает чат.

use std::collections::BTreeMap;

use crate::model::Span;

use super::{
    crypt::{Group, Key, random},
    wire::{Action, Body, File, LAYER, Letter, Media, OLDEST, Parcel, Sort},
};

/// Через столько сообщений или секунд стороны договариваются о новом ключе.
const KEY_LETTERS: u32 = 100;
const KEY_AGE: i64 = 7 * 24 * 3600;
/// Больше пропущенных сообщений не ждём и не пересылаем.
const GAP: i32 = 1000;
/// До такого срока вложение закрыто, пока его не откроют.
const CLOSED_FOR: i32 = 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Stage {
    /// Ждём, пока собеседник согласится.
    #[default]
    Waiting,
    /// Собеседник предлагает: решать нам.
    Asked,
    Ready,
    Closed,
}

/// Смена ключа посреди разговора.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
enum Swap {
    #[default]
    Idle,
    Requested { exchange: i64, secret: Vec<u8> },
    Accepted { exchange: i64 },
}

/// Файл на сервере: только что загруженный или уже отправлявшийся.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Upload {
    Fresh { id: i64, parts: i32, md5: Option<String>, print: i32 },
    There { id: i64, hash: i64 },
}

/// Зашифрованное сообщение в очереди. Хранится, пока собеседник не подтвердит: он может попросить ещё раз.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Sent {
    pub seq: i32,
    seen: i32,
    pub random: i64,
    #[serde(with = "hex")]
    pub data: Vec<u8>,
    pub service: bool,
    pub silent: bool,
    pub file: Option<Upload>,
    gone: bool,
}

mod hex {
    pub fn serialize<S: serde::Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&grammers_crypto::hex::to_hex(bytes))
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = <String as serde::Deserialize>::deserialize(d)?;
        grammers_crypto::hex::opt_from_hex(&text).ok_or_else(|| serde::de::Error::custom("not hex"))
    }
}

/// Где лежит зашифрованный файл пришедшего сообщения.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Place {
    pub id: i64,
    pub hash: i64,
    pub dc: i32,
    pub size: i64,
    pub print: i32,
}

/// Пришло с сервера, ещё не разобрано.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Packet {
    #[serde(with = "hex")]
    pub data: Vec<u8>,
    pub date: i64,
    pub file: Option<Place>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Service {
    Timer(i32),
    Screenshot,
}

/// Новое сообщение от нас.
#[derive(Clone, Debug, Default)]
pub struct Say {
    pub text: String,
    pub spans: Vec<Span>,
    pub media: Option<Media>,
    pub file: Option<Upload>,
    pub reply: Option<i32>,
    pub album: Option<i64>,
    pub silent: bool,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Note {
    pub id: i32,
    pub random: i64,
    pub out: bool,
    pub date: i64,
    pub text: String,
    pub spans: Vec<Span>,
    pub media: Option<Media>,
    pub place: Option<Place>,
    pub reply: Option<i32>,
    pub album: Option<i64>,
    pub service: Option<Service>,
    pub ttl: i32,
    /// Когда сообщение исчезнет.
    pub burn: Option<i64>,
    /// Ушло на сервер (у пришедших всегда так).
    pub sent: bool,
    pub failed: bool,
    pub read: bool,
    /// Голосовое прослушали, закрытое вложение открыли.
    pub opened: bool,
    /// Мелкая картинка: на диске она лежит отдельно от переписки.
    #[serde(skip)]
    pub thumb: Vec<u8>,
}

impl Note {
    pub fn file(&self) -> Option<&File> {
        match &self.media {
            Some(Media::File(file)) => Some(file),
            _ => None,
        }
    }

    /// Исчезающее вложение, которое показывают только по щелчку: отсчёт идёт с него.
    pub fn closed(&self) -> bool {
        (1..=CLOSED_FOR).contains(&self.ttl) && self.file().is_some_and(|f| f.sort != Sort::File)
    }

    /// О том, что это открыли, сообщают отдельно.
    fn listens(&self) -> bool {
        self.closed() || self.file().is_some_and(|f| matches!(f.sort, Sort::Voice | Sort::Round))
    }
}

/// Что изменилось в чате.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Added(i32),
    Changed(i32),
    Gone(Vec<i32>),
    /// Собеседник стёр всю переписку.
    Emptied,
    /// Собеседник прочитал мои сообщения до этого.
    Read(i32),
    Typing(bool),
    Stage,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Talk {
    pub id: i32,
    pub hash: i64,
    pub user: i64,
    pub name: String,
    /// Чат начали мы.
    pub creator: bool,
    pub date: i64,
    pub stage: Stage,
    group: Group,
    /// Своё тайное число, пока ключа нет.
    secret: Vec<u8>,
    /// Половина собеседника, пока мы не согласились.
    half: Vec<u8>,
    key: Option<Key>,
    /// Прежний ключ, пока им ещё могут шифровать, или следующий, пока на него не перешли.
    spare: Option<Key>,
    /// `spare` — прежний и больше не нужен, когда собеседник получит сообщение с этим номером.
    forget_at: Option<i32>,
    swap: Swap,
    key_since: i64,
    key_used: u32,
    /// Из чего рисуется картинка ключа.
    pub picture: Vec<u8>,
    layer: i32,
    /// Номер следующего ожидаемого сообщения и следующего своего.
    my_in: i32,
    my_out: i32,
    /// Сколько моих сообщений собеседник получил.
    his_in: i32,
    outbox: Vec<Sent>,
    /// Пришли раньше пропущенных.
    held: BTreeMap<i32, Packet>,
    asked_to: i32,
    /// Пришли раньше согласия.
    pub early: Vec<Packet>,
    pub notes: Vec<Note>,
    last_id: i32,
    /// Срок жизни новых сообщений; 0 — не исчезают.
    pub ttl: i32,
    pub muted: bool,
    pub pinned: bool,
}

/// После этого продолжать чат нельзя: сообщения подменяют или теряют.
#[derive(Debug)]
pub struct Broken(pub &'static str);

impl Talk {
    /// Мы предлагаем чат. Второе — своя половина ключа для собеседника.
    pub fn start(user: i64, name: String, group: Group, salt: &[u8]) -> anyhow::Result<(Self, Vec<u8>)> {
        let (secret, half) = group.half(salt)?;
        Ok((Self { user, name, creator: true, group, secret, layer: OLDEST, ..Self::default() }, half))
    }

    /// Чат предлагают нам.
    pub fn asked(id: i32, hash: i64, user: i64, name: String, half: Vec<u8>, date: i64) -> Self {
        Self { id, hash, user, name, half, date, stage: Stage::Asked, layer: OLDEST, ..Self::default() }
    }

    /// Соглашаемся: своя половина и отпечаток ключа для собеседника.
    pub fn agree(&mut self, group: Group, salt: &[u8], now: i64) -> anyhow::Result<(Vec<u8>, i64)> {
        anyhow::ensure!(self.stage == Stage::Asked, "not asked");
        let (secret, half) = group.half(salt)?;
        let key = group.key(&secret, &self.half)?;
        let print = key.print();
        self.group = group;
        self.ready(key, now);
        Ok((half, print))
    }

    /// Собеседник согласился. Ошибка — ключи не сошлись, такой чат надо закрыть.
    pub fn agreed(&mut self, half: &[u8], print: i64, now: i64) -> anyhow::Result<Vec<News>> {
        anyhow::ensure!(self.stage == Stage::Waiting, "not waiting");
        let key = self.group.key(&self.secret, half)?;
        anyhow::ensure!(key.print() == print, "keys differ");
        self.ready(key, now);
        let mut news = vec![News::Stage];
        for packet in std::mem::take(&mut self.early) {
            news.extend(self.receive(packet, now).map_err(|e| anyhow::anyhow!(e.0))?);
        }
        Ok(news)
    }

    fn ready(&mut self, key: Key, now: i64) {
        self.picture = key.picture();
        self.key = Some(key);
        self.stage = Stage::Ready;
        self.key_since = now;
        self.secret.clear();
        self.half.clear();
        self.serve(Action::Layer(LAYER));
    }

    /// Чат кончился: ключи больше не нужны, переписка остаётся.
    pub fn close(&mut self) {
        let Self { id, hash, user, creator, date, ttl, muted, pinned, last_id, .. } = *self;
        let (name, picture, notes) = (std::mem::take(&mut self.name), std::mem::take(&mut self.picture), std::mem::take(&mut self.notes));
        *self = Self { id, hash, user, name, creator, date, stage: Stage::Closed, picture, notes, last_id, ttl, muted, pinned, ..Self::default() };
    }

    fn x(&self) -> i32 {
        i32::from(!self.creator)
    }

    /// Шифрует и ставит в очередь.
    fn push(&mut self, random: i64, body: Body, silent: bool, file: Option<Upload>) {
        let service = matches!(body, Body::Service { .. });
        let (seq, seen) = (self.my_out, self.my_in);
        let Some(data) = self.pack(seq, seen, body) else { return };
        self.my_out += 1;
        self.key_used += 1;
        self.outbox.push(Sent { seq, seen, random, data, service, silent, file, gone: false });
    }

    fn pack(&self, seq: i32, seen: i32, body: Body) -> Option<Vec<u8>> {
        let x = self.x();
        let parcel = Parcel { layer: self.layer.clamp(OLDEST, LAYER), in_seq: seen * 2 + x, out_seq: seq * 2 + 1 - x, body };
        Some(self.key.as_ref()?.seal(&super::wire::write(&parcel), self.creator))
    }

    fn serve(&mut self, action: Action) {
        let random = fresh_id();
        self.push(random, Body::Service { random, action }, true, None);
    }

    fn note(&mut self, note: Note) -> i32 {
        self.last_id += 1;
        self.notes.push(Note { id: self.last_id, ..note });
        self.last_id
    }

    pub fn find(&self, id: i32) -> Option<&Note> {
        self.notes.iter().find(|n| n.id == id)
    }

    /// Ставит сообщение в очередь и в переписку.
    pub fn say(&mut self, say: Say, now: i64) -> Option<i32> {
        if self.stage != Stage::Ready {
            return None;
        }
        let Say { text, spans, media, file, reply, album, silent } = say;
        let random = fresh_id();
        let marks = crate::tg::entities(&text, &spans);
        let to = reply.and_then(|id| self.find(id)).map(|n| n.random);
        let letter = Letter { random, silent, ttl: self.ttl, text: text.clone(), media: media.clone(), marks, reply: to, album };
        self.push(random, Body::Letter(Box::new(letter)), silent, file);
        let reply = reply.filter(|_| to.is_some());
        Some(self.note(Note { random, out: true, date: now, text, spans, reply, album, ttl: self.ttl, ..Note::default() }.with(media)))
    }

    pub fn set_timer(&mut self, seconds: i32, now: i64) -> Option<i32> {
        if self.stage != Stage::Ready || self.ttl == seconds {
            return None;
        }
        self.ttl = seconds;
        let random = fresh_id();
        self.push(random, Body::Service { random, action: Action::Timer(seconds) }, true, None);
        Some(self.note(service(random, true, now, Service::Timer(seconds))))
    }

    /// Удаляет у обоих: иначе в секретных чатах не бывает.
    pub fn delete(&mut self, ids: &[i32]) -> Vec<i32> {
        let (gone, left): (Vec<_>, Vec<_>) = std::mem::take(&mut self.notes).into_iter().partition(|n| ids.contains(&n.id));
        self.notes = left;
        if !gone.is_empty() && self.stage == Stage::Ready {
            self.serve(Action::Delete(gone.iter().map(|n| n.random).collect()));
        }
        gone.into_iter().map(|n| n.id).collect()
    }

    pub fn empty(&mut self) {
        self.notes.clear();
        if self.stage == Stage::Ready {
            self.serve(Action::Flush);
        }
    }

    /// Я увидел сообщения до этого: у исчезающих пошёл отсчёт. Возвращает время последнего для собеседника.
    pub fn seen(&mut self, up_to: i32, now: i64) -> Option<i64> {
        let mut last = None;
        for n in self.notes.iter_mut().filter(|n| !n.out && !n.read && n.id <= up_to) {
            n.read = true;
            last = Some(n.date.max(last.unwrap_or(0)));
            if n.ttl > 0 && !n.closed() && n.service.is_none() {
                n.burn = Some(now + i64::from(n.ttl));
            }
        }
        last
    }

    /// Открыл вложение или прослушал голосовое. `tell` — сообщить собеседнику.
    pub fn open(&mut self, id: i32, tell: bool, now: i64) -> bool {
        let Some(n) = self.notes.iter_mut().find(|n| n.id == id && !n.out && !n.opened && n.listens()) else { return false };
        n.opened = true;
        if n.closed() {
            n.burn = Some(now + i64::from(n.ttl));
        }
        let random = n.random;
        if tell && self.stage == Stage::Ready {
            self.serve(Action::Read(vec![random]));
        }
        true
    }

    /// Собеседник прочитал всё, что пришло к нему до `max` по часам сервера.
    pub fn read_by_peer(&mut self, max: i64, at: i64) -> Option<News> {
        let mut last = None;
        for n in self.notes.iter_mut().filter(|n| n.out && n.sent && !n.read && n.date <= max) {
            n.read = true;
            last = Some(n.id);
            if n.ttl > 0 && !n.closed() && n.service.is_none() {
                n.burn = Some(at + i64::from(n.ttl));
            }
        }
        last.map(News::Read)
    }

    /// Убирает сообщения, чей срок вышел, и меняет состарившийся ключ.
    pub fn tick(&mut self, now: i64) -> Vec<News> {
        let gone: Vec<i32> = self.notes.iter().filter(|n| n.burn.is_some_and(|at| at <= now)).map(|n| n.id).collect();
        self.notes.retain(|n| !gone.contains(&n.id));
        if self.wants_key(now) && let Ok((secret, half)) = self.group.half(&[]) {
            let exchange = fresh_id();
            self.swap = Swap::Requested { exchange, secret };
            self.serve(Action::RequestKey { exchange, half });
        }
        if gone.is_empty() { Vec::new() } else { vec![News::Gone(gone)] }
    }

    /// Пора сменить ключ.
    pub fn wants_key(&self, now: i64) -> bool {
        let old = self.key_used >= KEY_LETTERS || self.key_used > 0 && now - self.key_since >= KEY_AGE;
        old && self.stage == Stage::Ready && self.swap == Swap::Idle && self.spare.is_none()
    }

    /// Ближайший срок, к которому стоит проснуться.
    pub fn next_burn(&self) -> Option<i64> {
        self.notes.iter().filter_map(|n| n.burn).min()
    }

    /// Что отправить следующим. Порядок важен: пока это не ушло, остальное ждёт.
    pub fn next(&self) -> Option<&Sent> {
        self.outbox.iter().find(|s| !s.gone)
    }

    /// Ушло.
    pub fn sent(&mut self, seq: i32, date: i64, file: Option<Upload>) -> Option<News> {
        let entry = self.outbox.iter_mut().find(|s| s.seq == seq)?;
        entry.gone = true;
        if file.is_some() {
            entry.file = file;
        }
        let random = entry.random;
        self.confirm(random, date)
    }

    fn confirm(&mut self, random: i64, date: i64) -> Option<News> {
        let n = self.notes.iter_mut().find(|n| n.out && n.random == random && !n.sent)?;
        n.sent = true;
        if date > 0 {
            n.date = date;
        }
        Some(News::Changed(n.id))
    }

    /// Сервер не взял сообщение насовсем. Его номер уже занят, поэтому вместо него уходит пустое.
    pub fn refused(&mut self, seq: i32) -> Option<News> {
        let at = self.outbox.iter().position(|s| s.seq == seq)?;
        let (random, seen, service) = (self.outbox[at].random, self.outbox[at].seen, self.outbox[at].service);
        if service {
            // Пустое тоже не взяли: повторять нечего, пропуск собеседник запросит сам.
            self.outbox[at].gone = true;
            return None;
        }
        let data = self.pack(seq, seen, Body::Service { random, action: Action::Delete(vec![random]) })?;
        self.outbox[at] = Sent { seq, seen, random, data, service: true, silent: true, file: None, gone: false };
        let n = self.notes.iter_mut().find(|n| n.random == random)?;
        n.failed = true;
        Some(News::Changed(n.id))
    }

    pub fn receive(&mut self, packet: Packet, now: i64) -> Result<Vec<News>, Broken> {
        match self.stage {
            Stage::Ready => {}
            Stage::Waiting | Stage::Asked if self.early.len() < 100 => {
                self.early.push(packet);
                return Ok(Vec::new());
            }
            _ => return Ok(Vec::new()),
        }
        let Some((parcel, _)) = self.unseal(&packet) else { return Ok(Vec::new()) };
        let x = self.x();
        if parcel.in_seq < 0 || parcel.out_seq < 0 || parcel.in_seq % 2 != 1 - x || parcel.out_seq % 2 != x {
            return Err(Broken("wrong counters"));
        }
        let out = parcel.out_seq / 2;
        if out < self.my_in || self.held.contains_key(&out) {
            return Ok(Vec::new());
        }
        // Просьбу повторить выполняем сразу: собеседник ждёт её, даже если нам самим чего-то не хватает.
        if let Body::Service { action: Action::Resend { from, to }, .. } = parcel.body {
            self.resend(from / 2, to / 2)?;
        }
        if out > self.my_in {
            if out - self.my_in > GAP {
                return Err(Broken("too many lost messages"));
            }
            let from = self.my_in.max(self.asked_to);
            self.held.insert(out, packet);
            if from < out {
                self.asked_to = out;
                self.serve(Action::Resend { from: from * 2 + x, to: (out - 1) * 2 + x });
            }
            return Ok(Vec::new());
        }
        let mut news = self.apply(packet, now)?;
        while let Some(packet) = self.held.remove(&self.my_in) {
            news.extend(self.apply(packet, now)?);
        }
        Ok(news)
    }

    fn unseal(&self, packet: &Packet) -> Option<(Parcel, i64)> {
        let key = [&self.key, &self.spare].into_iter().flatten().find(|k| packet.data.get(..8).is_some_and(|id| id == k.print().to_le_bytes()))?;
        let plain = key.open(&packet.data, self.creator).ok()?;
        Some((super::wire::read(&plain).ok()?, key.print()))
    }

    fn resend(&mut self, from: i32, to: i32) -> Result<(), Broken> {
        if to - from > GAP {
            return Err(Broken("too many messages to repeat"));
        }
        self.outbox.iter_mut().filter(|s| (from..=to).contains(&s.seq)).for_each(|s| s.gone = false);
        Ok(())
    }

    fn apply(&mut self, packet: Packet, now: i64) -> Result<Vec<News>, Broken> {
        let Some((parcel, print)) = self.unseal(&packet) else { return Err(Broken("lost key")) };
        let got = parcel.in_seq / 2;
        if got < self.his_in || got > self.my_out {
            return Err(Broken("wrong counters"));
        }
        self.my_in += 1;
        self.his_in = got;
        self.layer = self.layer.max(parcel.layer.min(LAYER));
        self.key_used += 1;
        let mut news = Vec::new();
        // Подтверждённое хранить незачем. Ответ сервера о нём мог и потеряться.
        let (known, left): (Vec<_>, Vec<_>) = std::mem::take(&mut self.outbox).into_iter().partition(|s| s.seq < got);
        self.outbox = left;
        for s in known.iter().filter(|s| !s.gone) {
            news.extend(self.confirm(s.random, 0));
        }
        if self.forget_at.is_some_and(|at| got >= at) && self.key.as_ref().is_some_and(|k| k.print() == print) {
            self.spare = None;
            self.forget_at = None;
        }
        match parcel.body {
            Body::Letter(letter) => news.push(News::Added(self.take(*letter, &packet))),
            Body::Unknown => {
                let text = crate::lang::tr("Сообщение не поддерживается этой версией CielGram", "This message is not supported by this version of CielGram").to_string();
                let letter = Letter { random: fresh_id(), text, ..Letter::default() };
                news.push(News::Added(self.take(letter, &packet)));
            }
            Body::Service { random, action } => news.extend(self.act(action, random, packet.date, now)?),
        }
        Ok(news)
    }

    fn take(&mut self, letter: Letter, packet: &Packet) -> i32 {
        let Letter { random, ttl, text, media, marks, reply, album, .. } = letter;
        let reply = reply.and_then(|r| self.notes.iter().find(|n| n.random == r)).map(|n| n.id);
        let spans = crate::tg::spans(&text, Some(&marks));
        let note = Note { random, date: packet.date, text, spans, place: packet.file, reply, album, ttl, sent: true, ..Note::default() };
        self.note(note.with(media))
    }

    fn act(&mut self, action: Action, random: i64, date: i64, now: i64) -> Result<Vec<News>, Broken> {
        Ok(match action {
            Action::Timer(seconds) if seconds >= 0 => {
                self.ttl = seconds;
                vec![News::Added(self.note(service(random, false, date, Service::Timer(seconds))))]
            }
            Action::Screenshot(_) => vec![News::Added(self.note(service(random, false, date, Service::Screenshot)))],
            Action::Read(ids) => {
                let mut news = Vec::new();
                for n in self.notes.iter_mut().filter(|n| n.out && !n.opened && n.listens() && ids.contains(&n.random)) {
                    (n.opened, n.read) = (true, true);
                    if n.closed() {
                        n.burn = Some(now + i64::from(n.ttl));
                    }
                    news.push(News::Changed(n.id));
                }
                news
            }
            Action::Delete(ids) => {
                let gone: Vec<i32> = self.notes.iter().filter(|n| ids.contains(&n.random)).map(|n| n.id).collect();
                self.notes.retain(|n| !gone.contains(&n.id));
                if gone.is_empty() { Vec::new() } else { vec![News::Gone(gone)] }
            }
            Action::Flush => {
                self.notes.clear();
                vec![News::Emptied]
            }
            Action::Layer(layer) => {
                self.layer = self.layer.max(layer.min(LAYER));
                Vec::new()
            }
            Action::Typing(on) => vec![News::Typing(on)],
            Action::RequestKey { exchange, half } => {
                self.key_requested(exchange, &half)?;
                Vec::new()
            }
            Action::AcceptKey { exchange, half, print } => {
                self.key_accepted(exchange, &half, print, now)?;
                Vec::new()
            }
            Action::CommitKey { exchange, print } => {
                let ours = self.swap == Swap::Accepted { exchange } && self.spare.as_ref().is_some_and(|k| k.print() == print);
                if !ours {
                    return Err(Broken("wrong key change"));
                }
                self.switch(now);
                // Этим сообщением собеседник узнаёт, что прежний ключ можно забыть.
                self.serve(Action::Noop);
                Vec::new()
            }
            Action::AbortKey(exchange) => {
                if matches!(self.swap, Swap::Requested { exchange: ours, .. } if ours == exchange) {
                    self.swap = Swap::Idle;
                    (self.key_used, self.key_since) = (0, now);
                }
                Vec::new()
            }
            Action::Timer(_) | Action::Resend { .. } | Action::Noop => Vec::new(),
        })
    }

    fn key_requested(&mut self, exchange: i64, half: &[u8]) -> Result<(), Broken> {
        if let Swap::Requested { exchange: ours, .. } = self.swap {
            // Попросили одновременно: побеждает большее число, у обоих одинаково.
            if ours > exchange {
                return Ok(());
            }
            self.swap = Swap::Idle;
            if ours == exchange {
                return Ok(());
            }
        }
        if self.swap != Swap::Idle || self.spare.is_some() {
            self.serve(Action::AbortKey(exchange));
            return Ok(());
        }
        let bad = |_| Broken("bad key");
        let (secret, mine) = self.group.half(&[]).map_err(bad)?;
        let key = self.group.key(&secret, half).map_err(bad)?;
        let print = key.print();
        self.spare = Some(key);
        self.forget_at = None;
        self.swap = Swap::Accepted { exchange };
        self.serve(Action::AcceptKey { exchange, half: mine, print });
        Ok(())
    }

    fn key_accepted(&mut self, exchange: i64, half: &[u8], print: i64, now: i64) -> Result<(), Broken> {
        let Swap::Requested { exchange: ours, secret } = &self.swap else { return Err(Broken("wrong key change")) };
        let key = self.group.key(secret, half).map_err(|_| Broken("bad key"))?;
        if *ours != exchange || key.print() != print {
            return Err(Broken("wrong key change"));
        }
        self.serve(Action::CommitKey { exchange, print });
        self.spare = Some(key);
        self.switch(now);
        Ok(())
    }

    /// Переходит на новый ключ; прежний ещё нужен для того, что уже в пути.
    fn switch(&mut self, now: i64) {
        std::mem::swap(&mut self.key, &mut self.spare);
        self.swap = Swap::Idle;
        self.forget_at = Some(self.my_out);
        (self.key_used, self.key_since) = (0, now);
    }
}

impl Note {
    fn with(mut self, media: Option<Media>) -> Self {
        self.media = media;
        if let Some(Media::File(file)) = &mut self.media {
            self.thumb = std::mem::take(&mut file.thumb);
        }
        self
    }
}

fn service(random: i64, out: bool, date: i64, what: Service) -> Note {
    Note { random, out, date, service: Some(what), sent: !out, ..Note::default() }
}

fn fresh_id() -> i64 {
    i64::from_le_bytes(random())
}

#[cfg(test)]
#[path = "talk_tests.rs"]
mod tests;
