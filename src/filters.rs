//! Фильтры сообщений: прячут у себя то, что подходит под слова или шаблоны пользователя,
//! и всё от заблокированных или тихо скрытых авторов.
//! Слово ищется как часть текста, `/шаблон/` — регулярное выражение.

use crate::lang::tr;
use crate::model::{Msg, SpanKind};
use std::{
    collections::{BTreeSet, HashSet},
    path::PathBuf,
};

use regex::{Regex, RegexBuilder};

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Filter {
    /// Постоянный номер: по нему фильтр узнаётся при переносе и в исключениях.
    #[serde(default)]
    pub id: String,
    pub pattern: String,
    /// `None` — для всех чатов.
    #[serde(default)]
    pub chat: Option<i64>,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "yes")]
    pub any_case: bool,
    /// Прятать то, что под шаблон НЕ подходит.
    #[serde(default)]
    pub reversed: bool,
}

impl Filter {
    pub fn new(pattern: &str, chat: Option<i64>) -> Self {
        Self { id: new_id(), pattern: pattern.trim().to_string(), chat, enabled: true, any_case: true, reversed: false }
    }

    fn same(&self, other: &Self) -> bool {
        (&self.pattern, self.chat, self.any_case, self.reversed) == (&other.pattern, other.chat, other.any_case, other.reversed)
    }

    fn compile(&self) -> Result<Regex, &'static str> {
        if self.pattern.is_empty() {
            return Err(tr("Введите слово или /шаблон/", "Type a word or a /pattern/"));
        }
        let source = expression(&self.pattern).map_or_else(|| regex::escape(&self.pattern), str::to_string);
        let built = RegexBuilder::new(&source).case_insensitive(self.any_case).multi_line(true).size_limit(1 << 20).build();
        let built = built.map_err(|_| tr("Шаблон между / не разобран или слишком сложный", "The pattern between / / is invalid or too complex"))?;
        // Шаблон, подходящий к пустой строке, спрятал бы все сообщения.
        if built.is_match("") && !self.reversed {
            return Err(tr("Такой фильтр спрятал бы всё подряд", "This filter would hide everything"));
        }
        Ok(built)
    }
}

/// Выражение между косыми чертами; `None` — обычное слово.
fn expression(pattern: &str) -> Option<&str> {
    pattern.strip_prefix('/').and_then(|p| p.strip_suffix('/')).filter(|p| !p.is_empty())
}

fn yes() -> bool {
    true
}

/// Случайный номер в виде UUID, как в файлах AyuGram.
fn new_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let part = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    let hex = format!("{:016x}{:016x}", part(), part());
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// Кого скрыли тихо: ему об этом ничего не сообщается.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Shadow {
    pub id: i64,
    #[serde(default)]
    pub name: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Stored {
    enabled: bool,
    /// Действовать не только в каналах, но и в чатах.
    in_chats: bool,
    from_blocked: bool,
    filters: Vec<Filter>,
    /// Где общий фильтр не действует: чат и номер фильтра.
    exclusions: BTreeSet<(i64, String)>,
    shadow: Vec<Shadow>,
}

impl Default for Stored {
    fn default() -> Self {
        Self { enabled: true, in_chats: true, from_blocked: false, filters: Vec::new(), exclusions: BTreeSet::new(), shadow: Vec::new() }
    }
}

/// Раньше в файле лежал просто список.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum AnyFile {
    Old(Vec<Filter>),
    New(Stored),
}

pub struct Filters {
    pub enabled: bool,
    pub in_chats: bool,
    pub from_blocked: bool,
    list: Vec<(Filter, Regex)>,
    exclusions: BTreeSet<(i64, String)>,
    shadow: Vec<Shadow>,
    /// Заблокированные в Telegram и каналы: знает только окно.
    blocked: HashSet<i64>,
    channels: HashSet<i64>,
    /// Скрытые сообщения, которые попросили показать: до перезапуска.
    shown: HashSet<(i64, i32)>,
    /// Чаты, где попросили показать всё скрытое.
    file: Option<PathBuf>,
}

impl Default for Filters {
    fn default() -> Self {
        Self::from(Stored::default(), None)
    }
}

