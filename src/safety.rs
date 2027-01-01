//! Настройки аккаунта, которые хранит Telegram: автоудаление, архив, вход, облачный пароль, сайты.
//! Здесь данные и вычисление пароля; запросы в `tg/safety.rs`, страницы в `ui/safety.rs`.

use crate::lang::tr;

/// Общие переключатели приватности: сервер принимает их только все вместе.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flag {
    /// Новые чаты от незнакомых сразу в архив и без звука.
    ArchiveStrangers,
    /// Чаты в архиве остаются там и после нового сообщения.
    KeepArchived,
    /// То же для чатов из папок.
    KeepFolders,
    /// Не сообщать, когда я прочитал (Premium).
    HideReadTime,
    /// Писать могут контакты и Premium.
    OnlyPremium,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Global {
    pub archive_strangers: bool,
    pub keep_archived: bool,
    pub keep_folders: bool,
    pub hide_read_time: bool,
    pub only_premium: bool,
}

impl Global {
    pub fn has(&self, flag: Flag) -> bool {
        match flag {
            Flag::ArchiveStrangers => self.archive_strangers,
            Flag::KeepArchived => self.keep_archived,
            Flag::KeepFolders => self.keep_folders,
            Flag::HideReadTime => self.hide_read_time,
            Flag::OnlyPremium => self.only_premium,
        }
    }

    pub fn set(&mut self, flag: Flag, on: bool) {
        *match flag {
            Flag::ArchiveStrangers => &mut self.archive_strangers,
            Flag::KeepArchived => &mut self.keep_archived,
            Flag::KeepFolders => &mut self.keep_folders,
            Flag::HideReadTime => &mut self.hide_read_time,
            Flag::OnlyPremium => &mut self.only_premium,
        } = on;
    }
}

/// Сайт, куда вошли через Telegram.
#[derive(Clone, Debug, PartialEq)]
pub struct Site {
    pub hash: i64,
    pub domain: String,
    pub bot: String,
    pub device: String,
    pub place: String,
    pub active: i64,
}

/// Облачный пароль: что о нём известно без самого пароля.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Password {
    pub on: bool,
    pub hint: String,
    /// Есть почта для восстановления.
    pub recovery: bool,
    /// Почта ждёт кода из письма.
    pub waiting: Option<String>,
    /// Почта, на которую приходят коды входа.
    pub login_email: String,
    /// В Telegram Passport есть документы: их шифрует этот же пароль.
    pub passport: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Автоудаление в новых чатах, секунд; 0 — выключено.
    History(i32),
    /// Через сколько дней без входа удалится аккаунт.
    AccountDays(i32),
    /// Через сколько дней завершаются неактивные сеансы.
    SessionDays(i32),
    Global(Global),
    /// Показ 18+: включён и можно ли менять здесь.
    Sensitive { on: bool, can: bool },
    /// Подсказки «частые контакты».
    Frequent(bool),
    Sites(Vec<Site>),
    Password(Password),
    Reaction(String),
}

#[derive(Clone)]
pub enum Request {
    Load,
    History(i32),
    AccountDays(i32),
    SessionDays(i32),
    Global(Flag, bool),
    Sensitive(bool),
    Frequent(bool),
    EndSite(i64),
    EndSites,
    Reaction(String),
    /// Одноразовые действия с ответом «готово».
    ForgetContacts,
    ForgetPayments,
    ClearDrafts,
    /// Поставить или сменить облачный пароль. Пустой `old` — пароля ещё нет.
    Password { old: String, new: String, hint: String, email: Option<String> },
    PasswordOff { old: String },
    EmailCode(String),
    EmailAgain,
    EmailCancel,
}

// Пароль не должен попасть в журнал вместе с остальными командами.
impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("safety::Request")
    }
}

#[derive(Clone, Debug)]
pub enum Reply {
    Value(Value),
    Done(String),
    Failed(String),
}

#[derive(Default)]
pub struct State {
    pub asked: bool,
    pub history: Option<i32>,
    pub account_days: Option<i32>,
    pub session_days: Option<i32>,
    pub global: Option<Global>,
    pub sensitive: Option<(bool, bool)>,
    pub frequent: Option<bool>,
    pub sites: Option<Vec<Site>>,
    pub password: Option<Password>,
    /// Последний отказ или «готово».
    pub note: Option<(bool, String)>,
    /// Ждём ответа на смену пароля.
    pub busy: bool,
}

