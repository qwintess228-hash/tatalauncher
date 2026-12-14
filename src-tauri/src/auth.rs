use crate::util::*;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Account {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub uuid: String,
    pub access_token: String,
    pub refresh_token: String,
    pub client_token: String,
}

fn ms_client_id() -> &'static str {
    option_env!("MS_CLIENT_ID").filter(|s| !s.is_empty()).unwrap_or("REPLACE_WITH_AZURE_CLIENT_ID")
}
const SCOPE: &str = "XboxLive.signin offline_access";

pub fn offline_uuid(name: &str) -> String {
    let d = md5::compute(format!("OfflinePlayer:{name}").as_bytes());
    uuid::Builder::from_md5_bytes(d.0).into_uuid().simple().to_string()
}

fn upsert(cfg: &mut Config, acc: Account) {
    if let Some(i) = cfg.accounts.iter().position(|a| a.kind == acc.kind && a.uuid == acc.uuid) {
        let id = cfg.accounts[i].id.clone();
        cfg.accounts[i] = Account { id: id.clone(), ..acc };
        cfg.selected = id;
    } else {
        cfg.selected = acc.id.clone();
        cfg.accounts.push(acc);
    }
}

#[tauri::command]
pub fn add_offline(name: String) -> R<()> {
    let name = name.trim().to_string();
    if name.len() < 3 || name.len() > 16 {
        return Err("Ник должен быть от 3 до 16 символов".into());
    }
    let mut cfg = load_config();
    let acc = Account { id: uuid::Uuid::new_v4().to_string(), kind: "offline".into(), uuid: offline_uuid(&name), name, ..Default::default() };
    upsert(&mut cfg, acc);
    save_config(&cfg).map_err(es)
}

#[tauri::command]
pub fn remove_account(id: String) -> R<()> {
    let mut cfg = load_config();
    cfg.accounts.retain(|a| a.id != id);
    if cfg.selected == id {
        cfg.selected = cfg.accounts.first().map(|a| a.id.clone()).unwrap_or_default();
    }
    save_config(&cfg).map_err(es)
}

#[tauri::command]
pub fn select_account(id: String) -> R<()> {
    let mut cfg = load_config();
    cfg.selected = id;
    save_config(&cfg).map_err(es)
}

#[tauri::command]
pub async fn ms_device_start() -> R<Value> {
    let r: Value = http()
        .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode")
        .form(&[("client_id", ms_client_id()), ("scope", SCOPE)])
        .send().await.map_err(es)?.json().await.map_err(es)?;
    if r["device_code"].is_null() {
        return Err(format!("Microsoft: {}", r["error_description"].as_str().unwrap_or("ошибка (проверьте MS_CLIENT_ID)")));
    }
    Ok(r)
}

#[tauri::command]
pub async fn ms_device_finish(device_code: String, interval: u64) -> R<()> {
    ms_finish(device_code, interval).await.map_err(es)
}

async fn ms_finish(device_code: String, interval: u64) -> Result<()> {
    for _ in 0..180 {
        tokio::time::sleep(std::time::Duration::from_secs(interval.max(3))).await;
        let r: Value = http()
            .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/token")
            .form(&[("grant_type", "urn:ietf:params:oauth:grant-type:device_code"), ("client_id", ms_client_id()), ("device_code", device_code.as_str())])
            .send().await?.json().await?;
        if let Some(at) = r["access_token"].as_str() {
            let rt = r["refresh_token"].as_str().unwrap_or("").to_string();
            let (token, name, uuid) = ms_chain(at).await?;
            let mut cfg = load_config();
            upsert(&mut cfg, Account { id: uuid::Uuid::new_v4().to_string(), kind: "microsoft".into(), name, uuid, access_token: token, refresh_token: rt, client_token: String::new() });
            save_config(&cfg)?;
            return Ok(());
        }
        match r["error"].as_str() {
            Some("authorization_pending") | Some("slow_down") => continue,
            Some(e) => return Err(anyhow!("Microsoft: {e}")),
            None => continue,
        }
    }
    Err(anyhow!("Время ожидания авторизации истекло"))
}

