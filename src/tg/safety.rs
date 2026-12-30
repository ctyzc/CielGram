//! Настройки аккаунта на сервере: автоудаление, архив, срок сеансов, сайты, облачный пароль.

use anyhow::Context as _;
use grammers_client::{Client, tl};

use super::Tx;
use crate::{
    lang::tr,
    model::Event,
    safety::{Flag, Global, Password, Reply, Request, Site, Value, explain, verifier},
};

pub(super) async fn run(client: Client, tx: Tx, request: Request) {
    if let Err(e) = handle(&client, &tx, request).await {
        let _ = tx.send(Event::Safety(Reply::Failed(explain(&e.to_string())))).await;
    }
}

async fn say(tx: &Tx, value: Value) {
    let _ = tx.send(Event::Safety(Reply::Value(value))).await;
}

fn read_global(raw: &tl::types::GlobalPrivacySettings) -> Global {
    Global {
        archive_strangers: raw.archive_and_mute_new_noncontact_peers,
        keep_archived: raw.keep_archived_unmuted,
        keep_folders: raw.keep_archived_folders,
        hide_read_time: raw.hide_read_marks,
        only_premium: raw.new_noncontact_peers_require_premium,
    }
}

async fn global(client: &Client) -> anyhow::Result<tl::types::GlobalPrivacySettings> {
    let tl::enums::GlobalPrivacySettings::Settings(raw) = client.invoke(&tl::functions::account::GetGlobalPrivacySettings {}).await?;
    Ok(raw)
}

async fn session_days(client: &Client) -> anyhow::Result<i32> {
    let tl::enums::account::Authorizations::Authorizations(a) = client.invoke(&tl::functions::account::GetAuthorizations {}).await?;
    Ok(a.authorization_ttl_days)
}

async fn sensitive(client: &Client) -> anyhow::Result<Value> {
    let tl::enums::account::ContentSettings::Settings(s) = client.invoke(&tl::functions::account::GetContentSettings {}).await?;
    Ok(Value::Sensitive { on: s.sensitive_enabled, can: s.sensitive_can_change })
}

async fn frequent(client: &Client) -> anyhow::Result<bool> {
    let ask = tl::functions::contacts::GetTopPeers { correspondents: true, bots_pm: false, bots_inline: false, phone_calls: false, forward_users: false, forward_chats: false, groups: false, channels: false, bots_app: false, bots_guestchat: false, offset: 0, limit: 1, hash: 0 };
    Ok(!matches!(client.invoke(&ask).await?, tl::enums::contacts::TopPeers::Disabled))
}

async fn sites(client: &Client) -> anyhow::Result<Vec<Site>> {
    let tl::enums::account::WebAuthorizations::Authorizations(all) = client.invoke(&tl::functions::account::GetWebAuthorizations {}).await?;
    let bots: std::collections::HashMap<i64, String> = all
        .users
        .into_iter()
        .filter_map(|u| match u {
            tl::enums::User::User(u) => Some((u.id, u.first_name.unwrap_or_default())),
            _ => None,
        })
        .collect();
    let mut list: Vec<Site> = all
        .authorizations
        .into_iter()
        .map(|tl::enums::WebAuthorization::Authorization(a)| Site {
            hash: a.hash,
            bot: bots.get(&a.bot_id).cloned().unwrap_or_default(),
            device: [a.browser, a.platform].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
            place: [a.region, a.ip].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "),
            domain: a.domain,
            active: a.date_active.into(),
        })
        .collect();
    list.sort_by_key(|s| std::cmp::Reverse(s.active));
    Ok(list)
}

async fn raw_password(client: &Client) -> anyhow::Result<tl::types::account::Password> {
    let tl::enums::account::Password::Password(p) = client.invoke(&tl::functions::account::GetPassword {}).await?;
    Ok(p)
}

fn read_password(p: &tl::types::account::Password) -> Password {
    Password {
        on: p.has_password,
        hint: p.hint.clone().unwrap_or_default(),
        recovery: p.has_recovery,
        waiting: p.email_unconfirmed_pattern.clone(),
        login_email: p.login_email_pattern.clone().unwrap_or_default(),
        passport: p.has_secure_values,
    }
}