impl State {
    pub fn apply(&mut self, reply: Reply) {
        match reply {
            Reply::Value(value) => match value {
                Value::History(v) => self.history = Some(v),
                Value::AccountDays(v) => self.account_days = Some(v),
                Value::SessionDays(v) => self.session_days = Some(v),
                Value::Global(v) => self.global = Some(v),
                Value::Sensitive { on, can } => self.sensitive = Some((on, can)),
                Value::Frequent(v) => self.frequent = Some(v),
                Value::Sites(v) => self.sites = Some(v),
                Value::Password(v) => self.password = Some(v),
                Value::Reaction(v) => crate::extras::change(|e| e.options.reaction = v),
            },
            Reply::Done(text) => {
                self.busy = false;
                self.note = Some((true, text));
            }
            Reply::Failed(text) => {
                self.busy = false;
                self.note = Some((false, text));
            }
        }
    }
}

const DAY: i32 = 24 * 3600;
/// Варианты автоудаления, секунд.
pub const HISTORY: [i32; 7] = [0, DAY, 2 * DAY, 7 * DAY, 31 * DAY, 183 * DAY, 365 * DAY];
pub const ACCOUNT_DAYS: [i32; 6] = [30, 90, 180, 365, 548, 730];
pub const SESSION_DAYS: [i32; 5] = [7, 30, 90, 180, 365];

/// «3 месяца» из числа дней.
pub fn span(days: i32) -> String {
    let (n, one, few, many, en) = match days {
        548 => (18, "месяц", "месяца", "месяцев", "month"),
        d if d >= 360 && d % 365 == 0 => (d / 365, "год", "года", "лет", "year"),
        d if d >= 28 && d % 30 <= 3 => (d / 30, "месяц", "месяца", "месяцев", "month"),
        d if d % 7 == 0 && d > 0 => (d / 7, "неделя", "недели", "недель", "week"),
        d => (d, "день", "дня", "дней", "day"),
    };
    let ru = match (n % 10, n % 100) {
        (_, 11..=14) => many,
        (1, _) => one,
        (2..=4, _) => few,
        _ => many,
    };
    if crate::settings::english() { format!("{n} {en}{}", if n == 1 { "" } else { "s" }) } else { format!("{n} {ru}") }
}

pub fn history_title(seconds: i32) -> String {
    if seconds <= 0 { tr("Выключено", "Off").into() } else { span((seconds / DAY).max(1)) }
}

pub fn explain(error: &str) -> String {
    let known = [
        ("PASSWORD_HASH_INVALID", tr("неверный нынешний пароль", "the current password is wrong")),
        ("EMAIL_INVALID", tr("неверный адрес почты", "the email address is wrong")),
        ("EMAIL_HASH_EXPIRED", tr("код устарел, запросите новый", "the code has expired, ask for a new one")),
        ("CODE_INVALID", tr("неверный код", "the code is wrong")),
        ("FRESH_CHANGE", tr("менять это Telegram разрешит позже: вы вошли недавно", "Telegram will allow this later: you signed in recently")),
        ("AUTOARCHIVE_NOT_AVAILABLE", tr("Telegram пока не даёт этому аккаунту архивировать незнакомых", "Telegram does not offer auto-archiving to this account yet")),
    ];
    known.iter().find(|(code, _)| error.contains(code)).map_or_else(|| crate::account::explain(error), |(_, text)| text.to_string())
}

// ---- облачный пароль ----

fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    use sha2::Digest as _;
    let mut h = sha2::Sha256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}

/// Один блок PBKDF2-HMAC-SHA512: больше Telegram не берёт.
pub fn pbkdf2(password: &[u8], salt: &[u8], rounds: u32) -> [u8; 64] {
    use hmac::{Hmac, KeyInit as _, Mac as _};
    let keyed = Hmac::<sha2::Sha512>::new_from_slice(password).expect("HMAC takes any key");
    let mac = |data: &[&[u8]]| -> [u8; 64] {
        let mut m = keyed.clone();
        for d in data {
            m.update(d);
        }
        m.finalize().into_bytes().into()
    };
    let mut u = mac(&[salt, &[0, 0, 0, 1]]);
    let mut out = u;
    for _ in 1..rounds {
        u = mac(&[&u]);
        out.iter_mut().zip(u).for_each(|(o, u)| *o ^= u);
    }
    out
}

