//! Поиск по настройкам: поле над разделами, список найденного вместо них. Нажатие открывает
//! раздел или страницу, прокручивает к нужной строке и ненадолго её подсвечивает.

use std::time::Duration;

use super::touch::Touch as _;
use gpui_kit::{
    component::input::{InputEvent, InputState},
    *,
};

use super::{Cielgram, account::Page, mac, settings_view::{SECTIONS, Sub}};
use crate::{
    account::Key,
    lang::tr,
    notify::Scope,
    theme::{self, c},
};

/// Сколько строка остаётся подсвеченной.
const LIT: Duration = Duration::from_millis(2500);

/// Куда ведёт найденное, кроме самого раздела.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum To {
    /// Строка на странице раздела.
    Here,
    /// Страница раздела и те, что лежат под ней.
    Sub(&'static [Sub]),
    Account(Page),
}

/// Одна находка: названия ровно как на экране — по ним строка и подсвечивается.
pub(super) struct Item {
    pub ru: &'static str,
    pub en: &'static str,
    /// Номер раздела в `SECTIONS`.
    pub section: usize,
    pub to: To,
    /// Другие слова, по которым это ищут.
    pub words: &'static str,
}

const fn item(section: usize, to: To, ru: &'static str, en: &'static str, words: &'static str) -> Item {
    Item { ru, en, section, to, words }
}

const GENERAL: usize = 0;
const ALERTS: usize = 1;
const PRIVACY: usize = 2;
const DATA: usize = 3;
const PROXY: usize = 4;
const CIEL: usize = 5;
const CUSTOM: usize = 6;
const CHATS: usize = 7;
const FOLDERS: usize = 8;

const POPUP: To = To::Sub(&[Sub::Popup]);
const GHOST: To = To::Sub(&[Sub::Ghost]);
const FILTERS: To = To::Sub(&[Sub::Filters]);
const MENU: To = To::Sub(&[Sub::MessageMenu]);
const FIELD: To = To::Sub(&[Sub::Field]);
const QUICK: To = To::Sub(&[Sub::Quick]);
const MARKS: To = To::Sub(&[Sub::Marks]);
const LOCK: To = To::Sub(&[Sub::Lock]);
const HERE: To = To::Here;

const fn key(key: Key, ru: &'static str, en: &'static str, words: &'static str) -> Item {
    item(PRIVACY, To::Account(Page::Key(key)), ru, en, words)
}