fn algo(raw: Option<tl::enums::PasswordKdfAlgo>) -> anyhow::Result<tl::types::PasswordKdfAlgoSha256Sha256Pbkdf2Hmacsha512iter100000Sha256ModPow> {
    match raw {
        Some(tl::enums::PasswordKdfAlgo::Sha256Sha256Pbkdf2Hmacsha512iter100000Sha256ModPow(a)) => Ok(a),
        _ => anyhow::bail!(tr("Telegram сменил способ хранения пароля, нужна новая версия программы", "Telegram has changed how passwords are stored, a newer version of the program is needed")),
    }
}

/// Доказательство, что нынешний пароль известен; сам пароль не отправляется.
async fn proof(p: tl::types::account::Password, old: String) -> anyhow::Result<tl::enums::InputCheckPasswordSrp> {
    if !p.has_password {
        return Ok(tl::enums::InputCheckPasswordSrp::InputCheckPasswordEmpty);
    }
    let kdf = algo(p.current_algo)?;
    let (g_b, srp_id) = (p.srp_b.context("srp_B")?, p.srp_id.context("srp_id")?);
    let (m1, g_a) = tokio::task::spawn_blocking(move || {
        anyhow::ensure!(grammers_crypto::two_factor_auth::check_p_and_g(&kdf.p, &kdf.g), "bad p");
        let mut a = [0u8; 256];
        getrandom::fill(&mut a).map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(grammers_crypto::two_factor_auth::calculate_2fa(&kdf.salt1, &kdf.salt2, &kdf.p, &kdf.g, g_b, a.to_vec(), old))
    })
    .await??;
    Ok(tl::types::InputCheckPasswordSrp { srp_id, a: g_a.to_vec(), m1: m1.to_vec() }.into())
}

async fn set_password(client: &Client, old: String, new: String, hint: String, email: Option<String>) -> anyhow::Result<bool> {
    let now = raw_password(client).await?;
    // Документы Passport зашифрованы паролем: сменить его, не перешифровав их, значит их потерять.
    anyhow::ensure!(!now.has_secure_values, tr("в аккаунте есть документы Telegram Passport, смените пароль на телефоне", "this account has Telegram Passport documents, change the password on your phone"));
    let mut kdf = algo(Some(now.new_algo.clone()))?;
    let password = proof(now, old).await?;
    let mut salt = [0u8; 32];
    getrandom::fill(&mut salt).map_err(|e| anyhow::anyhow!("{e}"))?;
    kdf.salt1.extend(salt);
    let (kdf, hash) = tokio::task::spawn_blocking(move || {
        anyhow::ensure!(grammers_crypto::two_factor_auth::check_p_and_g(&kdf.p, &kdf.g), "bad p");
        let hash = verifier(&new, &kdf.salt1, &kdf.salt2, kdf.g, &kdf.p);
        Ok((kdf, hash))
    })
    .await??;
    let new_settings = tl::types::account::PasswordInputSettings { new_algo: Some(kdf.into()), new_password_hash: Some(hash), hint: Some(hint), email, new_secure_settings: None }.into();
    update(client, password, new_settings).await
}

/// `true` — пароль заработает после кода из письма.
async fn update(client: &Client, password: tl::enums::InputCheckPasswordSrp, new_settings: tl::enums::account::PasswordInputSettings) -> anyhow::Result<bool> {
    match client.invoke(&tl::functions::account::UpdatePasswordSettings { password, new_settings }).await {
        Ok(_) => Ok(false),
        Err(e) if e.to_string().contains("EMAIL_UNCONFIRMED") => Ok(true),
        Err(e) => Err(e.into()),
    }
}

