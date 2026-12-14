use crate::instances::{load_instance, mc_dir};
use crate::util::*;
use anyhow::{anyhow, Result};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;

#[derive(Serialize, Clone)]
pub struct Hit {
    source: String,
    id: String,
    title: String,
    description: String,
    icon: String,
    downloads: u64,
}

fn cf_key() -> &'static str {
    option_env!("CURSEFORGE_API_KEY").filter(|k| !k.is_empty()).unwrap_or("$2a$10$1qYFAHOmazARncr6nXSsteeswlHcB4o4CnDI/xCy6iA/HbJSnGOwS")
}

pub async fn cf_get(path: &str, query: &[(&str, String)]) -> Result<Value> {
    Ok(http()
        .get(format!("https://api.curseforge.com{path}"))
        .header("x-api-key", cf_key())
        .query(query)
        .send().await?.error_for_status()?.json().await?)
}

fn cf_loader(l: &str) -> Option<&'static str> {
    match l {
        "forge" => Some("1"),
        "fabric" => Some("4"),
        "quilt" => Some("5"),
        "neoforge" => Some("6"),
        _ => None,
    }
}
fn folder(kind: &str) -> &'static str {
    match kind {
        "resourcepack" => "resourcepacks",
        "shader" => "shaderpacks",
        _ => "mods",
    }
}

async fn search_mr(q: &str, kind: &str, mc: &str, loader: &str) -> Result<Vec<Hit>> {
    let mut facets = vec![vec![format!("project_type:{kind}")]];
    if !mc.is_empty() {
        facets.push(vec![format!("versions:{mc}")]);
    }
    if kind == "mod" && loader != "vanilla" && !loader.is_empty() {
        facets.push(vec![format!("categories:{loader}")]);
    }
    let fs = serde_json::to_string(&facets)?;
    let idx = if q.is_empty() { "downloads" } else { "relevance" };
    let r: Value = http()
        .get("https://api.modrinth.com/v2/search")
        .query(&[("query", q), ("facets", fs.as_str()), ("limit", "20"), ("index", idx)])
        .send().await?.error_for_status()?.json().await?;
    Ok(r["hits"].as_array().cloned().unwrap_or_default().iter().map(|h| Hit {
        source: "modrinth".into(),
        id: h["project_id"].as_str().unwrap_or("").into(),
        title: h["title"].as_str().unwrap_or("").into(),
        description: h["description"].as_str().unwrap_or("").into(),
        icon: h["icon_url"].as_str().unwrap_or("").into(),
        downloads: h["downloads"].as_u64().unwrap_or(0),
    }).collect())
}

async fn search_cf(q: &str, kind: &str, mc: &str, loader: &str) -> Result<Vec<Hit>> {
    let class = match kind { "resourcepack" => "12", "shader" => "6552", _ => "6" };
    let mut query = vec![("gameId", "432".to_string()), ("classId", class.into()), ("searchFilter", q.into()), ("pageSize", "20".into()), ("sortField", "2".into()), ("sortOrder", "desc".into())];
    if !mc.is_empty() {
        query.push(("gameVersion", mc.into()));
    }
    if kind == "mod" {
        if let Some(l) = cf_loader(loader) {
            query.push(("modLoaderType", l.into()));
        }
    }
    let r = cf_get("/v1/mods/search", &query).await?;
    Ok(r["data"].as_array().cloned().unwrap_or_default().iter().map(|h| Hit {
        source: "curseforge".into(),
        id: h["id"].to_string(),
        title: h["name"].as_str().unwrap_or("").into(),
        description: h["summary"].as_str().unwrap_or("").into(),
        icon: h["logo"]["thumbnailUrl"].as_str().unwrap_or("").into(),
        downloads: h["downloadCount"].as_f64().unwrap_or(0.0) as u64,
    }).collect())
}

#[tauri::command]
pub async fn search_content(query: String, kind: String, source: String, mc_version: String, loader: String) -> R<Vec<Hit>> {
    let mut out = vec![];
    match source.as_str() {
        "modrinth" => out = search_mr(&query, &kind, &mc_version, &loader).await.map_err(es)?,
        "curseforge" => out = search_cf(&query, &kind, &mc_version, &loader).await.map_err(es)?,
        _ => {
            let (a, b) = tokio::join!(search_mr(&query, &kind, &mc_version, &loader), search_cf(&query, &kind, &mc_version, &loader));
            if a.is_err() && b.is_err() {
                return Err(es(a.err().unwrap()));
            }
            out.extend(a.unwrap_or_default());
            out.extend(b.unwrap_or_default());
            out.sort_by(|x, y| y.downloads.cmp(&x.downloads));
        }
    }
    Ok(out)
}

