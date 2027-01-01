use super::*;
use crate::secret::crypt::{FileKey, tests::group};

impl From<&str> for Say {
    fn from(text: &str) -> Self {
        Self { text: text.into(), ..Self::default() }
    }
}

/// Два собеседника и сервер между ними.
struct Line {
    a: Talk,
    b: Talk,
    date: i64,
}

impl Line {
    fn new() -> Self {
        let (mut a, half) = Talk::start(2, "Б".into(), group(), &[]).unwrap();
        let mut b = Talk::asked(7, 1, 1, "А".into(), half, 0);
        let (half, print) = b.agree(group(), &[], 0).unwrap();
        assert_eq!(a.agreed(&half, print, 0).unwrap(), [News::Stage]);
        assert_eq!(a.picture, b.picture);
        let mut line = Self { a, b, date: 1 };
        line.settle();
        line
    }

    /// Забирает всё, что сторона хочет отправить.
    fn post(&mut self, from_a: bool) -> Vec<Packet> {
        let side = if from_a { &mut self.a } else { &mut self.b };
        let mut out = Vec::new();
        while let Some(s) = side.next().cloned() {
            self.date += 1;
            side.sent(s.seq, self.date, None);
            out.push(Packet { data: s.data, date: self.date, file: None });
        }
        out
    }

    /// Доставляет, пока обеим есть что сказать.
    fn settle(&mut self) -> (Vec<News>, Vec<News>) {
        let (mut to_a, mut to_b) = (Vec::new(), Vec::new());
        for _ in 0..50 {
            let (from_a, from_b) = (self.post(true), self.post(false));
            if from_a.is_empty() && from_b.is_empty() {
                return (to_a, to_b);
            }
            for p in from_a {
                to_b.extend(self.b.receive(p, self.date).unwrap());
            }
            for p in from_b {
                to_a.extend(self.a.receive(p, self.date).unwrap());
            }
        }
        panic!("the talk never calms down");
    }

    fn say(&mut self, from_a: bool, text: &str) -> i32 {
        let side = if from_a { &mut self.a } else { &mut self.b };
        side.say(text.into(), self.date).unwrap()
    }

    fn texts(side: &Talk) -> Vec<&str> {
        side.notes.iter().map(|n| n.text.as_str()).collect()
    }
}

fn picture(sort: Sort) -> Media {
    Media::File(Box::new(File { sort, thumb: vec![1], thumb_w: 1, thumb_h: 1, w: 2, h: 2, duration: 1, size: 5, mime: "image/jpeg".into(), name: String::new(), wave: Vec::new(), key: FileKey::fresh() }))
}

#[test]
fn both_talk_and_answer() {
    let mut line = Line::new();
    let first = line.say(true, "привет");
    line.settle();
    let theirs = line.b.notes[0].id;
    line.b.say(Say { reply: Some(theirs), ..Say::from("ответ") }, 5).unwrap();
    let (news, _) = line.settle();
    let got = line.a.notes.last().unwrap();
    assert_eq!((got.text.as_str(), got.reply, got.out), ("ответ", Some(first), false));
    assert!(news.contains(&News::Added(got.id)));
    assert!(line.a.find(first).unwrap().sent);
    assert_eq!((line.a.layer, line.b.layer), (LAYER, LAYER));
}

#[test]
fn a_wrong_print_stops_the_start() {
    let (mut a, half) = Talk::start(2, String::new(), group(), &[]).unwrap();
    let mut b = Talk::asked(7, 1, 1, String::new(), half, 0);
    let (half, print) = b.agree(group(), &[], 0).unwrap();
    assert!(a.agreed(&half, print ^ 1, 0).is_err());
    assert!(a.agreed(&[1], print, 0).is_err());
}

