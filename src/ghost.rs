//! Режим призрака: что из видимого другим не отправляется. Пять признаков, у каждого замок
//! «не трогать общим выключателем»; настройки одни на все аккаунты или свои у каждого.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        OnceLock, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

/// Признак режима: скрыт ли и держит ли его замок при общем переключении.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Rule {
    pub on: bool,
    pub locked: bool,
}

/// Когда отправлять без звука.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Silent {
    #[default]
    Never,
    InGhost,
    Always,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Ghost {
    /// Не отмечать сообщения прочитанными.
    pub reads: Rule,
    /// Не отмечать просмотр историй.
    pub stories: Rule,
    /// Не показывать «в сети».
    pub online: Rule,
    /// Не показывать «печатает», «отправляет файл», «записывает голосовое».
    pub typing: Rule,
    /// Сразу уходить из сети, если действие её включило.
    pub offline: Rule,
    /// Ответил или поставил реакцию — чат отмечается прочитанным.
    pub read_on_action: bool,
    /// Отправлять отложенным на несколько секунд: так Telegram не включает «в сети».
    pub schedule: bool,
    pub silent: Silent,
    /// Перед просмотром истории предложить включить призрака.
    pub story_question: bool,
}

impl Default for Ghost {
    fn default() -> Self {
        // «В сети» и «печатает» программа раньше не отправляла вовсе: так и остаётся, пока
        // человек сам не снимет эти галочки. Замок не даёт общему выключателю их открыть.
        let kept = Rule { on: true, locked: true };
        Self {
            reads: Rule::default(),
            stories: Rule::default(),
            online: kept,
            typing: kept,
            offline: Rule::default(),
            read_on_action: true,
            schedule: false,
            silent: Silent::Never,
            story_question: true,
        }
    }
}

impl Ghost {
    pub fn rules(&self) -> [Rule; 5] {
        [self.reads, self.stories, self.online, self.typing, self.offline]
    }

    fn rules_mut(&mut self) -> [&mut Rule; 5] {
        [&mut self.reads, &mut self.stories, &mut self.online, &mut self.typing, &mut self.offline]
    }

    /// Включён целиком: скрыто всё, что не заперто.
    pub fn active(&self) -> bool {
        self.rules().iter().all(|r| r.on || r.locked) && self.rules().iter().any(|r| r.on)
    }

    /// Общий выключатель: запертое не меняется.
    pub fn set_active(&mut self, on: bool) {
        for rule in self.rules_mut() {
            if !rule.locked {
                rule.on = on;
            }
        }
    }

    pub fn hidden(&self) -> usize {
        self.rules().iter().filter(|r| r.on).count()
    }

    pub fn manner(&self) -> Manner {
        let active = self.active();
        Manner {
            silent: match self.silent {
                Silent::Never => false,
                Silent::InGhost => active,
                Silent::Always => true,
            },
            later: active && self.schedule,
        }
    }

    /// После ответа или реакции отметить чат прочитанным.
    pub fn reads_after_action(&self) -> bool {
        self.reads.on && self.read_on_action && !self.schedule
    }
}

/// Как отправлять сообщения сейчас.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Manner {
    pub silent: bool,
    pub later: bool,
}

/// На сколько секунд вперёд откладывается отправка: ближе десяти Telegram отправил бы сразу.
/// Через прокси ответ идёт дольше, поэтому запас больше.
pub fn delay(proxied: bool) -> i64 {
    if proxied { 15 } else { 12 }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Stored {
    /// Одни настройки на все аккаунты.
    common: bool,
    shared: Ghost,
    own: HashMap<u32, Ghost>,
}

impl Default for Stored {
    fn default() -> Self {
        Self { common: true, shared: Ghost::default(), own: HashMap::new() }
    }
}

impl Stored {
    fn of(&self, account: u32) -> Ghost {
        if self.common { self.shared } else { self.own.get(&account).copied().unwrap_or(self.shared) }
    }

    fn set(&mut self, account: u32, ghost: Ghost) {
        if self.common {
            self.shared = ghost;
        } else {
            self.own.insert(account, ghost);
        }
    }

    /// Файл прошлых сборок: был один переключатель, он прятал прочтение и просмотр историй.
    fn migrated(old: bool) -> Self {
        let mut now = Self::default();
        now.shared.set_active(old);
        now
    }
}

static CURRENT: RwLock<Option<Stored>> = RwLock::new(None);
static FILE: OnceLock<PathBuf> = OnceLock::new();
/// Действие могло показать нас в сети.
static TOUCHED: AtomicBool = AtomicBool::new(false);

/// `old` — прежний переключатель из `settings.json`: берётся, пока своего файла нет.
pub fn load(dir: &Path, old: bool) {
    let file = dir.join("ghost.json");
    let read = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Stored>(&b).ok());
    if let Ok(mut current) = CURRENT.write() {
        *current = Some(read.unwrap_or_else(|| Stored::migrated(old)));
    }
    let _ = FILE.set(file);
}

