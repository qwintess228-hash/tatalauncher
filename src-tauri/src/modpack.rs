use crate::content::cf_file_url;
use crate::instances::{create_inner, mc_dir};
use crate::util::*;
use anyhow::{anyhow, Result};
use futures::StreamExt;
use serde_json::Value;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use tauri::AppHandle;

fn read_entry(z: &mut zip::ZipArchive<File>, n: &str) -> Option<String> {
    let mut f = z.by_name(n).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).ok()?;
    Some(s.trim_start_matches('\u{feff}').to_string())
}

fn extract_prefix(zp: &Path, prefix: &str, dest: &Path) -> Result<()> {
    let mut z = zip::ZipArchive::new(File::open(zp)?)?;
    for i in 0..z.len() {
        let mut f = z.by_index(i)?;
        let Some(n) = f.enclosed_name() else { continue };
        let Ok(rel) = n.strip_prefix(prefix) else { continue };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let out = dest.join(rel);
        if f.is_dir() {
            std::fs::create_dir_all(&out)?;
        } else {
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p)?;
            }
            let mut o = File::create(&out)?;
            std::io::copy(&mut f, &mut o)?;
        }
    }
    Ok(())
}

fn safe(rel: &str) -> bool {
    !rel.contains("..") && !Path::new(rel).is_absolute() && !rel.starts_with('/') && !rel.starts_with('\\')
}

#[tauri::command]
pub async fn import_modpack(app: AppHandle, path: String) -> R<String> {
    let r = import_inner(&app, &path).await.map_err(es);
    progress(&app, "", 0, 0);
    r
}

async fn import_inner(app: &AppHandle, path: &str) -> Result<String> {
    let zp = PathBuf::from(path);
    let (mr, cf) = {
        let mut z = zip::ZipArchive::new(File::open(&zp)?)?;
        (read_entry(&mut z, "modrinth.index.json"), read_entry(&mut z, "manifest.json"))
    };
    let root = root();
    if let Some(s) = mr {
        let v: Value = serde_json::from_str(&s)?;
        let name = v["name"].as_str().unwrap_or("Modrinth pack").to_string();
        let deps = &v["dependencies"];
        let mc = deps["minecraft"].as_str().ok_or_else(|| anyhow!("В сборке не указана версия Minecraft"))?.to_string();
        let (loader, lv) = [("fabric-loader", "fabric"), ("quilt-loader", "quilt"), ("neoforge", "neoforge"), ("forge", "forge")]
            .iter()
            .find_map(|(k, l)| deps[*k].as_str().map(|x| (l.to_string(), Some(x.to_string()))))
            .unwrap_or(("vanilla".into(), None));
        let inst = create_inner(app, &name, &mc, &loader, lv).await?;
        let mcd = mc_dir(&root, &inst.name);
        let mut items = vec![];
        for f in v["files"].as_array().cloned().unwrap_or_default() {
            if f["env"]["client"].as_str() == Some("unsupported") {
                continue;
            }
            let rel = f["path"].as_str().unwrap_or("");
            let url = f["downloads"][0].as_str().unwrap_or("");
            if safe(rel) && !url.is_empty() {
                items.push((url.to_string(), mcd.join(rel)));
            }
        }
        download_all(app, "Файлы сборки", items).await?;
        extract_prefix(&zp, "overrides", &mcd)?;
        extract_prefix(&zp, "client-overrides", &mcd)?;
        log(app, format!("Сборка «{}» импортирована", inst.name));
        return Ok(inst.name);
    }
    if let Some(s) = cf {
        let v: Value = serde_json::from_str(&s)?;
        let name = v["name"].as_str().unwrap_or("CurseForge pack").to_string();
        let mc = v["minecraft"]["version"].as_str().ok_or_else(|| anyhow!("Нет версии Minecraft"))?.to_string();
        let ml = v["minecraft"]["modLoaders"].as_array().and_then(|a| a.iter().find(|m| m["primary"].as_bool() == Some(true)).or(a.first())).and_then(|m| m["id"].as_str()).unwrap_or("").to_string();
        let (loader, lv) = match ml.split_once('-') {
            Some((l, ver)) if ["forge", "fabric", "neoforge", "quilt"].contains(&l) => (l.to_string(), Some(ver.to_string())),
            _ => ("vanilla".to_string(), None),
        };
        let inst = create_inner(app, &name, &mc, &loader, lv).await?;
        let mcd = mc_dir(&root, &inst.name);
        let files = v["files"].as_array().cloned().unwrap_or_default();
        let total = files.len();
        log(app, format!("Получение ссылок на {total} файлов CurseForge…"));
        let mut st = futures::stream::iter(files.into_iter().map(|f| async move {
            let (p, fl) = (f["projectID"].to_string(), f["fileID"].to_string());
            cf_file_url(&p, &fl).await
        }))
        .buffer_unordered(8);
        let mut items = vec![];
        let mut n = 0;
        while let Some(r) = st.next().await {
            n += 1;
            progress(app, "Получение ссылок", n, total);
            match r {
                Ok((url, fname)) => {
                    let sub = if fname.ends_with(".jar") { "mods" } else { "resourcepacks" };
                    if safe(&fname) {
                        items.push((url, mcd.join(sub).join(fname)));
                    }
                }
                Err(e) => log(app, format!("Пропущен файл: {e}")),
            }
        }
        download_all(app, "Файлы сборки", items).await?;
        let ov = v["overrides"].as_str().unwrap_or("overrides").to_string();
        extract_prefix(&zp, &ov, &mcd)?;
        log(app, format!("Сборка «{}» импортирована", inst.name));
        return Ok(inst.name);
    }
    Err(anyhow!("Не найден modrinth.index.json или manifest.json"))
}
