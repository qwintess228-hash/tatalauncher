use crate::util::*;
use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};
use tauri::AppHandle;

pub fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()? {
        let p = e.ok()?.path();
        if p.is_dir() {
            if let Some(r) = find_file(&p, name) {
                return Some(r);
            }
        } else if p.file_name().and_then(|n| n.to_str()) == Some(name) {
            return Some(p);
        }
    }
    None
}

pub async fn ensure_java(app: &AppHandle, root: &Path, major: u32) -> Result<PathBuf> {
    let dir = root.join("runtimes").join(format!("java{major}"));
    if let Some(p) = find_file(&dir, "java.exe") {
        return Ok(p);
    }
    log(app, format!("Скачивание Java {major} (Eclipse Temurin)…"));
    let zip = root.join("runtimes").join(format!("java{major}.zip"));
    let url = format!("https://api.adoptium.net/v3/binary/latest/{major}/ga/windows/x64/jre/hotspot/normal/eclipse");
    download(&url, &zip).await?;
    log(app, "Распаковка Java…");
    extract_zip(&zip, &dir, 1)?;
    let _ = std::fs::remove_file(&zip);
    find_file(&dir, "java.exe").ok_or_else(|| anyhow!("java.exe не найден после распаковки"))
}