#[rustfmt::skip]
pub(super) const ITEMS: &[Item] = &[
    // Основные
    item(GENERAL, HERE, "Значок в трее", "Tray icon", ""),
    item(GENERAL, HERE, "Сворачивать в трей", "Close to tray", "закрытие крестик minimize"),
    item(GENERAL, HERE, "Запускать вместе с Windows", "Start with Windows", "автозапуск autostart автозагрузка"),
    item(GENERAL, HERE, "Открывать ссылки tg://", "Open tg:// links", ""),
    item(GENERAL, HERE, "Имя открытого чата", "Name of the open chat", "заголовок окна window title"),
    item(GENERAL, HERE, "Число непрочитанных", "Unread count", "заголовок окна window title"),
    item(GENERAL, HERE, "Истории", "Stories", "сторис"),
    item(GENERAL, HERE, "Язык интерфейса", "Interface language", "русский английский russian english"),
    item(GENERAL, HERE, "Переводить на", "Translate into", "язык перевода translation language"),
    item(GENERAL, HERE, "Проверять обновления", "Check for updates", "версия сборка version build"),
    item(GENERAL, HERE, "Анимации интерфейса", "Interface animations", ""),
    item(GENERAL, HERE, "Анимированные стикеры", "Animated stickers", ""),
    item(GENERAL, HERE, "Анимированные эмодзи", "Animated emoji", "смайлы"),
    item(GENERAL, HERE, "GIF играют сами", "Autoplay GIFs", "гифки автовоспроизведение"),
    item(GENERAL, HERE, "Сбросить настройки", "Reset settings", ""),

    // Уведомления
    item(ALERTS, HERE, "Показывать уведомления", "Desktop notifications", "выключить отключить"),
    item(ALERTS, HERE, "Мигание на панели задач", "Flash the taskbar icon", "мигать"),
    item(ALERTS, HERE, "Звук", "Allow sound", "уведомлений выключить"),
    item(ALERTS, HERE, "Звук сообщения", "Message sound", "мелодия рингтон ringtone уведомления"),
    item(ALERTS, HERE, "Громкость", "Volume", "звук"),
    item(ALERTS, HERE, "Вид и место окошек", "Popup look and place", "всплывающие уведомления"),
    item(ALERTS, POPUP, "Что показывать", "What to show", "имя текст сообщения в уведомлении"),
    item(ALERTS, POPUP, "Место на экране", "Place on the screen", "угол corner"),
    item(ALERTS, POPUP, "Сколько окошек разом", "Popups at once", "количество уведомлений"),
    item(ALERTS, POPUP, "Поверх игр и видео на весь экран", "Over full-screen games and video", "полноэкранный fullscreen"),
    item(ALERTS, To::Sub(&[Sub::Scope(Scope::Users)]), "Личные чаты", "Private chats", "уведомления исключения"),
    item(ALERTS, To::Sub(&[Sub::Scope(Scope::Groups)]), "Группы", "Groups", "уведомления исключения"),
    item(ALERTS, To::Sub(&[Sub::Scope(Scope::Channels)]), "Каналы", "Channels", "уведомления исключения"),
    item(ALERTS, To::Sub(&[Sub::Reactions]), "Реакции", "Reactions", "уведомления о реакциях"),
    item(ALERTS, HERE, "Контакт теперь в Telegram", "Contact joined Telegram", "присоединился"),
    item(ALERTS, HERE, "Закреплённые сообщения", "Pinned messages", "закреп"),
    item(ALERTS, HERE, "Принимать звонки на этом компьютере", "Accept calls on this device", "вызовы"),
    item(ALERTS, HERE, "Показывать на значке", "Show on the icon", "счётчик непрочитанного badge"),
    item(ALERTS, HERE, "Считать чаты без звука", "Include muted chats", "счётчик badge"),
    item(ALERTS, HERE, "Считать сообщения, а не чаты", "Count unread messages", "счётчик badge"),
    item(ALERTS, HERE, "Чаты без звука в счётчиках папок", "Include muted chats in folder counters", ""),
    item(ALERTS, HERE, "Сбросить уведомления", "Reset notifications", ""),

    // Конфиденциальность
    item(PRIVACY, HERE, "Режим призрака", "Ghost mode", "невидимка"),
    item(PRIVACY, GHOST, "Прочтение сообщений", "Read receipts", "призрак галочки прочитано"),
    item(PRIVACY, GHOST, "Просмотр историй", "Story views", "призрак анонимно"),
    item(PRIVACY, GHOST, "«В сети»", "“Online”", "призрак онлайн статус"),
    item(PRIVACY, GHOST, "«Печатает…» и отправку файлов", "“Typing…” and file sending", "призрак набирает"),
    item(PRIVACY, GHOST, "Сразу уходить из сети", "Go offline at once", "призрак офлайн offline"),
    item(PRIVACY, GHOST, "Читать при ответе", "Read on interact", "призрак прочитано"),
    item(PRIVACY, GHOST, "Отправлять с задержкой", "Schedule messages", "призрак отложенные"),
    item(PRIVACY, GHOST, "Отправлять без звука", "Send without sound", "призрак silent"),
    item(PRIVACY, GHOST, "Спрашивать перед историями", "Ask before stories", "призрак"),
    item(PRIVACY, HERE, "Режим стримера", "Streamer mode", "скрыть окно запись экрана снимки скриншот"),
    item(PRIVACY, FILTERS, "Фильтры сообщений", "Message filters", "скрыть слова regex реклама"),
    item(PRIVACY, FILTERS, "Прятать сообщения заблокированных", "Hide messages from blocked users", "фильтры"),
    item(PRIVACY, To::Sub(&[Sub::Filters, Sub::Shadow]), "Скрытые люди", "Hidden people", "фильтры теневой бан"),
    item(PRIVACY, HERE, "Код-пароль", "Passcode lock", "пин pin блокировка пароль на программу"),
    item(PRIVACY, LOCK, "Закрывать, если не трогать компьютер", "Lock when the computer is idle for", "автоблокировка код-пароль"),
    item(PRIVACY, HERE, "Облачный пароль", "Two-step verification", "двухфакторная 2fa двухэтапная"),
    item(PRIVACY, HERE, "Автоудаление сообщений", "Auto-delete messages", "таймер самоудаление"),
    item(PRIVACY, HERE, "Сайты", "Websites", "авторизации вход через telegram"),
    item(PRIVACY, To::Account(Page::Devices), "Устройства", "Devices", "сеансы сессии sessions"),
    item(PRIVACY, To::Account(Page::Blocked), "Чёрный список", "Blocked users", "блокировка заблокированные бан"),
    key(Key::Phone, "Номер телефона", "Phone number", "кто видит приватность"),
    key(Key::LastSeen, "Время захода", "Last seen and online", "был в сети онлайн кто видит"),
    key(Key::Photo, "Фото профиля", "Profile photo", "аватарка кто видит"),
    key(Key::Forwards, "Ссылка при пересылке", "Forwarded messages", "приватность"),
    key(Key::Calls, "Звонки", "Calls", "кто может звонить приватность"),
    key(Key::Direct, "Звонки напрямую", "Peer-to-peer calls", "p2p ip адрес"),
    key(Key::Groups, "Группы и каналы", "Groups and channels", "приглашения кто может добавить"),
    key(Key::Voice, "Голосовые сообщения", "Voice messages", "кружки кто может присылать"),
    key(Key::About, "О себе", "Bio", "кто видит приватность"),
    key(Key::Birthday, "День рождения", "Date of birth", "кто видит приватность"),
    key(Key::Gifts, "Подарки в профиле", "Gifts on the profile", "приватность"),
    key(Key::Music, "Музыка в профиле", "Music on the profile", "приватность"),
    item(PRIVACY, HERE, "Скрывать время прочтения", "Hide read time", "premium"),
    item(PRIVACY, HERE, "Писать могут контакты и Premium", "Messages from contacts and Premium only", "незнакомцы спам"),
    item(PRIVACY, HERE, "Частые контакты", "Frequent contacts", ""),
    item(PRIVACY, HERE, "Удалить загруженные контакты", "Delete synced contacts", "телефонная книга"),
    item(PRIVACY, HERE, "Удалить данные об оплате и доставке", "Clear payment and shipping info", "карты адреса"),
    item(PRIVACY, HERE, "Удалить аккаунт, если не заходить", "Delete my account if away for", "самоуничтожение"),

    // Данные и память
    item(DATA, HERE, "Куда сохранять", "Download path", "папка загрузок скачивание downloads"),
    item(DATA, HERE, "Спрашивать папку для каждого файла", "Ask where to save each file", "загрузки скачивание"),
    item(DATA, HERE, "Фото и обложки видео", "Photos and video covers", "автозагрузка автоскачивание"),
    item(DATA, HERE, "GIF", "GIF", "гифки автозагрузка автоскачивание"),
    item(DATA, HERE, "Занято на диске", "Used space", "кэш cache очистить место память"),
    item(DATA, HERE, "Не больше", "Limit", "размер кэша cache"),
    item(DATA, HERE, "Хранить", "Keep for", "срок кэша cache"),
    item(DATA, HERE, "Сохранять удалённые сообщения", "Keep deleted messages", "антиудаление"),
    item(DATA, HERE, "Сохранять и в чатах с ботами", "Keep them in chats with bots too", "удалённые"),
    item(DATA, HERE, "Сохранять историю изменений", "Keep edit history", "отредактированные"),
    item(DATA, HERE, "Полупрозрачные удалённые", "Translucent deleted messages", ""),
    item(DATA, HERE, "Кэш переписок", "Chat cache", "очистить история"),

    // Прокси
    item(PROXY, HERE, "SOCKS5 · MTProxy", "SOCKS5 · MTProxy", "прокси proxy подключение обход"),

    // CielGram
    item(CIEL, HERE, "Подсказки в поле ввода", "Hints in the message field", "калькулятор валюта курс"),
    item(CIEL, HERE, "Кнопка перевода перед отправкой", "Translate button before sending", "переводчик"),
    item(CIEL, HERE, "Кто переводит", "Translator", "переводчик google яндекс"),
    item(CIEL, HERE, "Двойной щелчок по сообщению", "Double click on a message", "двойной клик лайк ответить"),
    item(CIEL, HERE, "Время с секундами", "Time with seconds", ""),
    item(CIEL, HERE, "Когда был(а) в сети", "Last seen", "онлайн статус"),
    item(CIEL, HERE, "Меню сообщения", "Message menu", "контекстное правый щелчок"),
    item(CIEL, MENU, "Полоса реакций", "Reactions panel", "меню сообщения"),
    item(CIEL, MENU, "Когда прочитано", "Read time", "меню сообщения"),
    item(CIEL, MENU, "Скрыть у себя", "Hide here", "меню сообщения"),
    item(CIEL, MENU, "Сообщения автора", "Messages by this sender", "меню сообщения"),
    item(CIEL, MENU, "Подробности", "Details", "меню сообщения id"),
    item(CIEL, MENU, "Повторить", "Repeat", "меню сообщения без автора"),
    item(CIEL, MENU, "Добавить фильтр", "Add a filter", "меню сообщения"),
    item(CIEL, MENU, "Снимок сообщения", "Message shot", "скриншот картинка"),
    item(CIEL, HERE, "Кнопки поля ввода", "Message field buttons", ""),
    item(CIEL, FIELD, "Скрепка", "Attach", "кнопка поля ввода вложения"),
    item(CIEL, FIELD, "Команды бота", "Bot commands", "кнопка поля ввода"),
    item(CIEL, FIELD, "Микрофон", "Microphone", "кнопка голосовые"),
    item(CIEL, FIELD, "Меню скрепки", "Attach menu", "открывать при наведении"),
    item(CIEL, FIELD, "Панель эмодзи", "Emoji panel", "открывать при наведении"),
    item(CIEL, HERE, "Общее меню и трей", "Main menu and tray", ""),
    item(CIEL, QUICK, "Прочитать всё", "Mark all as read", "меню прочитать все чаты"),
    item(CIEL, QUICK, "Меню значка в трее", "Tray icon menu", "призрак стример"),
    item(CIEL, HERE, "Пометки и ширина сообщений", "Message marks and width", ""),
    item(CIEL, MARKS, "Значки вместо слов", "Icons instead of words", "пометка удалено изменено"),
    item(CIEL, MARKS, "Сколько раз переслали", "Forward count", "пересылки"),
    item(CIEL, MARKS, "Ширина сообщений", "Message width", "широкие пузыри"),
    item(CIEL, HERE, "Скрыть реакции", "Hide reactions", "в каналах в группах"),
    item(CIEL, HERE, "Спрашивать перед отправкой", "Ask before sending", "подтверждение стикер гифка голосовое"),
    item(CIEL, HERE, "Не спрашивать перед ссылками", "Do not ask before links", ""),
    item(CIEL, HERE, "Чистить «залго»", "Filter zalgo", ""),
    item(CIEL, HERE, "Улучшать предпросмотр ссылок", "Improve link previews", "превью"),
    item(CIEL, HERE, "ID в профиле", "ID in the profile", "айди"),
    item(CIEL, HERE, "Кнопка внизу канала", "Button at the bottom of a channel", "обсуждение"),
    item(CIEL, HERE, "Быстрые кнопки администратора", "Quick admin shortcuts", "админ"),
    item(CIEL, HERE, "Убрать кнопку «Переслать» сбоку", "Hide the side share button", "поделиться"),
    item(CIEL, HERE, "Ответы без цвета", "Plain replies", "цитата"),
    item(CIEL, HERE, "Представляться Android", "Pretend to be Android", "мини-приложения mini apps"),
    item(CIEL, HERE, "Окно выше", "Taller window", "мини-приложения mini apps"),
    item(CIEL, HERE, "Окно шире", "Wider window", "мини-приложения mini apps"),

    // Кастомизация
    item(CUSTOM, HERE, "Тема", "Theme", "тёмная светлая ночная классика синяя чёрная графит аврора ciel dark light night tinted aurora"),
    item(CUSTOM, HERE, "Liquid Glass", "Liquid Glass", "стекло панели прозрачность macos glass эффект"),
    item(CUSTOM, HERE, "Загрузить тему из файла", "Load a theme from a file", "tdesktop палитра своя кастомная palette custom"),
    item(CUSTOM, HERE, "Светлая и тёмная как в Windows", "Light and dark as in Windows", "тема авто ночной режим"),
    item(CUSTOM, HERE, "Цвет акцента", "Accent colour", "color"),
    item(CUSTOM, HERE, "Цвет акцента из Windows", "Accent colour from Windows", "системный system"),
    item(CUSTOM, HERE, "Размер шрифта", "Font size", "текст крупнее мельче масштаб"),
    item(CUSTOM, HERE, "Фон переписки", "Chat background", "обои wallpaper картинка"),
    item(CUSTOM, HERE, "Плотность", "Density", "список чатов компактный"),
    item(CUSTOM, HERE, "Скругление аватарок", "Avatar corners", "форма круглые квадратные"),
    item(CUSTOM, HERE, "Скругление сообщений", "Message corners", "форма пузыри"),
    item(CUSTOM, HERE, "Хвостик у сообщений", "Message tail", "пузыри"),
    item(CUSTOM, HERE, "Значки", "Icons", "иконки набор тонкие жирные"),
    item(CUSTOM, HERE, "Пружинные анимации", "Spring animations", "отскок"),
    item(CUSTOM, HERE, "Папки без счётчиков", "Hide folder counters", ""),
    item(CUSTOM, HERE, "Убрать «Все чаты»", "Hide “All Chats”", "папки"),
    item(CUSTOM, HERE, "Без счётчика на значке программы", "Hide the app icon badge", ""),
    item(CUSTOM, HERE, "Значок программы", "App icon", "иконка"),
    item(CUSTOM, HERE, "Одинаковые аватарки у групп с темами", "Same avatar corners for forums", "форумы"),
    item(CUSTOM, HERE, "Переключатели Material", "Material switches", "android"),
    item(CUSTOM, HERE, "Шрифт кода", "Code font", "моноширинный mono"),

    // Чаты
    item(CHATS, HERE, "Отправлять по", "Send with", "enter ctrl перенос строки"),
    item(CHATS, HERE, "Смайлики в эмодзи", "Replace emoticons", "замена"),
    item(CHATS, HERE, "Подсказывать эмодзи", "Suggest emoji", ""),
    item(CHATS, HERE, "Предлагать стикеры", "Suggest stickers", ""),
    item(CHATS, HERE, "Крупные эмодзи", "Large emoji", "большие"),
    item(CHATS, HERE, "Быстрая реакция", "Quick reaction", "лайк двойной щелчок"),
    item(CHATS, HERE, "Не возвращать из архива", "Keep chats archived", "архив"),
    item(CHATS, HERE, "То же для чатов из папок", "Keep chats from folders archived", "архив"),
    item(CHATS, HERE, "Незнакомых сразу в архив", "Archive and mute new chats", "спам архив"),
    item(CHATS, HERE, "Показывать материалы 18+", "Show 18+ content", "sensitive"),
    item(CHATS, HERE, "Удалить все черновики", "Delete all drafts", ""),

    // Папки
    item(FOLDERS, HERE, "Создать папку", "New folder", "папки чатов"),
    item(FOLDERS, HERE, "Готовые папки", "Recommended folders", "папки"),
];