#[test]
fn letters_that_come_before_the_consent_wait() {
    let (mut a, half) = Talk::start(2, String::new(), group(), &[]).unwrap();
    let mut b = Talk::asked(7, 1, 1, String::new(), half, 0);
    let (half, print) = b.agree(group(), &[], 0).unwrap();
    b.say("рано".into(), 0);
    for s in b.outbox.clone() {
        assert!(a.receive(Packet { data: s.data, date: 1, file: None }, 1).unwrap().is_empty());
    }
    a.agreed(&half, print, 0).unwrap();
    assert_eq!(Line::texts(&a), ["рано"]);
}

#[test]
fn a_lost_letter_is_asked_for_again() {
    let mut line = Line::new();
    for text in ["1", "2", "3", "4"] {
        line.say(true, text);
    }
    let mut post = line.post(true);
    // «2» пропало, «4» пришло раньше «3».
    post.remove(1);
    post.swap(1, 2);
    for p in post {
        line.b.receive(p, 0).unwrap();
    }
    assert_eq!(Line::texts(&line.b), ["1"]);
    line.settle();
    assert_eq!(Line::texts(&line.b), ["1", "2", "3", "4"]);
    line.say(false, "ок");
    line.settle();
    assert_eq!(Line::texts(&line.a), ["1", "2", "3", "4", "ок"]);
    assert!(line.a.outbox.is_empty());
}

#[test]
fn repeats_and_forgeries_change_nothing() {
    let mut line = Line::new();
    line.say(true, "раз");
    let post = line.post(true).remove(0);
    line.b.receive(post.clone(), 0).unwrap();
    assert!(line.b.receive(post.clone(), 0).unwrap().is_empty());
    let mut broken = post.clone();
    broken.data[40] ^= 1;
    assert!(line.b.receive(broken, 0).unwrap().is_empty());
    // Своё же сообщение, отправленное обратно.
    assert!(line.a.receive(post, 0).unwrap().is_empty());
    assert_eq!(Line::texts(&line.b), ["раз"]);
}

#[test]
fn false_counters_break_the_talk() {
    let mut line = Line::new();
    line.say(true, "раз");
    line.settle();
    let forged = |in_seq, out_seq| {
        let parcel = Parcel { layer: LAYER, in_seq, out_seq, body: Body::Service { random: 1, action: Action::Noop } };
        let data = line.a.key.as_ref().unwrap().seal(&crate::secret::wire::write(&parcel), true);
        let mut b = line.b.clone();
        b.receive(Packet { data, date: 1, file: None }, 1)
    };
    let (seen, next) = (line.a.my_in * 2, line.a.my_out * 2 + 1);
    assert!(forged(seen, next).is_ok());
    assert!(forged(seen + 1, next).is_err(), "parity of the other side");
    assert!(forged(seen, next - 1).is_err(), "parity");
    assert!(forged(seen - 2, next).is_err(), "goes back");
    assert!(forged(seen + 200, next).is_err(), "more than was sent");
    assert!(forged(seen, next + 5000).is_err(), "too far");
}

#[test]
fn the_key_changes_and_letters_go_on() {
    let mut line = Line::new();
    let old = line.a.key.clone();
    let picture = line.a.picture.clone();
    for n in 0..230 {
        line.say(n % 3 != 0, &n.to_string());
        // Часть сообщений в пути, пока ключ меняется.
        if n % 7 == 0 {
            line.a.tick(line.date);
            line.b.tick(line.date);
        }
        line.settle();
    }
    assert_eq!(line.a.notes.len(), 230);
    assert_eq!(Line::texts(&line.a), Line::texts(&line.b));
    assert_ne!(line.a.key, old);
    assert_eq!((&line.a.key, &line.a.spare), (&line.b.key, &None));
    assert_eq!((line.a.swap.clone(), line.b.swap.clone()), (Swap::Idle, Swap::Idle));
    assert_eq!(line.a.picture, picture);
}

