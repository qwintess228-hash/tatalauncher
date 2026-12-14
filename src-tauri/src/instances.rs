use crate::{loaders, mc, util::*};
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::AppHandle;

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Instance {
    pub name: String,
    pub mc_version: String,
    pub loader: String,
    pub loader_version: String,
    pub version_id: String,
    pub ram_mb: u32,
    pub jvm_args: String,
}

pub fn inst_dir(root: &Path, name: &str) -> PathBuf {
    root.join("instances").join(name)
}
pub fn mc_dir(root: &Path, name: &str) -> PathBuf {
    inst_dir(root, name).join("minecraft")
}
pub fn load_instance(root: &Path, name: &str) -> Result<Instance> {
    let s = std::fs::read_to_string(inst_dir(root, name).join("instance.json"))?;
    Ok(serde_json::from_str(&s)?)
}

#[tauri::command]
pub fn list_instances() -> Vec<Instance> {
    let root = self::root();
    let mut v: Vec<Instance> = std::fs::read_dir(root.join("instances"))
        .map(|r| r.filter_map(|e| e.ok()).filter_map(|e| load_instance(&root, &e.file_name().to_string_lossy()).ok()).collect())
        .unwrap_or_default();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

fn root() -> PathBuf {
    crate::util::root()
}

pub async fn create_inner(app: &AppHandle, name: &str, mc_version: &str, loader: &str, lv: Option<String>) -> Result<Instance> {
    let root = root();
    ensure_dirs(&root)?;
    let clean: String = name.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect();
    let clean = clean.trim().to_string();
    if clean.is_empty() {
        return Err(anyhow!("Пустое имя инстанса"));
    }
    let mut final_name = clean.clone();
    let mut n = 2;
    while inst_dir(&root, &final_name).exists() {
        final_name = format!("{clean} ({n})");
        n += 1;
    }
    let mcd = mc_dir(&root, &final_name);
    for d in ["mods", "resourcepacks", "shaderpacks", "saves", "config"] {
        std::fs::create_dir_all(mcd.join(d))?;
    }
    std::fs::write(mcd.join("options.txt"), "")?;
    log(app, format!("Создание инстанса {final_name}: {mc_version} / {loader}"));
    let version_id = loaders::install(app, &root, mc_version, loader, lv.clone()).await?;
    mc::install_deps(app, &root, &version_id).await?;
    let inst = Instance {
        name: final_name.clone(),
        mc_version: mc_version.into(),
        loader: loader.into(),
        loader_version: lv.unwrap_or_default(),
        version_id,
        ram_mb: 0,
        jvm_args: String::new(),
    };
    std::fs::write(inst_dir(&root, &final_name).join("instance.json"), serde_json::to_string_pretty(&inst)?)?;
    log(app, "Инстанс создан");
    Ok(inst)
}

#[tauri::command]
pub async fn create_instance(app: AppHandle, name: String, mc_version: String, loader: String) -> R<Instance> {
    let r = create_inner(&app, &name, &mc_version, &loader, None).await.map_err(es);
    progress(&app, "", 0, 0);
    r
}

#[tauri::command]
pub fn delete_instance(name: String) -> R<()> {
    if name.contains("..") || name.contains('/') || name.contains('\\') {
        return Err("Некорректное имя".into());
    }
    std::fs::remove_dir_all(inst_dir(&root(), &name)).map_err(es)
}
