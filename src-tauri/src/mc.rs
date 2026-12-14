use crate::util::*;
use anyhow::{anyhow, Result};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use tauri::AppHandle;

const MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

#[tauri::command]
pub async fn get_versions() -> R<Value> {
    let m: Value = http().get(MANIFEST).send().await.map_err(es)?.json().await.map_err(es)?;
    Ok(m["versions"].clone())
}

pub async fn install_vanilla(root: &Path, id: &str) -> Result<()> {
    let jp = root.join("versions").join(id).join(format!("{id}.json"));
    if !jp.exists() {
        let m: Value = http().get(MANIFEST).send().await?.json().await?;
        let url = m["versions"]
            .as_array()
            .and_then(|a| a.iter().find(|v| v["id"] == id))
            .and_then(|v| v["url"].as_str())
            .ok_or_else(|| anyhow!("Версия {id} не найдена"))?
            .to_string();
        download(&url, &jp).await?;
    }
    let v = load_version(root, id)?;
    if let Some(u) = v["downloads"]["client"]["url"].as_str() {
        download(u, &root.join("versions").join(id).join(format!("{id}.jar"))).await?;
    }
    Ok(())
}

pub fn load_version(root: &Path, id: &str) -> Result<Value> {
    let p = root.join("versions").join(id).join(format!("{id}.json"));
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&p)?)?;
    let Some(parent) = v["inheritsFrom"].as_str().map(String::from) else {
        v["_jar"] = Value::String(id.to_string());
        return Ok(v);
    };
    let mut pv = load_version(root, &parent)?;
    let mut libs = v["libraries"].as_array().cloned().unwrap_or_default();
    libs.extend(pv["libraries"].as_array().cloned().unwrap_or_default());
    for k in ["game", "jvm"] {
        let mut a = pv["arguments"][k].as_array().cloned().unwrap_or_default();
        a.extend(v["arguments"][k].as_array().cloned().unwrap_or_default());
        if !a.is_empty() {
            pv["arguments"][k] = Value::Array(a);
        }
    }
    if let Some(o) = v.as_object() {
        for (k, val) in o {
            if !["libraries", "arguments", "inheritsFrom"].contains(&k.as_str()) {
                pv[k] = val.clone();
            }
        }
    }
    pv["libraries"] = Value::Array(libs);
    Ok(pv)
}

pub fn rules_ok(rules: Option<&Value>) -> bool {
    let Some(arr) = rules.and_then(|r| r.as_array()) else { return true };
    let mut allowed = false;
    for r in arr {
        let act = r["action"].as_str() == Some("allow");
        let mut m = true;
        if let Some(os) = r.get("os") {
            if let Some(n) = os["name"].as_str() {
                if n != "windows" {
                    m = false;
                }
            }
            if os["arch"].as_str() == Some("x86") {
                m = false;
            }
        }
        if let Some(f) = r.get("features").and_then(|f| f.as_object()) {
            for (k, val) in f {
                if val.as_bool().unwrap_or(false) != (k == "has_custom_resolution") {
                    m = false;
                }
            }
        }
        if m {
            allowed = act;
        }
    }
    allowed
}

pub fn maven_path(name: &str) -> String {
    let (n, ext) = match name.split_once('@') {
        Some((a, e)) => (a, e),
        None => (name, "jar"),
    };
    let p: Vec<&str> = n.split(':').collect();
    if p.len() < 3 {
        return n.to_string();
    }
    let cls = if p.len() > 3 { format!("-{}", p[3]) } else { String::new() };
    format!("{}/{}/{}/{}-{}{}.{}", p[0].replace('.', "/"), p[1], p[2], p[1], p[2], cls, ext)
}

pub struct Lib {
    pub path: PathBuf,
    pub url: String,
    pub native: bool,
}

pub fn collect_libs(root: &Path, v: &Value) -> Vec<Lib> {
    let ldir = root.join("libraries");
    let mut out = vec![];
    let mut seen = HashSet::new();
    for l in v["libraries"].as_array().cloned().unwrap_or_default() {
        if !rules_ok(l.get("rules")) {
            continue;
        }
        let name = l["name"].as_str().unwrap_or("");
        let parts: Vec<&str> = name.split(':').collect();
        let key = format!("{}:{}:{}", parts.first().unwrap_or(&""), parts.get(1).unwrap_or(&""), parts.get(3).unwrap_or(&""));
        let art = &l["downloads"]["artifact"];
        if art.is_object() {
            if seen.insert(key) {
                out.push(Lib { path: ldir.join(art["path"].as_str().unwrap_or("x")), url: art["url"].as_str().unwrap_or("").into(), native: false });
            }
        } else if !name.is_empty() && l.get("natives").is_none() {
            if seen.insert(key) {
                let mp = maven_path(name);
                let base = l["url"].as_str().unwrap_or("https://libraries.minecraft.net/");
                out.push(Lib { path: ldir.join(&mp), url: format!("{base}{mp}"), native: false });
            }
        }
        if let Some(cls) = l["natives"]["windows"].as_str() {
            let c = cls.replace("${arch}", "64");
            let a = &l["downloads"]["classifiers"][&c];
            if a.is_object() {
                out.push(Lib { path: ldir.join(a["path"].as_str().unwrap_or("n")), url: a["url"].as_str().unwrap_or("").into(), native: true });
            }
        }
    }
    out
}

pub async fn install_deps(app: &AppHandle, root: &Path, id: &str) -> Result<Value> {
    let v = load_version(root, id)?;
    let jar_id = v["_jar"].as_str().unwrap_or(id).to_string();
    install_vanilla(root, &jar_id).await.ok();
    let libs = collect_libs(root, &v);
    let items: Vec<(String, PathBuf)> = libs
        .iter()
        .filter(|l| !l.url.is_empty() && !l.path.exists())
        .map(|l| (l.url.clone(), l.path.clone()))
        .collect();
    download_all(app, "Библиотеки", items).await?;
    let nd = root.join("versions").join(id).join("natives");
    for l in libs.iter().filter(|l| l.native) {
        let _ = extract_zip(&l.path, &nd, 0);
    }
    let ai = &v["assetIndex"];
    let aid = ai["id"].as_str().unwrap_or("legacy").to_string();
    let ip = root.join("assets").join("indexes").join(format!("{aid}.json"));
    download(ai["url"].as_str().unwrap_or(""), &ip).await?;
    let idx: Value = serde_json::from_str(&std::fs::read_to_string(&ip)?)?;
    let mut items = vec![];
    if let Some(o) = idx["objects"].as_object() {
        for (_, ob) in o {
            if let Some(h) = ob["hash"].as_str() {
                let p = &h[..2];
                items.push((format!("https://resources.download.minecraft.net/{p}/{h}"), root.join("assets").join("objects").join(p).join(h)));
            }
        }
    }
    download_all(app, "Ресурсы игры", items).await?;
    if idx["virtual"].as_bool() == Some(true) {
        if let Some(o) = idx["objects"].as_object() {
            for (n, ob) in o {
                let h = ob["hash"].as_str().unwrap_or("");
                let dst = root.join("assets").join("virtual").join("legacy").join(n);
                if !dst.exists() && h.len() > 2 {
                    if let Some(p) = dst.parent() {
                        std::fs::create_dir_all(p)?;
                    }
                    let _ = std::fs::copy(root.join("assets").join("objects").join(&h[..2]).join(h), &dst);
                }
            }
        }
    }
    Ok(v)
}