pub async fn cf_file_url(pid: &str, fid: &str) -> Result<(String, String)> {
    let r = cf_get(&format!("/v1/mods/{pid}/files/{fid}"), &[]).await?;
    let d = &r["data"];
    let name = d["fileName"].as_str().unwrap_or("file.jar").to_string();
    let url = match d["downloadUrl"].as_str() {
        Some(u) => u.to_string(),
        None => {
            let n: u64 = fid.parse()?;
            format!("https://edge.forgecdn.net/files/{}/{}/{}", n / 1000, n % 1000, name)
        }
    };
    Ok((url, name))
}

#[tauri::command]
pub async fn install_content(app: tauri::AppHandle, instance: String, source: String, id: String, kind: String) -> R<()> {
    install_inner(&app, &instance, &source, &id, &kind).await.map_err(es)
}

async fn install_inner(app: &tauri::AppHandle, instance: &str, source: &str, id: &str, kind: &str) -> Result<()> {
    let root = root();
    let inst = load_instance(&root, instance)?;
    let dir = mc_dir(&root, instance).join(folder(kind));
    std::fs::create_dir_all(&dir)?;
    let mut queue = vec![id.to_string()];
    let mut seen = HashSet::new();
    while let Some(pid) = queue.pop() {
        if !seen.insert(pid.clone()) {
            continue;
        }
        if source == "modrinth" {
            let mut q = vec![("game_versions", format!("[\"{}\"]", inst.mc_version))];
            if kind == "mod" && inst.loader != "vanilla" {
                q.push(("loaders", format!("[\"{}\"]", inst.loader)));
            }
            let vs: Value = http().get(format!("https://api.modrinth.com/v2/project/{pid}/version")).query(&q).send().await?.error_for_status()?.json().await?;
            let Some(v) = vs.as_array().and_then(|a| a.first()) else {
                if pid == id { return Err(anyhow!("Нет подходящей версии для {} {}", inst.mc_version, inst.loader)); }
                log(app, format!("Зависимость {pid}: нет подходящей версии"));
                continue;
            };
            let files = v["files"].as_array().cloned().unwrap_or_default();
            let f = files.iter().find(|f| f["primary"].as_bool() == Some(true)).or(files.first()).ok_or_else(|| anyhow!("Нет файлов"))?;
            let name = f["filename"].as_str().unwrap_or("file.jar");
            download(f["url"].as_str().unwrap_or(""), &dir.join(name)).await?;
            log(app, format!("Скачано: {name}"));
            for d in v["dependencies"].as_array().cloned().unwrap_or_default() {
                if d["dependency_type"].as_str() == Some("required") {
                    if let Some(p) = d["project_id"].as_str() {
                        queue.push(p.to_string());
                    }
                }
            }
        } else {
            let mut q = vec![("gameVersion", inst.mc_version.clone()), ("pageSize", "1".to_string())];
            if kind == "mod" {
                if let Some(l) = cf_loader(&inst.loader) {
                    q.push(("modLoaderType", l.into()));
                }
            }
            let r = cf_get(&format!("/v1/mods/{pid}/files"), &q).await?;
            let Some(f) = r["data"].as_array().and_then(|a| a.first()) else {
                if pid == id { return Err(anyhow!("Нет подходящего файла для {} {}", inst.mc_version, inst.loader)); }
                continue;
            };
            let name = f["fileName"].as_str().unwrap_or("file.jar").to_string();
            let fid = f["id"].to_string();
            let (url, _) = cf_file_url(&pid, &fid).await?;
            download(&url, &dir.join(&name)).await?;
            log(app, format!("Скачано: {name}"));
            for d in f["dependencies"].as_array().cloned().unwrap_or_default() {
                if d["relationType"].as_u64() == Some(3) {
                    queue.push(d["modId"].to_string());
                }
            }
        }
    }
    Ok(())
}
