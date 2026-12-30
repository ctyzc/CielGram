//! Переводчики помимо Telegram: выбираются в настройках. Текст уходит в выбранную службу,
//! и только по нажатию «Перевести».

use crate::{lang::tr, tweaks::Translator, web};

/// Больше этого службы за раз не принимают.
const PIECE: usize = 1800;
const ANSWER: u64 = 1024 * 1024;

/// Блокирующий запрос: звать из фонового потока.
pub fn run(who: Translator, text: &str, to: &str) -> Result<String, String> {
    let to = if to == "zh" && who == Translator::Google { "zh-CN" } else { to };
    let mut out = String::new();
    for piece in pieces(text) {
        let part = match who {
            Translator::Google => google(&piece, to),
            Translator::Yandex => yandex(&piece, to),
            Translator::Telegram => return Err(String::new()),
        };
        out.push_str(&part.map_err(|e| tf!("Переводчик не ответил: {e}", "The translator did not answer: {e}"))?);
    }
    if out.trim().is_empty() { Err(tr("Переводчик вернул пустой ответ", "The translator returned nothing").into()) } else { Ok(out) }
}

/// Режет по строкам, а очень длинную строку — по пробелам или где придётся.
fn pieces(text: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut add = |part: &str| {
        let last = out.last().map_or(0, String::len);
        if last > 0 && last + part.len() > PIECE {
            out.push(String::new());
        }
        if let Some(now) = out.last_mut() {
            now.push_str(part);
        }
    };
    for line in text.split_inclusive('\n') {
        let mut rest = line;
        while rest.len() > PIECE {
            let edge = rest.floor_char_boundary(PIECE);
            let at = rest[..edge].rfind(' ').map_or(edge, |at| at + 1);
            add(&rest[..at]);
            rest = &rest[at..];
        }
        add(rest);
    }
    out.retain(|p| !p.is_empty());
    out
}

fn google(text: &str, to: &str) -> anyhow::Result<String> {
    let url = format!("https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={}&dt=t&q={}", web::quote(to), web::quote(text));
    read_google(&web::get(&url, ANSWER)?)
}

fn read_google(answer: &str) -> anyhow::Result<String> {
    let answer: serde_json::Value = serde_json::from_str(answer)?;
    let parts = answer.get(0).and_then(|p| p.as_array()).ok_or_else(|| anyhow::anyhow!(tr("непонятный ответ", "unclear answer")))?;
    Ok(parts.iter().filter_map(|p| p.get(0)?.as_str()).collect())
}

fn yandex(text: &str, to: &str) -> anyhow::Result<String> {
    let mut id = [0u8; 16];
    getrandom::fill(&mut id).map_err(|e| anyhow::anyhow!("{e}"))?;
    let id: String = id.iter().map(|b| format!("{b:02x}")).collect();
    let url = format!("https://translate.yandex.net/api/v1/tr.json/translate?id={id}-0-0&srv=android");
    read_yandex(&web::post(&url, &[("lang", to), ("text", text)], ANSWER)?)
}

fn read_yandex(answer: &str) -> anyhow::Result<String> {
    let answer: serde_json::Value = serde_json::from_str(answer)?;
    let parts = answer.get("text").and_then(|p| p.as_array()).ok_or_else(|| anyhow::anyhow!(tr("непонятный ответ", "unclear answer")))?;
    Ok(parts.iter().filter_map(|p| p.as_str()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_joined() {
        assert_eq!(read_google(r#"[[["Привет. ","Hi. ",null],["Как дела?","How are you?"]],null,"en"]"#).unwrap(), "Привет. Как дела?");
        assert_eq!(read_yandex(r#"{"code":200,"lang":"en-ru","text":["Привет"]}"#).unwrap(), "Привет");
        assert!(read_google("{}").is_err() && read_yandex("[]").is_err());
    }

    #[test]
    fn long_texts_are_cut_without_losing_anything() {
        for text in ["", "коротко", &"слово ".repeat(900), &"я".repeat(5000), &"строка\n".repeat(700)] {
            let parts = pieces(text);
            assert_eq!(parts.concat(), text);
            assert!(parts.iter().all(|p| p.len() <= PIECE));
        }
    }
}
