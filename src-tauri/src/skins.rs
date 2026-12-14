use crate::auth;
use crate::util::*;
use anyhow::{anyhow, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone)]
struct Meta {
    id: String,
    name: String,
    model: String,
    file: String,
    created: u64,
}
#[derive(Serialize)]
pub struct SkinOut {
    id: String,
    name: String,
    model: String,
    data_url: String,
}

fn dir() -> PathBuf {
    root().join("skins")
}
fn read_index() -> Vec<Meta> {
    std::fs::read_to_string(dir().join("index.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}
fn write_index(v: &[Meta]) -> Result<()> {
    std::fs::create_dir_all(dir())?;
    std::fs::write(dir().join("index.json"), serde_json::to_string_pretty(v)?)?;
    Ok(())
}
fn data_url(b: &[u8]) -> String {
    format!("data:image/png;base64,{}", STANDARD.encode(b))
}

#[tauri::command]
pub fn list_skins() -> Vec<SkinOut> {
    read_index()
        .into_iter()
        .filter_map(|m| {
            let b = std::fs::read(dir().join(&m.file)).ok()?;
            Some(SkinOut { id: m.id, name: m.name, model: m.model, data_url: data_url(&b) })
        })
        .collect()
}

async fn push_skin(acc: &auth::Account, bytes: Vec<u8>, model: &str) -> Result<()> {
    match acc.kind.as_str() {
        "microsoft" => {
            let form = reqwest::multipart::Form::new()
                .text("variant", if model == "slim" { "slim" } else { "classic" })
                .part("file", reqwest::multipart::Part::bytes(bytes).file_name("skin.png").mime_str("image/png")?);
            let r = http().post("https://api.minecraftservices.com/minecraft/profile/skins").bearer_auth(&acc.access_token).multipart(form).send().await?;
            if !r.status().is_success() {
                return Err(anyhow!("Microsoft: {}", r.text().await.unwrap_or_default()));
            }
            Ok(())
        }
        "elyby" => Err(anyhow!("Ely.by не предоставляет публичного API загрузки скинов — скин сохранён локально; загрузите его на ely.by/skins")),
        _ => Ok(()),
    }
}

#[tauri::command]
pub async fn upload_skin(path: String, name: String, model: String) -> R<()> {
    let bytes = std::fs::read(&path).map_err(es)?;
    if bytes.len() < 8 || &bytes[..4] != b"\x89PNG" {
        return Err("Файл не является PNG".into());
    }
    let id = uuid::Uuid::new_v4().to_string();
    let file = format!("{id}.png");
    std::fs::create_dir_all(dir()).map_err(es)?;
    std::fs::write(dir().join(&file), &bytes).map_err(es)?;
    let mut idx = read_index();
    let created = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    idx.push(Meta { id, name, model: model.clone(), file, created });
    write_index(&idx).map_err(es)?;
    let acc = auth::current().await.map_err(es)?;
    push_skin(&acc, bytes, &model).await.map_err(es)
}

#[tauri::command]
pub async fn apply_skin(id: String) -> R<()> {
    let m = read_index().into_iter().find(|m| m.id == id).ok_or("Скин не найден")?;
    let bytes = std::fs::read(dir().join(&m.file)).map_err(es)?;
    let acc = auth::current().await.map_err(es)?;
    push_skin(&acc, bytes, &m.model).await.map_err(es)
}

#[tauri::command]
pub fn delete_skin(id: String) -> R<()> {
    let mut idx = read_index();
    if let Some(m) = idx.iter().find(|m| m.id == id) {
        let _ = std::fs::remove_file(dir().join(&m.file));
    }
    idx.retain(|m| m.id != id);
    write_index(&idx).map_err(es)
}

async fn fetch_bytes(url: &str) -> Result<Vec<u8>> {
    Ok(http().get(url).send().await?.error_for_status()?.bytes().await?.to_vec())
}

#[tauri::command]
pub async fn skin_preview() -> R<Value> {
    let cfg = load_config();
    let Some(acc) = cfg.accounts.iter().find(|a| a.id == cfg.selected).cloned() else {
        return Ok(json!({"data_url":"","slim":false}));
    };
    let r: Result<(Vec<u8>, bool)> = async {
        match acc.kind.as_str() {
            "microsoft" => {
                let p: Value = http().get(format!("https://sessionserver.mojang.com/session/minecraft/profile/{}", acc.uuid)).send().await?.json().await?;
                let val = p["properties"][0]["value"].as_str().ok_or_else(|| anyhow!("нет текстур"))?;
                let t: Value = serde_json::from_slice(&STANDARD.decode(val)?)?;
                let url = t["textures"]["SKIN"]["url"].as_str().ok_or_else(|| anyhow!("нет скина"))?.to_string();
                let slim = t["textures"]["SKIN"]["metadata"]["model"].as_str() == Some("slim");
                Ok((fetch_bytes(&url).await?, slim))
            }
            _ => Ok((fetch_bytes(&format!("https://skinsystem.ely.by/skins/{}.png", acc.name)).await?, false)),
        }
    }
    .await;
    match r {
        Ok((b, slim)) => Ok(json!({"data_url": data_url(&b), "slim": slim})),
        Err(_) => Ok(json!({"data_url":"","slim":false})),
    }
}