async fn handle(client: &Client, tx: &Tx, request: Request) -> anyhow::Result<()> {
    use tl::functions as f;
    let done = async |text: &str| {
        let _ = tx.send(Event::Safety(Reply::Done(text.to_string()))).await;
    };
    match request {
        Request::Load => {
            // Каждая часть сама по себе: отказ одной не прячет остальные.
            if let Ok(tl::enums::DefaultHistoryTtl::Ttl(t)) = client.invoke(&f::messages::GetDefaultHistoryTtl {}).await {
                say(tx, Value::History(t.period)).await;
            }
            if let Ok(tl::enums::AccountDaysTtl::Ttl(t)) = client.invoke(&f::account::GetAccountTtl {}).await {
                say(tx, Value::AccountDays(t.days)).await;
            }
            if let Ok(days) = session_days(client).await {
                say(tx, Value::SessionDays(days)).await;
            }
            if let Ok(raw) = global(client).await {
                say(tx, Value::Global(read_global(&raw))).await;
            }
            if let Ok(value) = sensitive(client).await {
                say(tx, value).await;
            }
            if let Ok(on) = frequent(client).await {
                say(tx, Value::Frequent(on)).await;
            }
            if let Ok(p) = raw_password(client).await {
                say(tx, Value::Password(read_password(&p))).await;
            }
            if let Ok(list) = sites(client).await {
                say(tx, Value::Sites(list)).await;
            }
            if let Ok(tl::enums::Config::Config(c)) = client.invoke(&f::help::GetConfig {}).await {
                if let Some(tl::enums::Reaction::Emoji(r)) = c.reactions_default {
                    say(tx, Value::Reaction(r.emoticon)).await;
                }
            }
        }
        Request::History(period) => {
            client.invoke(&f::messages::SetDefaultHistoryTtl { period }).await?;
            say(tx, Value::History(period)).await;
        }
        Request::AccountDays(days) => {
            client.invoke(&f::account::SetAccountTtl { ttl: tl::types::AccountDaysTtl { days }.into() }).await?;
            say(tx, Value::AccountDays(days)).await;
        }
        Request::SessionDays(days) => {
            client.invoke(&f::account::SetAuthorizationTtl { authorization_ttl_days: days }).await?;
            say(tx, Value::SessionDays(days)).await;
        }
        Request::Global(flag, on) => {
            // Нынешние значения спрашиваем заново: сервер запоминает всё, что пришло, целиком.
            let mut raw = global(client).await?;
            match flag {
                Flag::ArchiveStrangers => raw.archive_and_mute_new_noncontact_peers = on,
                Flag::KeepArchived => raw.keep_archived_unmuted = on,
                Flag::KeepFolders => raw.keep_archived_folders = on,
                Flag::HideReadTime => raw.hide_read_marks = on,
                Flag::OnlyPremium => raw.new_noncontact_peers_require_premium = on,
            }
            let tl::enums::GlobalPrivacySettings::Settings(raw) = client.invoke(&f::account::SetGlobalPrivacySettings { settings: raw.into() }).await?;
            say(tx, Value::Global(read_global(&raw))).await;
        }
        Request::Sensitive(on) => {
            client.invoke(&f::account::SetContentSettings { sensitive_enabled: on }).await?;
            say(tx, sensitive(client).await?).await;
        }
        Request::Frequent(enabled) => {
            client.invoke(&f::contacts::ToggleTopPeers { enabled }).await?;
            say(tx, Value::Frequent(enabled)).await;
        }
        Request::EndSite(hash) => {
            client.invoke(&f::account::ResetWebAuthorization { hash }).await?;
            say(tx, Value::Sites(sites(client).await?)).await;
        }
        Request::EndSites => {
            client.invoke(&f::account::ResetWebAuthorizations {}).await?;
            say(tx, Value::Sites(sites(client).await?)).await;
        }
        Request::Reaction(emoticon) => {
            client.invoke(&f::messages::SetDefaultReaction { reaction: tl::types::ReactionEmoji { emoticon: emoticon.clone() }.into() }).await?;
            say(tx, Value::Reaction(emoticon)).await;
        }
        Request::ForgetContacts => {
            client.invoke(&f::contacts::ResetSaved {}).await?;
            done(tr("Загруженные контакты удалены с серверов Telegram", "The uploaded contacts were deleted from Telegram servers")).await;
        }
        Request::ForgetPayments => {
            client.invoke(&f::payments::ClearSavedInfo { credentials: true, info: true }).await?;
            done(tr("Сведения об оплате и доставке удалены", "Payment and shipping info was deleted")).await;
        }
        Request::ClearDrafts => {
            client.invoke(&f::messages::ClearAllDrafts {}).await?;
            done(tr("Черновики удалены", "Drafts were deleted")).await;
        }
        Request::Password { old, new, hint, email } => {
            let waits = set_password(client, old, new, hint, email).await?;
            say(tx, Value::Password(read_password(&raw_password(client).await?))).await;
            done(if waits { tr("Осталось ввести код из письма", "Now enter the code from the email") } else { tr("Пароль сохранён", "The password was saved") }).await;
        }
        Request::PasswordOff { old } => {
            let now = raw_password(client).await?;
            anyhow::ensure!(!now.has_secure_values, tr("в аккаунте есть документы Telegram Passport, выключите пароль на телефоне", "this account has Telegram Passport documents, turn the password off on your phone"));
            let password = proof(now, old).await?;
            let new_settings = tl::types::account::PasswordInputSettings { new_algo: Some(tl::enums::PasswordKdfAlgo::Unknown), new_password_hash: Some(Vec::new()), hint: Some(String::new()), email: Some(String::new()), new_secure_settings: None }.into();
            update(client, password, new_settings).await?;
            say(tx, Value::Password(read_password(&raw_password(client).await?))).await;
            done(tr("Пароль выключен", "The password is off")).await;
        }
        Request::EmailCode(code) => {
            client.invoke(&f::account::ConfirmPasswordEmail { code: code.trim().to_string() }).await?;
            say(tx, Value::Password(read_password(&raw_password(client).await?))).await;
            done(tr("Почта подтверждена", "The email is confirmed")).await;
        }
        Request::EmailAgain => {
            client.invoke(&f::account::ResendPasswordEmail {}).await?;
            done(tr("Письмо отправлено ещё раз", "The email was sent again")).await;
        }
        Request::EmailCancel => {
            client.invoke(&f::account::CancelPasswordEmail {}).await?;
            say(tx, Value::Password(read_password(&raw_password(client).await?))).await;
            done(tr("Почта не подтверждена и убрана", "The unconfirmed email was removed")).await;
        }
    }
    Ok(())
}