/// Приводит строку к виду для сравнения: без регистра и без разницы между «е» и «ё».
fn plain(text: &str) -> String {
    text.to_lowercase().replace('ё', "е")
}

/// Номера находок: сначала те, что называются так же, как спрошено.
/// Каждое слово запроса должно где-то встретиться; искать можно на обоих языках.
pub(super) fn find(query: &str) -> Vec<usize> {
    let query = plain(query);
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(u8, usize)> = ITEMS
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            let (.., ru, en) = SECTIONS[item.section];
            let names = [plain(item.ru), plain(item.en)];
            let all = plain(&format!("{} {} {} {ru} {en}", item.ru, item.en, item.words));
            words.iter().all(|w| all.contains(w)).then(|| {
                let rank = if names.iter().any(|n| n.starts_with(query.trim())) {
                    0
                } else if words.iter().all(|w| names.iter().any(|n| n.contains(w))) {
                    1
                } else {
                    2
                };
                (rank, i)
            })
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, i)| i).collect()
}

/// Где лежит найденное: «Уведомления › Вид и место окошек».
fn whereabouts(item: &Item) -> String {
    let (.., ru, en) = SECTIONS[item.section];
    let mut path = tr(ru, en).to_string();
    let page = match item.to {
        To::Here => None,
        To::Sub(subs) => subs.last().and_then(|sub| match sub {
            Sub::Popup => Some(tr("Окошки", "Popups")),
            Sub::Ghost => Some(tr("Режим призрака", "Ghost mode")),
            Sub::Filters => Some(tr("Фильтры", "Filters")),
            Sub::MessageMenu => Some(tr("Меню сообщения", "Message menu")),
            Sub::Field => Some(tr("Кнопки поля ввода", "Message field buttons")),
            Sub::Quick => Some(tr("Общее меню и трей", "Main menu and tray")),
            Sub::Marks => Some(tr("Пометки и ширина", "Marks and width")),
            Sub::Lock => Some(tr("Код-пароль", "Passcode lock")),
            _ => None,
        }),
        To::Account(_) => None,
    };
    if let Some(page) = page {
        path = format!("{path} › {page}");
    }
    path
}

