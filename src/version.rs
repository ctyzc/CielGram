//! Какая это сборка. Номер ставит GitHub Actions: `CIEL_BUILD` — номер запуска.

use crate::lang::tr;

pub const NUMBER: &str = env!("CARGO_PKG_VERSION");

/// Номер этой сборки; `None` у собранной не в GitHub Actions.
pub fn build() -> Option<u64> {
    option_env!("CIEL_BUILD").and_then(|n| n.trim().parse().ok())
}

/// Как показывать: «0.2.1 (сборка 17)».
pub fn text() -> String {
    written(build())
}

fn written(build: Option<u64>) -> String {
    match build {
        Some(n) => tf!("{} (сборка {})", "{} (build {})", NUMBER, n),
        None => format!("{NUMBER} ({})", tr("собрана вручную", "local build")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_build_number_stands_beside_the_version() {
        let text = written(Some(17));
        assert!(text.starts_with(NUMBER) && text.contains("17"), "{text}");
        assert!(written(None).starts_with(NUMBER));
    }
}