#[test]
fn both_may_ask_for_a_new_key_at_once() {
    let mut line = Line::new();
    let old = line.a.key.clone();
    line.a.key_used = KEY_LETTERS;
    line.b.key_used = KEY_LETTERS;
    line.a.tick(1);
    line.b.tick(1);
    line.say(true, "а");
    line.say(false, "б");
    line.settle();
    line.say(true, "в");
    line.say(false, "г");
    line.settle();
    assert_ne!(line.a.key, old);
    assert_eq!(line.a.key, line.b.key);
    assert_eq!((line.a.notes.len(), line.b.notes.len()), (4, 4));
}

#[test]
fn timers_run_from_the_moment_of_reading() {
    let mut line = Line::new();
    line.a.set_timer(30, 1);
    line.say(true, "исчезну");
    line.a.say(Say { media: Some(picture(Sort::Photo)), ..Say::default() }, 1);
    line.settle();
    assert_eq!((line.b.ttl, line.b.notes.len()), (30, 3));
    let [text, photo] = [line.b.notes[1].id, line.b.notes[2].id];
    let read = line.b.seen(photo, 100).unwrap();
    assert!(line.b.tick(129).is_empty());
    assert_eq!(line.b.tick(130), [News::Gone(vec![text])]);
    // Фото закрыто: его срок идёт с открытия.
    assert!(line.b.open(photo, true, 200) && !line.b.open(photo, true, 201));
    assert_eq!(line.b.next_burn(), Some(230));
    line.date = 200;
    line.settle();
    let mine = [line.a.notes[1].id, line.a.notes[2].id];
    assert_eq!(line.a.read_by_peer(read, 100), Some(News::Read(line.a.notes[1].id)));
    assert_eq!(line.a.tick(131), [News::Gone(vec![mine[0]])]);
    assert_eq!(line.a.tick(100_000), [News::Gone(vec![mine[1]])]);
    assert_eq!(line.a.notes.len(), 1);
}

#[test]
fn deleting_works_on_both_sides() {
    let mut line = Line::new();
    for text in ["1", "2", "3"] {
        line.say(true, text);
    }
    line.settle();
    let id = line.b.notes[1].id;
    assert_eq!(line.b.delete(&[id, 999]), [id]);
    line.settle();
    assert_eq!((Line::texts(&line.a), Line::texts(&line.b)), (vec!["1", "3"], vec!["1", "3"]));
    line.a.empty();
    let (_, news) = line.settle();
    assert_eq!((news, line.b.notes.len()), (vec![News::Emptied], 0));
}

#[test]
fn a_refused_letter_leaves_no_hole() {
    let mut line = Line::new();
    line.say(true, "нельзя");
    line.say(true, "можно");
    let seq = line.a.next().unwrap().seq;
    assert!(matches!(line.a.refused(seq), Some(News::Changed(_))));
    assert!(line.a.notes[0].failed);
    line.settle();
    assert_eq!(Line::texts(&line.b), ["можно"]);
    line.say(false, "и я");
    line.settle();
    assert_eq!(line.a.notes.len(), 3);
}

#[test]
fn a_talk_survives_a_restart() {
    let mut line = Line::new();
    line.say(true, "до");
    line.a = serde_json::from_str(&serde_json::to_string(&line.a).unwrap()).unwrap();
    line.settle();
    line.b = serde_json::from_str(&serde_json::to_string(&line.b).unwrap()).unwrap();
    line.say(false, "после");
    line.settle();
    assert_eq!(Line::texts(&line.a), ["до", "после"]);
}

#[test]
fn a_closed_talk_forgets_the_keys_but_not_the_words() {
    let mut line = Line::new();
    line.say(true, "слово");
    line.settle();
    line.a.close();
    assert!(line.a.key.is_none() && line.a.outbox.is_empty() && !line.a.picture.is_empty());
    assert_eq!((line.a.stage, Line::texts(&line.a)), (Stage::Closed, vec!["слово"]));
    assert_eq!(line.a.say("ещё".into(), 1), None);
}
