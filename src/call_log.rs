//! История звонков: вкладка «Звонки».

#[derive(Clone, Debug)]
pub enum Request {
    /// Звонки старше сообщения `before`; 0 — с самых новых.
    Load { before: i32 },
    /// Стереть эти записи у себя: собеседник их видит дальше.
    Forget { ids: Vec<i32> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Out,
    In,
    /// Мне не дозвонились.
    Missed,
}

/// Один звонок.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    /// Номер сообщения о звонке.
    pub id: i32,
    pub user: i64,
    pub name: String,
    pub kind: Kind,
    pub video: bool,
    pub date: i64,
    pub seconds: i32,
}

#[derive(Clone, Debug)]
pub enum Reply {
    /// `next` — откуда продолжить, 0 — это всё.
    Page { before: i32, list: Vec<Record>, next: i32 },
    Forgotten { ids: Vec<i32> },
    Failed(String),
}

/// Строка вкладки: подряд идущие одинаковые звонки одного человека за день.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub last: Record,
    pub ids: Vec<i32>,
}

/// `list` — от новых к старым.
pub fn rows(list: &[Record], missed: bool, offset: i64) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    let day = |date: i64| (date + offset).div_euclid(86_400);
    for r in list.iter().filter(|r| !missed || r.kind == Kind::Missed) {
        match out.last_mut() {
            Some(row) if (row.last.user, row.last.kind, day(row.last.date)) == (r.user, r.kind, day(r.date)) => row.ids.push(r.id),
            _ => out.push(Row { last: r.clone(), ids: vec![r.id] }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_in_a_row_are_one_line() {
        let call = |id, user, kind, date| Record { id, user, name: String::new(), kind, video: false, date, seconds: 0 };
        let list = [call(9, 1, Kind::Missed, 90_000), call(8, 1, Kind::Missed, 89_000), call(7, 2, Kind::Out, 88_000), call(6, 1, Kind::Missed, 87_000), call(5, 1, Kind::Missed, 80_000)];
        let ids = |missed| rows(&list, missed, 0).into_iter().map(|r| r.ids).collect::<Vec<_>>();
        assert_eq!(ids(false), [vec![9, 8], vec![7], vec![6], vec![5]]);
        assert_eq!(ids(true), [vec![9, 8, 6], vec![5]]);
    }
}
