//! Разовые запросы в интернет мимо Telegram: курсы, перевод, фильтры по ссылке.
//! Всё блокирующее, звать только из фонового потока. Прокси из настроек действует и здесь.

use std::time::Duration;

fn agent() -> anyhow::Result<ureq::Agent> {
    let mut config = ureq::Agent::config_builder().https_only(true).timeout_global(Some(Duration::from_secs(20))).user_agent("cielgram");
    let proxy = crate::settings::proxy();
    // MTProxy пропускает только Telegram, а мимо прокси не ходим.
    if crate::mtproxy::is_link(&proxy) {
        anyhow::bail!(crate::lang::tr("через MTProxy доступен только Telegram", "only Telegram is reachable through MTProxy"));
    }
    if !proxy.is_empty() {
        let proxy = proxy.replacen("socks5://", "socks5h://", 1);
        config = config.proxy(Some(ureq::Proxy::new(&proxy)?));
    }
    Ok(config.build().into())
}

/// Ответ текстом, не длиннее `limit` байт.
pub fn get(url: &str, limit: u64) -> anyhow::Result<String> {
    let mut answer = agent()?.get(url).call()?;
    Ok(answer.body_mut().with_config().limit(limit).read_to_string()?)
}

/// То же с полями формы.
pub fn post(url: &str, form: &[(&str, &str)], limit: u64) -> anyhow::Result<String> {
    let mut answer = agent()?.post(url).send_form(form.iter().copied())?;
    Ok(answer.body_mut().with_config().limit(limit).read_to_string()?)
}

/// Часть адреса после `?`: всё, кроме букв, цифр и `-_.~`, кодируется.
pub fn quote(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_question_survives_in_an_address() {
        assert_eq!(super::quote("да & a-1"), "%D0%B4%D0%B0%20%26%20a-1");
    }
}
