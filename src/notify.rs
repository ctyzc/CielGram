//! Звук чатов, как его хранит Telegram: общие настройки для личных чатов, групп и каналов
//! и своя настройка у отдельного чата. Чат без своей настройки живёт по общей.
//! Срок «без звука до …» Telegram сам не отменяет и о его конце не сообщает: считаем по часам.

use std::collections::HashMap;

use grammers_client::tl;
use grammers_session::types::PeerId;

use crate::model::ChatKind;

/// К какой из трёх общих настроек относится чат.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Scope {
    Users,
    Groups,
    Channels,
}

impl Scope {
    pub const ALL: [Scope; 3] = [Scope::Users, Scope::Groups, Scope::Channels];

    pub fn of(kind: ChatKind) -> Self {
        match kind {
            ChatKind::Contact | ChatKind::NonContact | ChatKind::Bot => Self::Users,
            ChatKind::Group => Self::Groups,
            ChatKind::Channel => Self::Channels,
        }
    }
}

#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
struct One {
    /// `None` — настройка пришла раньше самого чата, и чей он, пока неизвестно.
    scope: Option<Scope>,
    /// Свой срок; `None` — как в общей настройке, 0 — звук включён вопреки ей.
    own: Option<i32>,
    /// Что в последний раз сообщили наружу.
    muted: bool,
}

/// Как сообщать о сообщениях чата, у которого есть звук.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Manner {
    /// Окошко без звука и без мигания.
    pub silent: bool,
    /// Текст сообщения в уведомлении не показывать.
    pub hidden: bool,
    /// Свой звук; `None` — обычный.
    pub tone: Option<i64>,
}

/// Каким звуком сообщать.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Tone {
    #[default]
    Default,
    None,
    /// Звук, который есть только на телефоне: здесь вместо него обычный.
    Local(String, String),
    /// Загруженный в Telegram, по его номеру.
    Ringtone(i64),
}

impl Tone {
    pub fn read(sound: &tl::enums::NotificationSound) -> Self {
        use tl::enums::NotificationSound as S;
        match sound {
            S::Default => Self::Default,
            S::None => Self::None,
            S::Local(x) => Self::Local(x.title.clone(), x.data.clone()),
            S::Ringtone(x) => Self::Ringtone(x.id),
        }
    }

    pub fn raw(&self) -> tl::enums::NotificationSound {
        use tl::enums::NotificationSound as S;
        match self {
            Self::Default => S::Default,
            Self::None => S::None,
            Self::Local(title, data) => tl::types::NotificationSoundLocal { title: title.clone(), data: data.clone() }.into(),
            Self::Ringtone(id) => tl::types::NotificationSoundRingtone { id: *id }.into(),
        }
    }
}

/// То же, как это хранит Telegram; `None` — не задано, действует общая настройка.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Wish {
    silent: Option<bool>,
    hidden: Option<bool>,
    tone: Option<Tone>,
}

impl Wish {
    fn of(s: &tl::types::PeerNotifySettings) -> Self {
        // Приложения для компьютера смотрят на «прочий» звук.
        Self { silent: s.silent, hidden: s.show_previews.map(|show| !show), tone: s.other_sound.as_ref().map(Tone::read) }
    }
}

/// Общая настройка личных чатов, групп или каналов, как её показывает окно.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shared {
    pub until: i32,
    pub previews: bool,
    pub tone: Tone,
}