impl Filters {
    pub fn load(file: Option<PathBuf>) -> Self {
        let read = file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok());
        let stored = match read {
            Some(AnyFile::New(s)) => s,
            Some(AnyFile::Old(filters)) => Stored { filters, ..Default::default() },
            None => Stored::default(),
        };
        Self::from(stored, file)
    }

    fn from(stored: Stored, file: Option<PathBuf>) -> Self {
        let list = stored
            .filters
            .into_iter()
            .filter_map(|mut f| {
                if f.id.is_empty() {
                    f.id = new_id();
                }
                f.compile().ok().map(|r| (f, r))
            })
            .collect();
        Self {
            enabled: stored.enabled,
            in_chats: stored.in_chats,
            from_blocked: stored.from_blocked,
            list,
            exclusions: stored.exclusions,
            shadow: stored.shadow,
            blocked: HashSet::new(),
            channels: HashSet::new(),
            shown: HashSet::new(),
            file,
        }
    }

    pub fn save(&self) {
        let Some(file) = &self.file else { return };
        let stored = Stored {
            enabled: self.enabled,
            in_chats: self.in_chats,
            from_blocked: self.from_blocked,
            filters: self.list.iter().map(|(f, _)| f.clone()).collect(),
            exclusions: self.exclusions.clone(),
            shadow: self.shadow.clone(),
        };
        if let Ok(bytes) = serde_json::to_vec_pretty(&stored) {
            if let Some(parent) = file.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = crate::atomic::write(file, bytes);
        }
    }

    pub fn list(&self) -> impl Iterator<Item = &Filter> {
        self.list.iter().map(|(f, _)| f)
    }

    pub fn add(&mut self, filter: Filter) -> Result<(), &'static str> {
        let regex = filter.compile()?;
        if self.list().any(|f| f.same(&filter)) {
            return Err(tr("Такой фильтр уже есть", "This filter already exists"));
        }
        self.list.push((filter, regex));
        self.changed();
        Ok(())
    }

    /// Меняет фильтр с тем же номером.
    pub fn edit(&mut self, filter: Filter) -> Result<(), &'static str> {
        let regex = filter.compile()?;
        if let Some(slot) = self.list.iter_mut().find(|(f, _)| f.id == filter.id) {
            *slot = (filter, regex);
        }
        self.changed();
        Ok(())
    }

    pub fn remove(&mut self, id: &str) {
        self.list.retain(|(f, _)| f.id != id);
        self.exclusions.retain(|(_, f)| f != id);
        self.changed();
    }

    pub fn clear(&mut self) {
        self.list.clear();
        self.exclusions.clear();
        self.changed();
    }

    /// Новое правило действует и на то, что раньше попросили показать.
    pub fn changed(&mut self) {
        self.shown.clear();
        self.save();
    }

    pub fn excluded(&self, chat: i64, id: &str) -> bool {
        self.exclusions.contains(&(chat, id.to_string()))
    }

    pub fn exclude(&mut self, chat: i64, id: &str, on: bool) {
        let key = (chat, id.to_string());
        if on {
            self.exclusions.insert(key);
        } else {
            self.exclusions.remove(&key);
        }
        self.changed();
    }

    pub fn shadow(&self) -> &[Shadow] {
        &self.shadow
    }

    pub fn shadowed(&self, id: i64) -> bool {
        self.shadow.iter().any(|s| s.id == id)
    }

    pub fn set_shadow(&mut self, id: i64, name: &str, on: bool) {
        self.shadow.retain(|s| s.id != id);
        if on {
            self.shadow.push(Shadow { id, name: name.to_string() });
        }
        self.changed();
    }

    pub fn set_channels(&mut self, channels: HashSet<i64>) {
        self.channels = channels;
    }

    pub fn add_channel(&mut self, chat: i64) {
        self.channels.insert(chat);
    }

    pub fn set_blocked(&mut self, blocked: HashSet<i64>) {
        self.blocked = blocked;
    }

    /// Подходит ли текст из этого чата под какой-нибудь фильтр.
    pub fn matches(&self, chat: i64, text: &str) -> bool {
        if text.is_empty() || !self.enabled || (!self.in_chats && !self.channels.contains(&chat)) {
            return false;
        }
        self.list.iter().any(|(f, r)| {
            f.enabled
                && match f.chat {
                    Some(own) => own == chat,
                    None => !self.excluded(chat, &f.id),
                }
                && r.is_match(text) != f.reversed
        })
    }

    /// Автор скрыт тихо или, если так выбрано, заблокирован. Переписки с ним самим это не касается.
    fn from_hidden(&self, m: &Msg) -> bool {
        let hidden = |id: i64| id != 0 && (self.shadowed(id) || (self.from_blocked && self.blocked.contains(&id)));
        self.enabled && ((m.sender_id != m.chat_id && hidden(m.sender_id)) || m.about.as_ref().is_some_and(|a| hidden(a.origin)))
    }

    /// Подходит ли сообщение под правила. Свои не прячутся.
    pub fn drops(&self, m: &Msg) -> bool {
        !m.outgoing && (self.from_hidden(m) || self.matches(m.chat_id, &body(m)))
    }

    /// Прятать ли сообщение сейчас.
    pub fn hides(&self, m: &Msg) -> bool {
        !self.shown.contains(&(m.chat_id, m.id)) && self.drops(m)
    }

    pub fn reveal(&mut self, chat: i64, id: i32) {
        self.shown.insert((chat, id));
    }

    /// Всё в виде файла AyuGram: его понимают и её версии для компьютера и телефона.
    pub fn export(&self) -> String {
        let filters: Vec<_> = self
            .list()
            .map(|f| {
                let text = expression(&f.pattern).map_or_else(|| regex::escape(&f.pattern), str::to_string);
                serde_json::json!({ "id": f.id, "text": text, "enabled": f.enabled, "caseInsensitive": f.any_case, "reversed": f.reversed, "dialogId": f.chat.map(bare) })
            })
            .collect();
        let exclusions: Vec<_> = self.exclusions.iter().map(|(chat, id)| serde_json::json!({ "dialogId": bare(*chat), "filterId": id })).collect();
        let all = serde_json::json!({ "version": 2, "filters": filters, "exclusions": exclusions, "removeFiltersById": null, "removeExclusions": null, "peers": {} });
        serde_json::to_string_pretty(&all).unwrap_or_default()
    }

    /// Читает файл AyuGram. `chats` — свои чаты: в файле не видно, канал это или группа.
    /// Отвечает, сколько фильтров добавлено или изменено и сколько не разобрано.
    pub fn import(&mut self, json: &str, chats: &[i64]) -> Result<(usize, usize), &'static str> {
        let failed = tr("Это не файл фильтров", "This is not a filters file");
        let all: Backup = serde_json::from_str(json.trim()).map_err(|_| failed)?;
        if all.version > 2 {
            return Err(tr("Файл сделан более новой версией", "The file comes from a newer version"));
        }
        let place = |id: i64| match id {
            ..0 => {
                let channel = id - 1_000_000_000_000;
                if chats.contains(&id) && !chats.contains(&channel) { id } else { channel }
            }
            _ => id,
        };
        let (mut done, mut bad) = (0, 0);
        for f in all.filters.unwrap_or_default() {
            let filter = Filter { id: f.id, pattern: format!("/{}/", f.text), chat: f.dialog_id.filter(|id| *id != 0).map(place), enabled: f.enabled, any_case: f.case_insensitive, reversed: f.reversed };
            let Some(regex) = filter.compile().ok().filter(|_| !filter.id.is_empty()) else {
                bad += 1;
                continue;
            };
            match self.list.iter_mut().find(|(old, _)| old.id == filter.id) {
                Some((old, _)) if *old == filter => continue,
                Some(slot) => *slot = (filter, regex),
                None => self.list.push((filter, regex)),
            }
            done += 1;
        }
        for x in all.exclusions.unwrap_or_default() {
            if self.exclusions.insert((place(x.dialog_id), x.filter_id)) {
                done += 1;
            }
        }
        for id in all.remove_filters_by_id.unwrap_or_default() {
            let before = self.list.len();
            self.list.retain(|(f, _)| f.id != id);
            self.exclusions.retain(|(_, f)| *f != id);
            done += before - self.list.len();
        }
        self.changed();
        Ok((done, bad))
    }
}