fn with<T>(f: impl FnOnce(&Stored) -> T) -> T {
    match CURRENT.read() {
        Ok(current) => match current.as_ref() {
            Some(now) => f(now),
            None => f(&Stored::default()),
        },
        Err(_) => f(&Stored::default()),
    }
}

fn store(edit: impl FnOnce(&mut Stored)) {
    let mut now = with(Stored::clone);
    edit(&mut now);
    if let Some(file) = FILE.get() {
        if let Ok(bytes) = serde_json::to_vec_pretty(&now) {
            if let Some(parent) = file.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = crate::atomic::write(file, bytes);
        }
    }
    if let Ok(mut current) = CURRENT.write() {
        *current = Some(now);
    }
}

/// Настройки открытого аккаунта.
pub fn get() -> Ghost {
    with(|s| s.of(crate::tray::account()))
}

pub fn change(edit: impl FnOnce(&mut Ghost)) {
    let account = crate::tray::account();
    store(|s| {
        let mut ghost = s.of(account);
        edit(&mut ghost);
        s.set(account, ghost);
    });
}

/// Как после установки, у всех аккаунтов.
pub fn reset() {
    store(|s| *s = Stored::default());
}

pub fn toggle() {
    change(|g| g.set_active(!g.active()));
}

pub fn common() -> bool {
    with(|s| s.common)
}

/// Общие или свои у каждого аккаунта. Открытый аккаунт сохраняет то, что действует сейчас.
pub fn set_common(on: bool) {
    let account = crate::tray::account();
    store(|s| {
        let now = s.of(account);
        s.common = on;
        s.set(account, now);
    });
}

pub fn active() -> bool {
    get().active()
}

/// Скрывать прочтение.
pub fn reads() -> bool {
    get().reads.on
}

/// Скрывать просмотр историй.
pub fn stories() -> bool {
    get().stories.on
}

/// Отправили что-то, из-за чего сервер мог показать нас в сети.
pub fn touched() {
    TOUCHED.store(true, Ordering::Relaxed);
}

/// Был ли такой повод с прошлого вопроса.
pub fn take_touched() -> bool {
    TOUCHED.swap(false, Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_new_becomes_visible_after_an_update() {
        for old in [false, true] {
            let g = Stored::migrated(old).of(1);
            assert_eq!((g.reads.on, g.stories.on), (old, old));
            assert!(g.online.on && g.typing.on, "в сети и «печатает» раньше не уходили");
            assert_eq!(g.active(), old);
        }
    }

    #[test]
    fn the_common_switch_leaves_locked_rules_alone() {
        let mut g = Ghost::default();
        g.set_active(true);
        assert!(g.active() && g.hidden() == 5);
        g.set_active(false);
        assert!(!g.active() && g.online.on && g.typing.on && !g.reads.on);
        g.reads.locked = true;
        g.set_active(true);
        assert!(!g.reads.on && g.active());
        // Запертое открытым всё подряд призраком не считается.
        let open = Rule { on: false, locked: true };
        assert!(!Ghost { reads: open, stories: open, online: open, typing: open, offline: open, ..g }.active());
    }

    #[test]
    fn silent_and_later_depend_on_the_mode() {
        let mut g = Ghost { silent: Silent::InGhost, schedule: true, ..Ghost::default() };
        assert_eq!(g.manner(), Manner::default());
        g.set_active(true);
        assert_eq!(g.manner(), Manner { silent: true, later: true });
        assert!(!g.reads_after_action(), "отложенное и «прочитано при ответе» исключают друг друга");
        g.schedule = false;
        assert!(g.reads_after_action());
        g.set_active(false);
        g.silent = Silent::Always;
        assert_eq!(g.manner(), Manner { silent: true, later: false });
    }

    #[test]
    fn accounts_can_have_their_own_rules() {
        let mut s = Stored::default();
        let mut hidden = s.of(1);
        hidden.set_active(true);
        s.common = false;
        s.set(1, hidden);
        assert!(s.of(1).active() && !s.of(2).active());
        s.common = true;
        assert!(!s.of(1).active());
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Stored>(&text).unwrap(), s);
        assert_eq!(serde_json::from_str::<Stored>("{}").unwrap(), Stored::default());
    }
}
