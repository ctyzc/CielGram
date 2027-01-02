//! Какая это сборка. Номер ставит GitHub Actions: `CIEL_BUILD` — номер запуска.

pub const NUMBER: &str = env!("CARGO_PKG_VERSION");

/// Номер этой сборки; `None` у собранной не в GitHub Actions.
pub fn build() -> Option<u64> {
    option_env!("CIEL_BUILD").and_then(|n| n.trim().parse().ok())
}

/// Что видно в программе: только версия.
pub fn text() -> String {
    build().map_or_else(|| NUMBER.to_string(), of)
}

/// Версия по номеру сборки, по цифрам: 19 — «0.1.9», 21 — «0.2.1», 100 — «1.0.0».
/// Без номера (релиз или сборка на своём компьютере) — версия из `Cargo.toml`.
/// Новее ли сборка, по-прежнему решает номер, а не эта запись.
pub fn of(build: u64) -> String {
    format!("{}.{}.{}", build / 100, build / 10 % 10, build % 10)
}

#[cfg(test)]
mod tests {
    use super::of;

    #[test]
    fn the_version_is_read_from_the_build_number() {
        for (build, version) in [(7, "0.0.7"), (19, "0.1.9"), (20, "0.2.0"), (21, "0.2.1"), (30, "0.3.0"), (100, "1.0.0")] {
            assert_eq!(of(build), version);
        }
    }
}