pub(super) struct Finder {
    pub input: Entity<InputState>,
}

impl Finder {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Cielgram>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(&input, window, |this: &mut Cielgram, input, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. })
                && let Some(first) = find(&input.read(cx).value()).first()
            {
                this.open_found(*first, cx);
            }
            cx.notify();
        })
        .detach();
        Self { input }
    }
}

impl Cielgram {
    /// Открывает место находки и подсвечивает строку.
    pub(super) fn open_found(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(item) = ITEMS.get(index) else { return };
        self.settings_section = item.section;
        self.settings_scroll[0].set_offset(Point::default());
        self.settings_sub.clear();
        self.settings_jumped = false;
        self.me.open = false;
        self.account.page = None;
        match item.to {
            To::Here => {}
            // Через `open_sub`: страницы спрашивают свои значения при открытии.
            To::Sub(subs) => subs.iter().for_each(|sub| self.open_sub(*sub, cx)),
            To::Account(page) => self.load_account_page(page, cx),
        }
        // Сама страница вместо строки на ней — подсвечивать нечего.
        self.spot = match item.to {
            To::Account(_) => None,
            _ => Some(mac::Spot::new(tr(item.ru, item.en))),
        };
        if let Some(spot) = &self.spot {
            let id = spot.id();
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(LIT).await;
                this.update(cx, |this, cx| {
                    if this.spot.as_ref().is_some_and(|s| s.id() == id) {
                        this.spot = None;
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    /// Esc при набранном запросе сперва очищает его.
    pub(super) fn find_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let used = self.settings_open && !self.finder.input.read(cx).value().is_empty();
        if used {
            self.finder.input.update(cx, |s, cx| s.set_value("", window, cx));
            cx.notify();
        }
        used
    }

    /// Список найденного на месте разделов.
    pub(super) fn setting_rows(&self, query: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let found = find(query);
        if found.is_empty() {
            return vec![mac::note(tr("Ничего не найдено", "Nothing found")).into_any_element()];
        }
        found
            .into_iter()
            .map(|index| {
                let item = &ITEMS[index];
                let (icon, tile, ..) = SECTIONS[item.section];
                let tile = if theme::tinted() { theme::out_bg() } else { tile };
                let ink = if theme::tinted() { theme::OUT_FG } else { 0xffffff };
                div()
                    .id(("found", index))
                    .mx(px(12.))
                    .px(px(12.))
                    .py_1p5()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .rounded(px(theme::R_BOX))
                    .cursor_pointer()
                    .wash(c(theme::DIALOG_OVER))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_found(index, cx)))
                    .child(div().size(px(24.)).flex_none().flex().items_center().justify_center().rounded(px(6.)).bg(c(tile)).child(mac::icon(icon, 16., ink)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_size(theme::text(theme::T_SETTING)).child(tr(item.ru, item.en)))
                            .child(div().truncate().text_size(theme::text(12.)).text_color(c(theme::SUB)).child(whereabouts(item))),
                    )
                    .into_any_element()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(query: &str) -> Vec<&'static str> {
        find(query).into_iter().map(|i| ITEMS[i].ru).collect()
    }

    #[::core::prelude::v1::test]
    fn finds_by_either_language_and_other_words() {
        assert_eq!(names("громк").first(), Some(&"Громкость"));
        assert_eq!(names("Volume").first(), Some(&"Громкость"));
        assert!(names("автозапуск").contains(&"Запускать вместе с Windows"));
        // «ё» и «е» — одна буква, порядок слов не важен.
        assert!(names("счетчик папок").contains(&"Чаты без звука в счётчиках папок"));
        // Запрос заглавными и по названию раздела.
        assert_eq!(names("ЯЗЫК ИНТЕРФЕЙСА"), ["Язык интерфейса"]);
        assert!(names("папка загрузок").contains(&"Куда сохранять"));
        assert!(names("облачный пароль").contains(&"Облачный пароль"));
        assert!(names("   ").is_empty());
        assert!(names("такой настройки нет").is_empty());
    }

    /// Названия должны совпадать с надписями на экране: по ним строка подсвечивается.
    #[::core::prelude::v1::test]
    fn every_name_is_written_on_some_page() {
        let pages = [
            include_str!("settings_view.rs"),
            include_str!("options.rs"),
            include_str!("tweaks.rs"),
            include_str!("alerts.rs"),
            include_str!("extras.rs"),
            include_str!("look.rs"),
            include_str!("themes.rs"),
            include_str!("ghost_view.rs"),
            include_str!("safety.rs"),
            include_str!("folders.rs"),
            include_str!("filters.rs"),
            include_str!("account.rs"),
            include_str!("../account.rs"),
        ]
        .concat();
        for item in ITEMS {
            let own = format!("tr(\"{}\", \"{}\")", item.ru, item.en);
            // Названия, одинаковые на обоих языках, пишутся без `tr`.
            let same = item.ru == item.en && pages.contains(&format!("\"{}\"", item.ru));
            assert!(same || pages.contains(&own), "{own}");
        }
    }
}