/// Всё, что задано у чата или общей настройки, для отправки обратно: что не прислать,
/// то Telegram сбросит.
pub fn whole(s: tl::types::PeerNotifySettings) -> tl::types::InputPeerNotifySettings {
    tl::types::InputPeerNotifySettings {
        show_previews: s.show_previews,
        silent: s.silent,
        mute_until: s.mute_until,
        sound: s.other_sound,
        stories_muted: s.stories_muted,
        stories_hide_sender: s.stories_hide_sender,
        stories_sound: s.stories_other_sound,
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Rules {
    users: i32,
    groups: i32,
    channels: i32,
    chats: HashMap<i64, One>,
    /// Общие пожелания для личных чатов, групп и каналов и отдельные у чатов.
    shared_wishes: [Wish; 3],
    wishes: HashMap<i64, Wish>,
}

impl Rules {
    fn muted_at(&self, one: &One, now: i64) -> bool {
        let shared = match one.scope {
            Some(Scope::Users) => self.users,
            Some(Scope::Groups) => self.groups,
            Some(Scope::Channels) => self.channels,
            None => 0,
        };
        i64::from(one.own.unwrap_or(shared)) > now
    }

    /// Запоминает, как сообщать о чате.
    pub fn wish(&mut self, chat: i64, settings: &tl::types::PeerNotifySettings) {
        let wish = Wish::of(settings);
        if wish == Wish::default() {
            self.wishes.remove(&chat);
        } else {
            self.wishes.insert(chat, wish);
        }
    }

    pub fn wish_shared(&mut self, scope: Scope, settings: &tl::types::PeerNotifySettings) {
        self.shared_wishes[scope as usize] = Wish::of(settings);
    }

    pub fn manner(&self, chat: i64) -> Manner {
        let own = self.wishes.get(&chat).cloned().unwrap_or_default();
        let shared = self.chats.get(&chat).and_then(|one| one.scope).map(|s| self.shared_wishes[s as usize].clone()).unwrap_or_default();
        let tone = own.tone.or(shared.tone).unwrap_or_default();
        Manner {
            silent: own.silent.or(shared.silent).unwrap_or(false) || tone == Tone::None,
            hidden: own.hidden.or(shared.hidden).unwrap_or(false),
            tone: if let Tone::Ringtone(id) = tone { Some(id) } else { None },
        }
    }

    pub fn forget_own(&mut self) {
        self.wishes.clear();
        self.chats.values_mut().for_each(|one| one.own = None);
    }

    pub fn shown(&self, scope: Scope) -> Shared {
        let wish = &self.shared_wishes[scope as usize];
        let until = match scope {
            Scope::Users => self.users,
            Scope::Groups => self.groups,
            Scope::Channels => self.channels,
        };
        Shared { until, previews: !wish.hidden.unwrap_or(false), tone: if wish.silent == Some(true) { Tone::None } else { wish.tone.clone().unwrap_or_default() } }
    }

    fn put(&mut self, chat: i64, mut one: One, now: i64) -> bool {
        one.muted = self.muted_at(&one, now);
        self.chats.insert(chat, one);
        one.muted
    }

    /// Чат из списка вместе с его настройкой. Возвращает, без звука ли он.
    pub fn listed(&mut self, chat: i64, scope: Scope, own: Option<i32>, now: i64) -> bool {
        self.put(chat, One { scope: Some(scope), own, muted: false }, now)
    }

    /// Сообщение из чата. Если чат ещё не встречался, заводит его по общей настройке
    /// и возвращает, без звука ли он.
    pub fn newcomer(&mut self, chat: i64, scope: Scope, now: i64) -> Option<bool> {
        let mut one = self.chats.get(&chat).copied().unwrap_or_default();
        if one.scope.is_some() {
            return None;
        }
        one.scope = Some(scope);
        Some(self.put(chat, one, now))
    }

    /// Свою настройку чата поменяли: здесь или на другом устройстве.
    pub fn set_own(&mut self, chat: i64, own: Option<i32>, now: i64) -> bool {
        let mut one = self.chats.get(&chat).copied().unwrap_or_default();
        one.own = own;
        self.put(chat, one, now)
    }

    pub fn set_shared(&mut self, scope: Scope, until: Option<i32>) {
        let slot = match scope {
            Scope::Users => &mut self.users,
            Scope::Groups => &mut self.groups,
            Scope::Channels => &mut self.channels,
        };
        *slot = until.unwrap_or(0);
    }

    /// Общая настройка целиком: срок и то, как сообщать.
    pub fn shared(&mut self, scope: Scope, s: &tl::types::PeerNotifySettings) {
        self.set_shared(scope, s.mute_until);
        self.wish_shared(scope, s);
    }

    /// Все известные чаты и без звука ли они: кэш списка мог от этого отстать.
    pub fn all(&self, now: i64) -> Vec<(i64, bool)> {
        self.chats.iter().map(|(chat, one)| (*chat, self.muted_at(one, now))).collect()
    }

    /// У кого звук переменился с прошлого раза: сменили общую настройку или кончился срок.
    pub fn changes(&mut self, now: i64) -> Vec<(i64, bool)> {
        let changed: Vec<(i64, bool)> =
            self.chats.iter().map(|(chat, one)| (*chat, self.muted_at(one, now), one.muted)).filter(|(_, is, was)| is != was).map(|(chat, is, _)| (chat, is)).collect();
        for (chat, muted) in &changed {
            if let Some(one) = self.chats.get_mut(chat) {
                one.muted = *muted;
            }
        }
        changed
    }

    /// Обновление о настройках уведомлений. `None` — обновление не о них.
    pub fn apply(&mut self, update: &tl::enums::Update, now: i64) -> Option<Vec<(i64, bool)>> {
        use tl::enums::NotifyPeer as P;
        let tl::enums::Update::NotifySettings(x) = update else { return None };
        let tl::enums::PeerNotifySettings::Settings(s) = &x.notify_settings;
        match &x.peer {
            P::Peer(p) => {
                let chat = match &p.peer {
                    tl::enums::Peer::User(x) => PeerId::user_unchecked(x.user_id),
                    tl::enums::Peer::Chat(x) => PeerId::chat_unchecked(x.chat_id),
                    tl::enums::Peer::Channel(x) => PeerId::channel_unchecked(x.channel_id),
                }
                .bot_api_dialog_id_unchecked();
                self.wish(chat, s);
                let muted = self.set_own(chat, s.mute_until, now);
                // Сообщаем и без перемены: окно могло узнать о звуке из старого кэша.
                return Some(vec![(chat, muted)]);
            }
            P::NotifyUsers => self.shared(Scope::Users, s),
            P::NotifyChats => self.shared(Scope::Groups, s),
            P::NotifyBroadcasts => self.shared(Scope::Channels, s),
            // Отдельные темы форума пока не различаем.
            _ => return None,
        }
        Some(self.changes(now))
    }
}

#[cfg(test)]
mod tests {
    use super::{Manner, Rules, Scope, tl};

    const NOW: i64 = 1000;

    fn update(peer: tl::enums::NotifyPeer, mute_until: Option<i32>) -> tl::enums::Update {
        let settings = tl::types::PeerNotifySettings {
            show_previews: None,
            silent: None,
            mute_until,
            ios_sound: None,
            android_sound: None,
            other_sound: None,
            stories_muted: None,
            stories_hide_sender: None,
            stories_ios_sound: None,
            stories_android_sound: None,
            stories_other_sound: None,
        };
        tl::types::UpdateNotifySettings { peer, notify_settings: settings.into() }.into()
    }

    #[test]
    fn a_chat_follows_the_shared_setting_until_it_has_its_own() {
        let mut r = Rules::default();
        r.set_shared(Scope::Channels, Some(i32::MAX));
        assert!(r.listed(-1, Scope::Channels, None, NOW), "каналы заглушены все разом");
        assert!(!r.listed(-2, Scope::Channels, Some(0), NOW), "исключение: этот канал со звуком");
        assert!(!r.listed(-3, Scope::Groups, None, NOW), "группы настроены отдельно");
        assert!(r.listed(5, Scope::Users, Some(i32::MAX), NOW));
    }

    #[test]
    fn a_shared_setting_changed_elsewhere_reaches_every_chat() {
        let mut r = Rules::default();
        r.listed(-1, Scope::Channels, None, NOW);
        r.listed(-2, Scope::Channels, Some(0), NOW);
        r.listed(7, Scope::Users, None, NOW);
        let off = update(tl::enums::NotifyPeer::NotifyBroadcasts, Some(i32::MAX));
        assert_eq!(r.apply(&off, NOW), Some(vec![(-1, true)]));
        let on = update(tl::enums::NotifyPeer::NotifyBroadcasts, Some(0));
        assert_eq!(r.apply(&on, NOW), Some(vec![(-1, false)]));
    }

    #[test]
    fn silence_and_hidden_text_follow_the_shared_setting_too() {
        let settings = |show_previews, silent, other_sound| tl::types::PeerNotifySettings {
            show_previews,
            silent,
            mute_until: None,
            ios_sound: None,
            android_sound: None,
            other_sound,
            stories_muted: None,
            stories_hide_sender: None,
            stories_ios_sound: None,
            stories_android_sound: None,
            stories_other_sound: None,
        };
        let mut r = Rules::default();
        r.listed(1, Scope::Users, None, NOW);
        r.listed(-2, Scope::Groups, None, NOW);
        assert_eq!(r.manner(1), Manner::default());
        r.shared(Scope::Users, &settings(Some(false), None, None));
        assert_eq!(r.manner(1), Manner { hidden: true, ..Default::default() });
        assert_eq!(r.manner(-2), Manner::default(), "группы настроены отдельно");
        // Своя настройка чата важнее общей.
        r.wish(1, &settings(Some(true), Some(true), None));
        assert_eq!(r.manner(1), Manner { silent: true, ..Default::default() });
        r.wish(1, &settings(None, None, Some(tl::enums::NotificationSound::None)));
        assert_eq!(r.manner(1), Manner { silent: true, hidden: true, tone: None });
        // Свой звук — номер загруженного в Telegram; звук чата важнее тишины у всех.
        let ring = |id| Some(tl::enums::NotificationSound::Ringtone(tl::types::NotificationSoundRingtone { id }));
        r.shared(Scope::Groups, &settings(None, None, Some(tl::enums::NotificationSound::None)));
        assert!(r.manner(-2).silent && r.shown(Scope::Groups).tone == super::Tone::None);
        r.wish(-2, &settings(None, None, ring(9)));
        assert_eq!(r.manner(-2), Manner { tone: Some(9), ..Default::default() });
        let kept: Rules = serde_json::from_slice(&serde_json::to_vec(&r).unwrap()).unwrap();
        assert_eq!(kept.manner(1), r.manner(1));
    }

    #[test]
    fn a_timed_mute_ends_by_the_clock() {
        let mut r = Rules::default();
        assert!(r.listed(-1, Scope::Channels, Some(2000), NOW));
        assert!(r.changes(1999).is_empty());
        assert_eq!(r.changes(2000), [(-1, false)]);
        assert!(r.changes(2001).is_empty());
    }

    #[test]
    fn a_new_chat_gets_the_shared_setting_once() {
        let mut r = Rules::default();
        r.set_shared(Scope::Channels, Some(i32::MAX));
        assert_eq!(r.newcomer(-9, Scope::Channels, NOW), Some(true));
        assert_eq!(r.newcomer(-9, Scope::Channels, NOW), None);
    }
}