/// `x` из https://core.telegram.org/api/srp: пароль, пропущенный через обе соли.
fn password_key(password: &str, salt1: &[u8], salt2: &[u8]) -> [u8; 32] {
    let first = sha256(&[salt1, password.as_bytes(), salt1]);
    let second = sha256(&[salt2, &first, salt2]);
    let long = pbkdf2(&second, salt1, 100_000);
    sha256(&[salt2, &long, salt2])
}

/// Что хранит сервер вместо пароля: `g^x mod p`. Возведение в степень берём у той же функции,
/// которой пароль проверяется при входе, поэтому разойтись им негде.
pub fn verifier(password: &str, salt1: &[u8], salt2: &[u8], g: i32, p: &[u8]) -> Vec<u8> {
    let x = password_key(password, salt1, salt2);
    let (_, power) = grammers_crypto::two_factor_auth::calculate_2fa(salt1, salt2, p, &g, vec![1], x.to_vec(), "");
    power.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pbkdf2_matches_the_published_vector() {
        // RFC 6070 в варианте SHA-512: password / salt / 1 и 4096 кругов.
        let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert!(hex(&pbkdf2(b"password", b"salt", 1)).starts_with("867f70cf1ade02cff3752599a3a53dc4af34c7a669815ae5d513554e1c8cf252"));
        assert!(hex(&pbkdf2(b"password", b"salt", 4096)).starts_with("d197b1b33db0143e018b12f3d1d1479e6cdebdcc97c5c0f87f6902e072f457b5"));
    }

    /// Сервер, у которого лежит наш `verifier`, должен принять вход с тем же паролем.
    /// Простое число маленькое, чтобы сторону сервера посчитать обычными числами.
    #[test]
    fn a_server_with_our_verifier_accepts_the_same_password() {
        const P: u128 = 2_147_483_647;
        const G: i32 = 7;
        let power = |mut b: u128, mut e: u128| {
            let mut out = 1;
            while e > 0 {
                if e & 1 == 1 {
                    out = out * b % P;
                }
                b = b * b % P;
                e >>= 1;
            }
            out
        };
        // Большое число из хеша по модулю `m`.
        let reduce = |bytes: &[u8], m: u128| bytes.iter().fold(0u128, |n, b| (n * 256 + u128::from(*b)) % m);
        let long = |n: u128| {
            let mut out = [0u8; 256];
            out[240..].copy_from_slice(&n.to_be_bytes());
            out
        };
        let (salt1, salt2) = ([3u8; 40], [9u8; 16]);
        let p = long(P);
        let v = reduce(&verifier("пароль 1", &salt1, &salt2, G, &p), P);
        let b = 1_234_567u128;
        let k = reduce(&sha256(&[&p, &long(G as u128)]), P);
        let g_b = (k * v + power(G as u128, b)) % P;
        let answer = |password: &str| grammers_crypto::two_factor_auth::calculate_2fa(&salt1, &salt2, &p, &G, long(g_b).to_vec(), vec![5; 32], password);
        let (m1, g_a) = answer("пароль 1");
        // Проверка на стороне сервера.
        let u = reduce(&sha256(&[&g_a, &long(g_b)]), P - 1);
        let s = power(reduce(&g_a, P) * power(v, u) % P, b);
        let k_a = sha256(&[&long(s)]);
        let mixed: Vec<u8> = sha256(&[&p]).iter().zip(sha256(&[&long(G as u128)])).map(|(a, b)| a ^ b).collect();
        let expected = sha256(&[&mixed, &sha256(&[&salt1]), &sha256(&[&salt2]), &g_a, &long(g_b), &k_a]);
        assert_eq!(m1, expected);
        assert_ne!(answer("пароль 2").0, expected);
    }

    #[test]
    fn spans_in_words() {
        for (days, text) in [(1, "1 день"), (2, "2 дня"), (7, "1 неделя"), (31, "1 месяц"), (90, "3 месяца"), (183, "6 месяцев"), (365, "1 год"), (548, "18 месяцев"), (730, "2 года")] {
            assert_eq!(span(days), text);
        }
        assert_eq!(history_title(0), "Выключено");
    }

    #[test]
    fn a_password_never_reaches_the_log() {
        let r = Request::Password { old: "secret".into(), new: "secret2".into(), hint: String::new(), email: None };
        assert!(!format!("{r:?}").contains("secret"));
    }
}
