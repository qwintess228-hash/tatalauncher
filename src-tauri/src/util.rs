use crate::auth::Account;
use anyhow::Result;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use tauri::{AppHandle, Emitter};
use tokio::io::AsyncWriteExt;

pub type R<T> = std::result::Result<T, String>;
pub fn es<E: std::fmt::Display>(x: E) -> String {
    format!("{x:#}")
}

pub fn http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent("TataLauncher/0.1.0")
            .build()
            .unwrap()
    })
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    pub data_root: String,
    pub ram_mb: u32,
    pub width: u32,
    pub height: u32,
    pub fullscreen: bool,
    pub jvm_args: String,
    pub bg_path: String,
    pub bg_blur: u32,
    pub bg_dim: u32,
    pub accounts: Vec<Account>,
    pub selected: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            data_root: app_dir().to_string_lossy().to_string(),
            ram_mb: 4096,
            width: 854,
            height: 480,
            fullscreen: false,
            jvm_args: String::new(),
            bg_path: String::new(),
            bg_blur: 6,
            bg_dim: 25,
            accounts: vec![],
            selected: String::new(),
        }
    }
}

pub fn app_dir() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("TataLauncher")
}
pub fn load_config() -> Config {
    std::fs::read_to_string(app_dir().join("config.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
pub fn save_config(c: &Config) -> Result<()> {
    std::fs::create_dir_all(app_dir())?;
    std::fs::write(app_dir().join("config.json"), serde_json::to_string_pretty(c)?)?;
    Ok(())
}
pub fn root() -> PathBuf {
    PathBuf::from(load_config().data_root)
}
pub fn ensure_dirs(root: &Path) -> Result<()> {
    for d in ["assets", "libraries", "versions", "runtimes", "skins", "instances"] {
        std::fs::create_dir_all(root.join(d))?;
    }
    Ok(())
}

#[tauri::command]
pub fn get_config() -> Config {
    let c = load_config();
    let _ = ensure_dirs(Path::new(&c.data_root));
    c
}
#[tauri::command]
pub fn save_config_cmd(cfg: Config) -> R<()> {
    save_config(&cfg).map_err(es)
}
#[tauri::command]
pub fn system_ram() -> u64 {
    let mut s = sysinfo::System::new();
    s.refresh_memory();
    (s.total_memory() / 1048576).max(2048)
}
#[tauri::command]
pub fn set_background(path: String) -> R<()> {
    let src = PathBuf::from(&path);
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("png").to_lowercase();
    if !["png", "jpg", "jpeg", "webp", "gif", "mp4", "webm"].contains(&ext.as_str()) {
        return Err("Неподдерживаемый формат".into());
    }
    let mut c = load_config();
    let dir = PathBuf::from(&c.data_root).join("background");
    std::fs::create_dir_all(&dir).map_err(es)?;
    let dst = dir.join(format!("bg.{ext}"));
    std::fs::copy(&src, &dst).map_err(es)?;
    c.bg_path = dst.to_string_lossy().to_string();
    save_config(&c).map_err(es)
}

#[derive(Serialize, Clone)]
pub struct Progress {
    pub label: String,
    pub done: usize,
    pub total: usize,
}
pub fn log(app: &AppHandle, s: impl Into<String>) {
    let _ = app.emit("log", s.into());
}
pub fn progress(app: &AppHandle, label: &str, done: usize, total: usize) {
    let _ = app.emit("progress", Progress { label: label.into(), done, total });
}

pub async fn download(url: &str, path: &Path) -> Result<()> {
    if path.exists() {
        return Ok(());
    }
    if let Some(p) = path.parent() {
        tokio::fs::create_dir_all(p).await?;
    }
    let resp = http().get(url).send().await?.error_for_status()?;
    let tmp = path.with_extension("part");
    let mut f = tokio::fs::File::create(&tmp).await?;
    let mut s = resp.bytes_stream();
    while let Some(c) = s.next().await {
        f.write_all(&c?).await?;
    }
    f.flush().await?;
    drop(f);
    tokio::fs::rename(&tmp, path).await?;
    Ok(())
}

pub async fn download_all(app: &AppHandle, label: &str, items: Vec<(String, PathBuf)>) -> Result<()> {
    let total = items.len();
    let mut done = 0usize;
    progress(app, label, 0, total);
    let mut st = futures::stream::iter(items.into_iter().map(|(u, p)| async move {
        download(&u, &p).await.map_err(|e| anyhow::anyhow!("{u}: {e}"))
    }))
    .buffer_unordered(16);
    while let Some(r) = st.next().await {
        r?;
        done += 1;
        if done % 5 == 0 || done == total {
            progress(app, label, done, total);
        }
    }
    Ok(())
}

pub fn extract_zip(zip_path: &Path, dest: &Path, strip: usize) -> Result<()> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(zip_path)?)?;
    for i in 0..z.len() {
        let mut f = z.by_index(i)?;
        let Some(name) = f.enclosed_name() else { continue };
        let comps: Vec<_> = name.components().skip(strip).collect();
        if comps.is_empty() {
            continue;
        }
        let out = dest.join(comps.iter().collect::<PathBuf>());
        if f.is_dir() {
            std::fs::create_dir_all(&out)?;
        } else {
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p)?;
            }
            let mut o = std::fs::File::create(&out)?;
            std::io::copy(&mut f, &mut o)?;
        }
    }
    Ok(())
}

pub async fn run_logged(app: &AppHandle, mut cmd: tokio::process::Command) -> Result<i32> {
    use tokio::io::{AsyncBufReadExt, BufReader};
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    let mut ch = cmd.spawn()?;
    let o = ch.stdout.take().unwrap();
    let e = ch.stderr.take().unwrap();
    let (a1, a2) = (app.clone(), app.clone());
    let t1 = tokio::spawn(async move {
        let mut l = BufReader::new(o).lines();
        while let Ok(Some(s)) = l.next_line().await {
            log(&a1, s);
        }
    });
    let t2 = tokio::spawn(async move {
        let mut l = BufReader::new(e).lines();
        while let Ok(Some(s)) = l.next_line().await {
            log(&a2, s);
        }
    });
    let st = ch.wait().await?;
    let _ = t1.await;
    let _ = t2.await;
    Ok(st.code().unwrap_or(-1))
}