async fn ms_chain(ms_token: &str) -> Result<(String, String, String)> {
    let xbl: Value = http()
        .post("https://user.auth.xboxlive.com/user/authenticate")
        .json(&json!({"Properties":{"AuthMethod":"RPS","SiteName":"user.auth.xboxlive.com","RpsTicket":format!("d={ms_token}")},"RelyingParty":"http://auth.xboxlive.com","TokenType":"JWT"}))
        .send().await?.error_for_status()?.json().await?;
    let xt = xbl["Token"].as_str().ok_or_else(|| anyhow!("XBL: нет токена"))?;
    let uhs = xbl["DisplayClaims"]["xui"][0]["uhs"].as_str().ok_or_else(|| anyhow!("XBL: нет uhs"))?.to_string();
    let xsts: Value = http()
        .post("https://xsts.auth.xboxlive.com/xsts/authorize")
        .json(&json!({"Properties":{"SandboxId":"RETAIL","UserTokens":[xt]},"RelyingParty":"rp://api.minecraftservices.com/","TokenType":"JWT"}))
        .send().await?.json().await?;
    let st = xsts["Token"].as_str().ok_or_else(|| anyhow!("XSTS отказал (XErr {}). Возможно, нет Xbox-профиля или это детский аккаунт", xsts["XErr"]))?;
    let mc: Value = http()
        .post("https://api.minecraftservices.com/authentication/login_with_xbox")
        .json(&json!({"identityToken":format!("XBL3.0 x={uhs};{st}")}))
        .send().await?.error_for_status()?.json().await?;
    let token = mc["access_token"].as_str().ok_or_else(|| anyhow!("Minecraft: нет токена"))?.to_string();
    let prof: Value = http().get("https://api.minecraftservices.com/minecraft/profile").bearer_auth(&token).send().await?.json().await?;
    let name = prof["name"].as_str().ok_or_else(|| anyhow!("На этом аккаунте нет лицензии Minecraft Java"))?.to_string();
    let id = prof["id"].as_str().unwrap_or("").to_string();
    Ok((token, name, id))
}

#[tauri::command]
pub async fn elyby_login(username: String, password: String) -> R<()> {
    let ct = uuid::Uuid::new_v4().simple().to_string();
    let r = http()
        .post("https://authserver.ely.by/auth/authenticate")
        .json(&json!({"username":username,"password":password,"clientToken":ct,"requestUser":true}))
        .send().await.map_err(es)?;
    let status = r.status();
    let v: Value = r.json().await.map_err(es)?;
    if !status.is_success() {
        return Err(format!("Ely.by: {}", v["errorMessage"].as_str().unwrap_or("ошибка входа")));
    }
    let mut cfg = load_config();
    let acc = Account {
        id: uuid::Uuid::new_v4().to_string(),
        kind: "elyby".into(),
        name: v["selectedProfile"]["name"].as_str().unwrap_or(&username).into(),
        uuid: v["selectedProfile"]["id"].as_str().unwrap_or("").into(),
        access_token: v["accessToken"].as_str().unwrap_or("").into(),
        refresh_token: String::new(),
        client_token: ct,
    };
    upsert(&mut cfg, acc);
    save_config(&cfg).map_err(es)
}

pub async fn refresh(acc: &mut Account) -> Result<()> {
    match acc.kind.as_str() {
        "microsoft" => {
            let r: Value = http()
                .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/token")
                .form(&[("grant_type", "refresh_token"), ("client_id", ms_client_id()), ("refresh_token", acc.refresh_token.as_str()), ("scope", SCOPE)])
                .send().await?.json().await?;
            let at = r["access_token"].as_str().ok_or_else(|| anyhow!("Сессия Microsoft истекла — войдите заново"))?;
            let (token, name, uuid) = ms_chain(at).await?;
            acc.access_token = token;
            acc.name = name;
            acc.uuid = uuid;
            if let Some(rt) = r["refresh_token"].as_str() {
                acc.refresh_token = rt.into();
            }
        }
        "elyby" => {
            let r = http()
                .post("https://authserver.ely.by/auth/refresh")
                .json(&json!({"accessToken":acc.access_token,"clientToken":acc.client_token}))
                .send().await?;
            if !r.status().is_success() {
                return Err(anyhow!("Сессия Ely.by истекла — войдите заново"));
            }
            let v: Value = r.json().await?;
            if let Some(t) = v["accessToken"].as_str() {
                acc.access_token = t.into();
            }
        }
        _ => {}
    }
    Ok(())
}

pub async fn current() -> Result<Account> {
    let mut cfg = load_config();
    let i = cfg.accounts.iter().position(|a| a.id == cfg.selected).ok_or_else(|| anyhow!("Выберите аккаунт"))?;
    let mut a = cfg.accounts[i].clone();
    refresh(&mut a).await?;
    cfg.accounts[i] = a.clone();
    save_config(&cfg)?;
    Ok(a)
}