/// Демо: сервер в памяти.
pub(super) struct Demo {
    global: Global,
    password: Password,
    sites: Vec<Site>,
}

impl Default for Demo {
    fn default() -> Self {
        let site = |hash, domain: &str, bot: &str| Site { hash, domain: domain.into(), bot: bot.into(), device: "Chrome, Windows".into(), place: "Белград · 203.0.113.9".into(), active: 1_790_000_000 - hash * 86_400 };
        Self { global: Global { keep_archived: true, ..Default::default() }, password: Password::default(), sites: vec![site(1, "example.com", "Example"), site(2, "shop.example", "Shop")] }
    }
}

impl Demo {
    pub(super) fn handle(&mut self, request: Request) -> Vec<Reply> {
        let one = |v| vec![Reply::Value(v)];
        match request {
            Request::Load => [
                Value::History(0),
                Value::AccountDays(548),
                Value::SessionDays(180),
                Value::Global(self.global),
                Value::Sensitive { on: false, can: true },
                Value::Frequent(true),
                Value::Sites(self.sites.clone()),
                Value::Password(self.password.clone()),
                Value::Reaction("👍".into()),
            ]
            .into_iter()
            .map(Reply::Value)
            .collect(),
            Request::History(v) => one(Value::History(v)),
            Request::AccountDays(v) => one(Value::AccountDays(v)),
            Request::SessionDays(v) => one(Value::SessionDays(v)),
            Request::Global(flag, on) => {
                self.global.set(flag, on);
                one(Value::Global(self.global))
            }
            Request::Sensitive(on) => one(Value::Sensitive { on, can: true }),
            Request::Frequent(on) => one(Value::Frequent(on)),
            Request::Reaction(v) => one(Value::Reaction(v)),
            Request::EndSite(hash) => {
                self.sites.retain(|s| s.hash != hash);
                one(Value::Sites(self.sites.clone()))
            }
            Request::EndSites => {
                self.sites.clear();
                one(Value::Sites(Vec::new()))
            }
            Request::ForgetContacts | Request::ForgetPayments | Request::ClearDrafts | Request::EmailAgain => vec![Reply::Done(tr("Готово", "Done").into())],
            Request::Password { hint, email, .. } => {
                self.password = Password { on: email.is_none() || self.password.on, hint, waiting: email.map(|_| "a***@example.com".into()), ..Default::default() };
                vec![Reply::Value(Value::Password(self.password.clone())), Reply::Done(tr("Пароль сохранён", "The password was saved").into())]
            }
            Request::PasswordOff { .. } | Request::EmailCancel => {
                self.password = Password::default();
                vec![Reply::Value(Value::Password(self.password.clone())), Reply::Done(tr("Готово", "Done").into())]
            }
            Request::EmailCode(_) => {
                self.password = Password { on: true, recovery: true, waiting: None, ..self.password.clone() };
                vec![Reply::Value(Value::Password(self.password.clone())), Reply::Done(tr("Готово", "Done").into())]
            }
        }
    }
}