/// Номер чата, как его пишет AyuGram: у каналов без `-100`.
fn bare(chat: i64) -> i64 {
    if chat <= -1_000_000_000_000 { chat + 1_000_000_000_000 } else { chat }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Backup {
    #[serde(default)]
    version: i32,
    filters: Option<Vec<BackupFilter>>,
    exclusions: Option<Vec<BackupExclusion>>,
    remove_filters_by_id: Option<Vec<String>>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupFilter {
    #[serde(default)]
    id: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    case_insensitive: bool,
    #[serde(default)]
    reversed: bool,
    dialog_id: Option<i64>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupExclusion {
    dialog_id: i64,
    filter_id: String,
}

/// Весь текст сообщения: сам текст, адреса под ссылками и надписи на кнопках.
fn body(m: &Msg) -> std::borrow::Cow<'_, str> {
    let links = m.spans.iter().filter_map(|s| match &s.kind {
        SpanKind::Link(url) if m.text.get(s.range.clone()) != Some(url.as_str()) => Some(url.as_str()),
        _ => None,
    });
    let buttons = m.markup.as_deref().and_then(|k| match k {
        crate::bots::Markup::Inline(rows) => Some(rows.iter().flatten().map(|b| b.text.as_str())),
        _ => None,
    });
    let more: Vec<&str> = links.chain(buttons.into_iter().flatten()).collect();
    if more.is_empty() {
        return std::borrow::Cow::Borrowed(&m.text);
    }
    std::borrow::Cow::Owned(format!("{}\n{}", m.text, more.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(chat_id: i64, id: i32, text: &str) -> Msg {
        Msg { chat_id, text: text.into(), sender_id: 100, ..Msg::blank(id) }
    }

    fn with(list: &[(&str, Option<i64>)]) -> Filters {
        let mut f = Filters::default();
        for (pattern, chat) in list {
            f.add(Filter::new(pattern, *chat)).unwrap();
        }
        f
    }

    #[test]
    fn words_and_patterns_hide_only_what_they_should() {
        let mut f = with(&[("Реклама", None), ("/скидк[аи] \\d+%/", Some(5)), ("a.b", None)]);
        assert!(f.hides(&msg(1, 1, "это РЕКЛАМА")));
        assert!(!f.hides(&Msg { outgoing: true, ..msg(1, 1, "это реклама") }));
        assert!(f.hides(&msg(5, 1, "Скидки 50% сегодня")) && !f.hides(&msg(6, 1, "Скидки 50% сегодня")));
        // Обычное слово — не шаблон: точка значит точку.
        assert!(!f.matches(1, "axb") && f.matches(1, "a.b"));
        f.reveal(1, 1);
        assert!(!f.hides(&msg(1, 1, "реклама")) && f.hides(&msg(1, 2, "реклама")));
        // Показанное по просьбе снова прячется, когда правила поменяли.
        assert!(f.drops(&msg(1, 1, "реклама")));
        f.changed();
        assert!(f.hides(&msg(1, 1, "реклама")));
    }

    #[test]
    fn filters_that_would_hide_everything_or_do_not_parse_are_refused() {
        let mut f = Filters::default();
        for bad in ["", "  ", "/.*/", "/a|/", "/(/"] {
            assert!(f.add(Filter::new(bad, None)).is_err(), "{bad}");
        }
        f.add(Filter::new("x", None)).unwrap();
        assert!(f.add(Filter::new("x", None)).is_err() && f.add(Filter::new("x", Some(1))).is_ok());
        assert_eq!(f.list().count(), 2);
    }

    #[test]
    fn every_switch_of_a_filter_works() {
        let mut f = Filters::default();
        f.add(Filter { any_case: false, ..Filter::new("Спам", None) }).unwrap();
        assert!(f.matches(1, "Спам") && !f.matches(1, "спам"));
        let mut one = f.list().next().unwrap().clone();
        one.enabled = false;
        f.edit(one.clone()).unwrap();
        assert!(!f.matches(1, "Спам"));
        // Наоборот: остаётся только подходящее. Шаблон начала строки действует на каждую строку.
        f.edit(Filter { enabled: true, reversed: true, pattern: "/^важно/".into(), any_case: true, ..one.clone() }).unwrap();
        assert!(f.matches(1, "болтовня") && !f.matches(1, "привет\nВажно: завтра"));
        f.exclude(1, &one.id, true);
        assert!(!f.matches(1, "болтовня") && f.matches(2, "болтовня"));
        f.enabled = false;
        assert!(!f.matches(2, "болтовня"));
        (f.enabled, f.in_chats) = (true, false);
        assert!(!f.matches(2, "болтовня"));
        f.set_channels([2].into());
        assert!(f.matches(2, "болтовня"));
        f.remove(&one.id);
        assert!(!f.excluded(1, &one.id) && !f.matches(2, "болтовня"));
    }

    #[test]
    fn hidden_people_are_hidden_everywhere_but_their_own_chat() {
        let mut f = Filters::default();
        f.set_blocked([100].into());
        assert!(!f.hides(&msg(1, 1, "x")));
        f.from_blocked = true;
        assert!(f.hides(&msg(1, 1, "x")) && !f.hides(&msg(100, 1, "x")));
        f.set_blocked(Default::default());
        assert!(!f.hides(&msg(1, 1, "x")));
        f.set_shadow(100, "Кто-то", true);
        assert!(f.hides(&msg(1, 1, "")) && !f.hides(&msg(100, 1, "x")));
        // Пересланное от скрытого, где бы ни было.
        let about = crate::model::About { origin: 100, ..Default::default() };
        assert!(f.hides(&Msg { sender_id: 7, about: Some(Box::new(about)), ..msg(7, 1, "x") }));
        f.set_shadow(100, "", false);
        assert!(!f.hides(&msg(1, 1, "x")) && f.shadow().is_empty());
    }

    #[test]
    fn filters_survive_a_restart_and_old_files_still_load() {
        let file = std::env::temp_dir().join(format!("ciel-test-filters-{}.json", std::process::id()));
        std::fs::write(&file, r#"[{"pattern":"спам","chat":7},{"pattern":"общий"}]"#).unwrap();
        let mut f = Filters::load(Some(file.clone()));
        assert!(f.matches(7, "СПАМ") && !f.matches(8, "спам") && f.matches(8, "общий"));
        f.set_shadow(5, "Бот", true);
        let id = f.list().nth(1).unwrap().id.clone();
        f.exclude(8, &id, true);
        let again = Filters::load(Some(file.clone()));
        assert!(again.matches(7, "спам") && !again.matches(8, "общий") && again.matches(9, "общий") && again.shadowed(5));
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn ayugram_files_go_both_ways() {
        let mut from = with(&[("a.b", None), ("/^реклама/", Some(-1_000_000_000_055)), ("x", Some(-77))]);
        let id = from.list().next().unwrap().id.clone();
        from.exclude(-1_000_000_000_055, &id, true);
        let file = from.export();
        assert!(file.contains("\"dialogId\": -55") && file.contains("\"dialogId\": -77"));
        let mut to = Filters::default();
        assert_eq!(to.import(&file, &[-77]), Ok((4, 0)));
        assert!(to.matches(1, "a.b") && !to.matches(1, "axb") && !to.matches(-1_000_000_000_055, "a.b"));
        assert!(to.matches(-1_000_000_000_055, "Реклама") && to.matches(-77, "x"));
        assert_eq!(to.import(&file, &[-77]), Ok((0, 0)), "повтор ничего не меняет");
        let broken = r#"{"version":2,"filters":[{"id":"1","text":"(?=x)y","enabled":true}]}"#;
        assert_eq!(to.import(broken, &[]), Ok((0, 1)));
        assert!(to.import("[]", &[]).is_err() && to.import("<html>", &[]).is_err());
        assert!(to.import(r#"{"version":3}"#, &[]).is_err());
    }

    #[test]
    fn link_addresses_and_buttons_count_as_text() {
        let f = with(&[("casino", None)]);
        let link = crate::model::Span { range: 0..3, kind: SpanKind::Link("https://casino.example".into()) };
        assert!(f.hides(&Msg { spans: vec![link], ..msg(1, 1, "тут") }));
        assert!(!f.hides(&msg(1, 1, "тут")));
    }
}
