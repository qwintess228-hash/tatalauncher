use crate::java::ensure_java;
use crate::mc;
use crate::util::*;
use anyhow::{anyhow, Result};
use serde_json::Value;
use std::path::Path;
use tauri::AppHandle;

async fn json(url: &str) -> Result<Value> {
    Ok(http().get(url).send().await?.error_for_status()?.json().await?)
}

fn version_dirs(root: &Path) -> Vec<String> {
    std::fs::read_dir(root.join("versions"))
        .map(|r| r.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default()
}

pub async fn install(app: &AppHandle, root: &Path, mc_ver: &str, loader: &str, lv: Option<String>) -> Result<String> {
    mc::install_vanilla(root, mc_ver).await?;
    match loader {
        "vanilla" | "" => Ok(mc_ver.to_string()),
        "fabric" | "quilt" => {
            let base = if loader == "fabric" { "https://meta.fabricmc.net/v2" } else { "https://meta.quiltmc.org/v3" };
            let ver = match lv.filter(|s| !s.is_empty()) {
                Some(v) => v,
                None => {
                    let l = json(&format!("{base}/versions/loader/{mc_ver}")).await?;
                    l[0]["loader"]["version"].as_str().ok_or_else(|| anyhow!("Нет версии {loader} для {mc_ver}"))?.to_string()
                }
            };
            log(app, format!("Установка {loader} {ver}…"));
            let p = json(&format!("{base}/versions/loader/{mc_ver}/{ver}/profile/json")).await?;
            let id = p["id"].as_str().ok_or_else(|| anyhow!("Некорректный профиль"))?.to_string();
            let dir = root.join("versions").join(&id);
            std::fs::create_dir_all(&dir)?;
            std::fs::write(dir.join(format!("{id}.json")), serde_json::to_string_pretty(&p)?)?;
            Ok(id)
        }
        "forge" | "neoforge" => {
            let (ver, url, expected) = if loader == "forge" {
                let v = match lv.filter(|s| !s.is_empty()) {
                    Some(v) => v,
                    None => {
                        let pr = json("https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json").await?;
                        pr["promos"][format!("{mc_ver}-recommended")]
                            .as_str()
                            .or_else(|| pr["promos"][format!("{mc_ver}-latest")].as_str())
                            .ok_or_else(|| anyhow!("Forge для {mc_ver} недоступен"))?
                            .to_string()
                    }
                };
                (v.clone(), format!("https://maven.minecraftforge.net/net/minecraftforge/forge/{mc_ver}-{v}/forge-{mc_ver}-{v}-installer.jar"), format!("{mc_ver}-forge-{v}"))
            } else {
                let v = match lv.filter(|s| !s.is_empty()) {
                    Some(v) => v,
                    None => {
                        let mut it = mc_ver.trim_start_matches("1.").split('.');
                        let minor = it.next().unwrap_or("0");
                        let patch = it.next().unwrap_or("0");
                        let prefix = format!("{minor}.{patch}.");
                        let all = json("https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge").await?;
                        let list: Vec<String> = all["versions"].as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_str().map(String::from)).filter(|x| x.starts_with(&prefix)).collect();
                        list.iter().rev().find(|x| !x.contains("beta")).or(list.last()).cloned().ok_or_else(|| anyhow!("NeoForge для {mc_ver} недоступен"))?
                    }
                };
                (v.clone(), format!("https://maven.neoforged.net/releases/net/neoforged/neoforge/{v}/neoforge-{v}-installer.jar"), format!("neoforge-{v}"))
            };
            if root.join("versions").join(&expected).join(format!("{expected}.json")).exists() {
                return Ok(expected);
            }
            log(app, format!("Скачивание установщика {loader} {ver}…"));
            let inst = root.join("runtimes").join(format!("{loader}-{ver}-installer.jar"));
            download(&url, &inst).await?;
            let vj = mc::load_version(root, mc_ver)?;
            let major = vj["javaVersion"]["majorVersion"].as_u64().unwrap_or(8) as u32;
            let java = ensure_java(app, root, major).await?;
            let lp = root.join("launcher_profiles.json");
            if !lp.exists() {
                std::fs::write(&lp, "{\"profiles\":{}}")?;
            }
            let before = version_dirs(root);
            log(app, "Запуск установщика (может занять несколько минут)…");
            let mut cmd = tokio::process::Command::new(java);
            cmd.arg("-jar").arg(&inst).arg("--installClient").arg(root).current_dir(root);
            let code = run_logged(app, cmd).await?;
            if code != 0 {
                return Err(anyhow!("Установщик {loader} завершился с кодом {code}"));
            }
            if root.join("versions").join(&expected).exists() {
                return Ok(expected);
            }
            version_dirs(root)
                .into_iter()
                .find(|d| !before.contains(d) && d.to_lowercase().contains("forge"))
                .ok_or_else(|| anyhow!("Не найдена установленная версия {loader}"))
        }
        other => Err(anyhow!("Неизвестный загрузчик: {other}")),
    }
}
