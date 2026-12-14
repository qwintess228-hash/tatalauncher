use crate::auth::{self};
use crate::instances::{load_instance, mc_dir};
use crate::java::ensure_java;
use crate::mc::{self, collect_libs, rules_ok};
use crate::util::*;
use anyhow::{anyhow, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use tauri::AppHandle;

fn subst(s: &str, m: &HashMap<&str, String>) -> String {
    let mut o = s.to_string();
    for (k, v) in m {
        o = o.replace(&format!("${{{k}}}"), v);
    }
    o
}

fn process(arr: &[Value], m: &HashMap<&str, String>) -> Vec<String> {
    let mut out = vec![];
    for a in arr {
        match a {
            Value::String(s) => out.push(subst(s, m)),
            Value::Object(_) => {
                if rules_ok(a.get("rules")) {
                    match &a["value"] {
                        Value::String(s) => out.push(subst(s, m)),
                        Value::Array(x) => {
                            for y in x {
                                if let Some(s) = y.as_str() {
                                    out.push(subst(s, m));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn split(s: &str) -> Vec<String> {
    s.split_whitespace().map(String::from).collect()
}

#[tauri::command]
pub async fn launch(app: AppHandle, instance: String) -> R<()> {
    launch_inner(&app, &instance).await.map_err(es)
}

async fn launch_inner(app: &AppHandle, name: &str) -> Result<()> {
    let cfg = load_config();
    let root = PathBuf::from(&cfg.data_root);
    let inst = load_instance(&root, name)?;
    let acc = auth::current().await?;
    log(app, format!("Аккаунт: {} ({})", acc.name, acc.kind));
    let v = mc::install_deps(app, &root, &inst.version_id).await?;
    progress(app, "", 0, 0);
    let major = v["javaVersion"]["majorVersion"].as_u64().unwrap_or(8) as u32;
    let java = ensure_java(app, &root, major).await?;
    let gamedir = mc_dir(&root, name);
    let natives = root.join("versions").join(&inst.version_id).join("natives");
    std::fs::create_dir_all(&natives)?;
    let jar_id = v["_jar"].as_str().unwrap_or(&inst.version_id).to_string();
    let mut cp: Vec<String> = collect_libs(&root, &v).iter().filter(|l| !l.native && l.path.exists()).map(|l| l.path.to_string_lossy().to_string()).collect();
    cp.push(root.join("versions").join(&jar_id).join(format!("{jar_id}.jar")).to_string_lossy().to_string());
    let assets_index = v["assetIndex"]["id"].as_str().unwrap_or("legacy").to_string();
    let legacy_assets = root.join("assets").join("virtual").join("legacy");
    let (utype, token) = match acc.kind.as_str() {
        "microsoft" => ("msa", acc.access_token.clone()),
        "elyby" => ("mojang", acc.access_token.clone()),
        _ => ("legacy", "0".to_string()),
    };
    let mut m: HashMap<&str, String> = HashMap::new();
    m.insert("auth_player_name", acc.name.clone());
    m.insert("version_name", inst.version_id.clone());
    m.insert("game_directory", gamedir.to_string_lossy().to_string());
    m.insert("assets_root", root.join("assets").to_string_lossy().to_string());
    m.insert("game_assets", legacy_assets.to_string_lossy().to_string());
    m.insert("assets_index_name", assets_index);
    m.insert("auth_uuid", acc.uuid.clone());
    m.insert("auth_access_token", token.clone());
    m.insert("auth_session", token);
    m.insert("clientid", "tata-launcher".into());
    m.insert("auth_xuid", "0".into());
    m.insert("user_type", utype.into());
    m.insert("version_type", "Tata Launcher".into());
    m.insert("user_properties", "{}".into());
    m.insert("natives_directory", natives.to_string_lossy().to_string());
    m.insert("launcher_name", "TataLauncher".into());
    m.insert("launcher_version", "0.1.0".into());
    m.insert("classpath", cp.join(";"));
    m.insert("classpath_separator", ";".into());
    m.insert("library_directory", root.join("libraries").to_string_lossy().to_string());
    m.insert("resolution_width", cfg.width.to_string());
    m.insert("resolution_height", cfg.height.to_string());
    m.insert("primary_jar", root.join("versions").join(&jar_id).join(format!("{jar_id}.jar")).to_string_lossy().to_string());

    let ram = if inst.ram_mb > 0 { inst.ram_mb } else { cfg.ram_mb };
    let mut args: Vec<String> = vec![];
    if acc.kind == "elyby" {
        let ai = root.join("libraries").join("authlib-injector.jar");
        if !ai.exists() {
            let meta: Value = http().get("https://authlib-injector.yushi.moe/artifact/latest.json").send().await?.json().await?;
            let url = meta["download_url"].as_str().ok_or_else(|| anyhow!("authlib-injector недоступен"))?;
            download(url, &ai).await?;
        }
        args.push(format!("-javaagent:{}=https://authserver.ely.by", ai.to_string_lossy()));
    }
    args.push(format!("-Xmx{ram}M"));
    args.push("-Xms256M".into());
    args.extend(split(&cfg.jvm_args));
    args.extend(split(&inst.jvm_args));
    let jvm = v["arguments"]["jvm"].as_array().cloned().unwrap_or_else(|| {
        vec![Value::from("-Djava.library.path=${natives_directory}"), Value::from("-cp"), Value::from("${classpath}")]
    });
    args.extend(process(&jvm, &m));
    args.push(v["mainClass"].as_str().ok_or_else(|| anyhow!("Нет mainClass"))?.to_string());
    if let Some(g) = v["arguments"]["game"].as_array() {
        args.extend(process(g, &m));
    } else if let Some(s) = v["minecraftArguments"].as_str() {
        args.extend(split(s).iter().map(|x| subst(x, &m)));
        if !cfg.fullscreen {
            args.extend(["--width".into(), cfg.width.to_string(), "--height".into(), cfg.height.to_string()]);
        }
    }
    if cfg.fullscreen {
        args.push("--fullscreen".into());
    }
    log(app, format!("Запуск: {} (Java {major})", inst.version_id));
    let mut cmd = tokio::process::Command::new(java);
    cmd.args(&args).current_dir(&gamedir);
    let code = run_logged(app, cmd).await?;
    log(app, format!("Процесс игры завершился, код {code}"));
    Ok(())
}
