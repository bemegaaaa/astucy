// Engine de launch do Astucy — protocolo: docs/minecraft-launch-protocol.md.
// Regras de ouro seguidas:
//  - `arguments.jvm` do JSON da versão LITERALMENTE (nada hardcodado de layout)
//  - natives 26.x: jars no classpath, SEM extração de DLL; só criar os dirs vazios
//  - classpath explícito, SEM wildcard
//  - argv com token é redigido em QUALQUER log/evento
//  - modo offline: nick + uuid offline (v3 md5 "OfflinePlayer:<nick>"), accessToken "0"

use serde_json::{json, Value};
use std::collections::HashMap;
#[cfg(windows)]
use std::os::windows::process::CommandExt; // creation_flags (silencioso, sem console)
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter};

fn silence_cmd(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub fn config_base_dir() -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        let appdata = std::env::var("APPDATA").map_err(|_| "APPDATA não definido".to_string())?;
        return Ok(Path::new(&appdata).join("com.astucy.launcher"));
    }
    #[cfg(not(windows))]
    {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return Ok(Path::new(&xdg).join("com.astucy.launcher"));
        }
        let home = std::env::var("HOME").map_err(|_| "HOME não definido".to_string())?;
        Ok(Path::new(&home).join(".config").join("com.astucy.launcher"))
    }
}

pub fn data_base_dir() -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        let local = std::env::var("LOCALAPPDATA").map_err(|_| "LOCALAPPDATA não definido".to_string())?;
        return Ok(Path::new(&local).join("astucy"));
    }
    #[cfg(not(windows))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
            && !xdg.is_empty()
        {
            return Ok(Path::new(&xdg).join("astucy"));
        }
        let home = std::env::var("HOME").map_err(|_| "HOME não definido".to_string())?;
        Ok(Path::new(&home).join(".local").join("share").join("astucy"))
    }
}

pub fn open_path_in_fm(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut cmd = std::process::Command::new("explorer");
        cmd.arg(path);
        silence_cmd(&mut cmd)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("abrir {}: {e}", path.display()))
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("abrir {}: {e}", path.display()))
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("abrir {}: {e}", path.display()))
    }
}

const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const USER_AGENT: &str = "AstucyLauncher/0.1 (privado)";

/// Jogo aberto por este launcher (para trocar de conta sem dois processos
/// disputando a mesma pasta .minecraft).
static GAME: std::sync::Mutex<Option<std::process::Child>> = std::sync::Mutex::new(None);

/// Espera o jogo anterior fechar antes de abrir outro (troca de conta no
/// menu do R-SHIFT). No uso normal não existe jogo rodando: retorna na hora.
fn wait_previous_game() {
    let previous = GAME.lock().ok().and_then(|mut g| g.take());
    let Some(mut child) = previous else {
        return;
    };
    for _ in 0..160 {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(250)),
            Err(_) => break,
        }
    }
}

/* ================================================================
 * estruturas de progresso
 * ================================================================ */

fn stage(app: Option<&AppHandle>, stage: &str, index: usize, total: usize, detail: &str) {
    if let Ok(mut s) = LAST_STAGE.lock() {
        *s = format!("{stage}: {detail}");
    }
    if let Some(app) = app {
        let _ = app.emit(
            "launch://stage",
            json!({ "stage": stage, "index": index, "total": total, "detail": detail }),
        );
    }
}

/// Última etapa do launch (a UI nativa lê isso em vez de eventos).
static LAST_STAGE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Etapa atual do motor, para a UI nativa mostrar progresso.
pub fn last_stage() -> String {
    LAST_STAGE.lock().map(|s| s.clone()).unwrap_or_default()
}

fn fail(app: Option<&AppHandle>, msg: &str) -> String {
    if let Some(app) = app {
        let _ = app.emit("launch://error", json!({ "message": msg }));
    }
    msg.to_string()
}

/* ================================================================
 * caminhos
 * ================================================================ */
struct Paths {
    mc: PathBuf,    // %APPDATA%\.minecraft
    meta: PathBuf,  // %LOCALAPPDATA%\astucy\meta
    natives: PathBuf,
}

// ---------- tema visual (resource pack do Astucy) ----------
// As fontes vivem no jar do mod. O pack existe só para garantir a entrada em
// resourcePacks; nada de fonte aqui — assim ele nunca sobrescreve o jar.

const THEME_PACK_META: &str = r#"{"pack":{"description":"Astucy UI (SIL OFL)","min_format":[88,0],"max_format":[88,0]}}"#;

/// Instala o pack de tema do Astucy no gameDir (resource pack real,
/// sempre acima do vanilla pela ordem do options.txt). Não toca em nada
/// além do próprio pack e da lista `resourcePacks` do options.txt.
fn ensure_theme_pack(gamedir: &Path) -> Result<(), String> {
    let pack = gamedir.join("resourcepacks").join("astucy-theme");
    let mk = |d: &Path| std::fs::create_dir_all(d).map_err(|e| format!("pack theme: {e}"));
    mk(&pack)?;

    // versões antigas do tema carregavam fontes Poppins/Inter (e sobrescreviam
    // o jar). Remove a pasta inteira: as fontes agora vêm só do mod.
    let assets = pack.join("assets");
    if assets.exists() {
        let _ = std::fs::remove_dir_all(&assets);
    }

    std::fs::write(pack.join("pack.mcmeta"), THEME_PACK_META.as_bytes())
        .map_err(|e| format!("pack {pack:?}: {e}"))?;

    // options.txt: garantir "file/astucy-theme" em resourcePacks
    let opt_path = gamedir.join("options.txt");
    let raw = std::fs::read_to_string(&opt_path).unwrap_or_default();
    let mut found = false;
    let mut out_lines: Vec<String> = Vec::new();
    for line in raw.lines() {
        if line.starts_with("resourcePacks:") {
            found = true;
            let patched = ensure_pack_entry(line, "file/astucy-theme")?;
            out_lines.push(patched);
        } else {
            out_lines.push(line.to_string());
        }
    }
    if !found {
        out_lines.push("resourcePacks:[\"vanilla\",\"file/astucy-theme\"]".to_string());
    }
    let mut body = out_lines.join("\n");
    if !raw.is_empty() && raw.ends_with('\n') {
        body.push('\n');
    }
    std::fs::write(&opt_path, body).map_err(|e| format!("options.txt: {e}"))?;
    Ok(())
}

fn ensure_pack_entry(line: &str, pack: &str) -> Result<String, String> {
    let open = match line.find('[') { Some(i) => i, None => return Ok(line.to_string()) };
    let close = match line.rfind(']') { Some(i) => i, None => return Ok(line.to_string()) };
    let inside = &line[open + 1..close];
    let mut items: Vec<String> = inside
        .split(',')
        .map(|s| s.trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty())
        .filter(|s| !s.contains("astucy-theme"))
        .collect();
    // vanilla sempre primeiro; o tema logo depois (vence providers de fonte)
    if !items.iter().any(|s| s == "vanilla") {
        items.insert(0, "vanilla".to_string());
    }
    if !items.iter().any(|s| s.contains("astucy-theme")) {
        let pos = if items.len() > 1 { 1 } else { items.len() };
        items.insert(pos, pack.to_string());
    }
    let joined = items
        .iter()
        .map(|s| format!("\"{s}\""))
        .collect::<Vec<_>>()
        .join(",");
    Ok(format!("resourcePacks:[{joined}]"))
}

fn paths(version: &str) -> Result<Paths, String> {
    let mc = mc_root();
    let data = data_base_dir()?;
    let meta = data.join("meta");
    let natives = data.join("natives").join(version);
    for d in [&meta, &mc.join("libraries"), &mc.join("assets"), &mc.join("versions"),
              &natives.join("java"), &natives.join("jna"), &natives.join("lwjgl"), &natives.join("netty")] {
        std::fs::create_dir_all(d).map_err(|e| format!("criar dir {d:?}: {e}"))?;
    }
    Ok(Paths { mc, meta, natives })
}

fn meta_dir() -> PathBuf {
    let d = data_base_dir()
        .map(|l| l.join("meta"))
        .unwrap_or_else(|_| PathBuf::from("astucy-meta"));
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn mc_root() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(a) = std::env::var("APPDATA") {
            return Path::new(&a).join(".minecraft");
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(h) = std::env::var("HOME") {
            return Path::new(&h).join(".minecraft");
        }
    }
    PathBuf::from(".minecraft")
}

/* ================================================================
 * catálogo de versões (Mojang) + download sob demanda
 * ================================================================ */

#[derive(serde::Serialize, Clone)]
pub struct CatalogEntry {
    pub id: String,
    pub kind: String,
    pub released: String,
    pub installed: bool,
    /// roda com o client Astucy (26.x, 1.21.4, 1.20.1, 1.8.9, 1.7.10)
    pub client: bool,
}

/// Versões nativas em Rust suportadas pelo Astucy Client.
fn is_client_version(id: &str) -> bool {
    rust_target_version(id).is_some()
}

/// Catálogo começa em 1.7.10 (ainda roda com Java 8/LWJGL 2) e só inclui
/// lançamentos estáveis — nada de beta/alpha/snapshot.
fn supported_release(id: &str) -> bool {
    let mut parts = id.split('.');
    let major = match parts.next().and_then(|s| s.parse::<u32>().ok()) {
        Some(v) => v,
        None => return false,
    };
    if major >= 26 {
        return true;
    }
    if major != 1 {
        return false;
    }
    let minor = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    if minor != 7 {
        return minor > 7;
    }
    let patch = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    patch >= 10
}

/// Lista completa da Mojang (release/snapshot/alpha/beta) - independe do
/// que já existe na máquina. `installed` só marca o que já foi baixado.
fn rust_target_version(id: &str) -> Option<&'static str> {
    match id.trim() {
        "26.3 (Rust)" | "26.3-rust" => Some("26.3"),
        "1.8.9 (Rust)" | "1.8.9-rust" => Some("1.8.9"),
        _ => None,
    }
}

pub fn catalog(_force: bool) -> Result<Vec<CatalogEntry>, String> {
    let dir_263 = mc_root().join("versions").join("26.3");
    let res_ready = horizon_resources_dir()
        .map(|d| d.join("horizon-resources.json").exists())
        .unwrap_or(false);
    let ready_263 = res_ready
        || (dir_263.join("26.3.json").exists() && dir_263.join("26.3.jar").exists());
    let bin_ready = horizon_available();
    Ok(vec![
        CatalogEntry {
            id: "26.3 (Rust)".to_string(),
            kind: "release".to_string(),
            released: "Versão principal · 26.3".to_string(),
            installed: bin_ready && ready_263,
            client: true,
        },
        CatalogEntry {
            id: "1.8.9 (Rust)".to_string(),
            kind: "beta".to_string(),
            released: "Em beta · 1.8.9 PvP".to_string(),
            installed: bin_ready && ready_263,
            client: true,
        },
    ])
}

/// Baixa (se faltar) o JSON da versão e o jar do cliente direto da Mojang.
/// Bibliotecas e assets continuam sendo verificados no launch, como antes.
pub fn ensure_version(app: Option<&AppHandle>, id: &str) -> Result<(), String> {
    let id = if rust_target_version(id).is_some() {
        "26.3"
    } else {
        id
    };
    let dir = mc_root().join("versions").join(id);
    let json_path = dir.join(format!("{id}.json"));
    let jar_path = dir.join(format!("{id}.jar"));

    let manifest = fetch_json(MANIFEST_URL, Some(&meta_dir().join("version_manifest_v2.json")))?;
    let entry = manifest
        .get("versions")
        .and_then(|v| v.as_array())
        .and_then(|list| {
            list.iter()
                .find(|v| v.get("id").and_then(|s| s.as_str()) == Some(id))
        })
        .cloned()
        .ok_or_else(|| format!("A versão {id} não existe no catálogo da Mojang"))?;

    if !json_path.exists() {
        let url = entry
            .get("url")
            .and_then(|s| s.as_str())
            .ok_or("manifest sem url da versão")?;
        let sha1 = entry.get("sha1").and_then(|s| s.as_str());
        if let Some(a) = app {
            stage(Some(a), "versão", 0, 2, &format!("baixando {id}.json"));
        }
        std::fs::create_dir_all(&dir).map_err(|e| format!("dir {}: {e}", dir.display()))?;
        download_to(url, &json_path, sha1)?;
    }

    let raw = std::fs::read_to_string(&json_path).map_err(|e| format!("json {id}: {e}"))?;
    let v: Value = serde_json::from_str(&raw).map_err(|e| format!("json {id}: {e}"))?;

    if !jar_path.exists() {
        if let Some(client) = v.get("downloads").and_then(|d| d.get("client")) {
            let url = client.get("url").and_then(|s| s.as_str()).unwrap_or("");
            let sha1 = client.get("sha1").and_then(|s| s.as_str());
            if !url.is_empty() {
                if let Some(a) = app {
                    stage(Some(a), "versão", 1, 2, &format!("baixando {id}.jar"));
                }
                download_to(url, &jar_path, sha1)?;
            }
        }
    }
    Ok(())
}

/* ================================================================
 * http + cache em disco
 * ================================================================ */

fn http() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .build()
        .map_err(|e| format!("http client: {e}"))
}

fn fetch_json(url: &str, cache: Option<&Path>) -> Result<Value, String> {
    if let Some(c) = cache {
        if let Ok(raw) = std::fs::read_to_string(c) {
            if let Ok(v) = serde_json::from_str(&raw) {
                return Ok(v);
            }
        }
    }
    let body = http()?
        .get(url)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("GET {url}: {e}"))?
        .text()
        .map_err(|e| format!("corpo {url}: {e}"))?;
    if let Some(c) = cache {
        let _ = std::fs::write(c, &body);
    }
    serde_json::from_str(&body).map_err(|e| format!("json {url}: {e}"))
}

/// Diz ao Windows para rodar esse binário na GPU dedicada.
#[cfg(windows)]
fn expose_gpu(bin: &Path) {
    let exe = bin.to_string_lossy().to_string();
    let mut cmd = std::process::Command::new("reg");
    cmd.args([
        "add",
        r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences",
        "/v",
        &exe,
        "/t",
        "REG_SZ",
        "/d",
        "GpuPreference=2;",
        "/f",
    ])
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null());
    let _ = silence_cmd(&mut cmd).status();
}

#[cfg(not(windows))]
fn expose_gpu(_bin: &Path) {}

fn download_to(url: &str, dest: &Path, sha1: Option<&str>) -> Result<(), String> {
    if dest.exists() {
        if let Some(want) = sha1 {
            // cache por (tamanho, mtime): evita re-hashear ~200 jars a cada launch
            if verified_hit(dest, want) {
                return Ok(());
            }
            if let Ok(bytes) = std::fs::read(dest) {
                if sha1_hex(&bytes) == want {
                    verified_put(dest, want);
                    return Ok(());
                }
            }
        } else {
            return Ok(());
        }
    }
    let bytes = http()?
        .get(url)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("GET {url}: {e}"))?
        .bytes()
        .map_err(|e| format!("bytes {url}: {e}"))?;
    if let Some(want) = sha1 {
        let got = sha1_hex(&bytes);
        if got != want {
            return Err(format!("sha1 divergente em {url}: {got} != {want}"));
        }
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("dir {parent:?}: {e}"))?;
    }
    std::fs::write(dest, &bytes).map_err(|e| format!("gravar {dest:?}: {e}"))?;
    if let Some(want) = sha1 {
        verified_put(dest, want);
    }
    Ok(())
}

/* ------------------------------------------------------------------ */
/* cache de integridade (tamanho + mtime → não re-hasheia todo launch) */
/* ------------------------------------------------------------------ */

#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct Verified {
    size: u64,
    mtime: u64,
    sha1: String,
}

static VERIFIED: std::sync::Mutex<Option<HashMap<String, Verified>>> = std::sync::Mutex::new(None);

fn verified_path() -> Option<PathBuf> {
    Some(config_base_dir().ok()?.join("verified.json"))
}

fn with_verified<R>(f: impl FnOnce(&mut HashMap<String, Verified>) -> R) -> R {
    let mut guard = VERIFIED.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let map = verified_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        *guard = Some(map);
    }
    f(guard.as_mut().unwrap())
}

fn meta_key(path: &Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(path).ok()?;
    let mtime = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some((m.len(), mtime))
}

fn verified_hit(path: &Path, sha1: &str) -> bool {
    let Some((size, mtime)) = meta_key(path) else {
        return false;
    };
    let key = path.to_string_lossy().to_string();
    with_verified(|m| {
        m.get(&key)
            .map(|v| v.size == size && v.mtime == mtime && v.sha1 == sha1)
            .unwrap_or(false)
    })
}

fn verified_put(path: &Path, sha1: &str) {
    if let Some((size, mtime)) = meta_key(path) {
        let key = path.to_string_lossy().to_string();
        with_verified(|m| {
            m.insert(
                key,
                Verified {
                    size,
                    mtime,
                    sha1: sha1.to_string(),
                },
            );
        });
    }
}

/// Grava o cache uma vez por launch (não a cada arquivo).
fn verified_flush() {
    let map = with_verified(|m| m.clone());
    if let Some(p) = verified_path() {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string(&map) {
            let _ = std::fs::write(p, text);
        }
    }
}

fn sha1_hex(bytes: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    let mut h = Sha1::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/* ================================================================
 * resolução da versão (herança fabric → vanilla)
 * ================================================================ */

/// Chave (group:artifact, is_natives) para o filho (Fabric) sobrescrever libs do pai (ex.: LWJGL 2.9.4 vs 2.9.1).
fn library_override_key(lib: &Value) -> Option<(String, bool)> {
    let name = lib.get("name").and_then(|n| n.as_str())?;
    let mut parts = name.split(':');
    let g = parts.next()?;
    let a = parts.next()?;
    let is_natives = lib.get("natives").is_some();
    Some((format!("{g}:{a}"), is_natives))
}

fn merge_libraries(parent: &Value, child: &Value) -> Vec<Value> {
    let child_libs = child
        .get("libraries")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let child_keys: std::collections::HashSet<(String, bool)> = child_libs
        .iter()
        .filter(|l| rules_allow(l.get("rules")))
        .filter_map(library_override_key)
        .collect();

    let mut libs = Vec::new();
    if let Some(parent_libs) = parent.get("libraries").and_then(|v| v.as_array()) {
        for lib in parent_libs {
            if let Some(key) = library_override_key(lib)
                && child_keys.contains(&key)
            {
                continue;
            }
            libs.push(lib.clone());
        }
    }
    libs.extend(child_libs);
    libs
}

fn version_json(mc: &Path, name: &str) -> Result<Value, String> {
    let path = mc.join("versions").join(name).join(format!("{name}.json"));
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("versão {name}: {e}"))?;
    let mut leaf: Value = serde_json::from_str(&raw).map_err(|e| format!("json {name}: {e}"))?;

    // merge da cadeia inheritsFrom (fabric herda do vanilla)
    let mut merged = leaf.take();
    let mut guard = 0;
    while let Some(parent_id) = merged.get("inheritsFrom").and_then(|v| v.as_str()) {
        guard += 1;
        if guard > 5 {
            return Err("cadeia inheritsFrom cíclica".into());
        }
        let parent_path = mc
            .join("versions")
            .join(parent_id)
            .join(format!("{parent_id}.json"));
        let praw = std::fs::read_to_string(&parent_path)
            .map_err(|e| format!("versão base {parent_id}: {e}"))?;
        let parent: Value = serde_json::from_str(&praw).map_err(|e| e.to_string())?;

        // filho tem precedência (inclusive substituindo LWJGL antigo do vanilla)
        let libs = merge_libraries(&parent, &merged);
        let mut m = parent;
        merge_missing(&mut m, &merged);
        m["libraries"] = Value::Array(libs);
        if m.get("jar").is_none() {
            m["jar"] = json!(parent_id);
        }
        merged = m;
    }
    Ok(merged)
}

/// sobrepõe os campos do filho sobre o pai (mainClass, assetIndex…).
/// `arguments` é especial: CONCATENA (pai primeiro, filho acrescenta) —
/// substituir perderia os args vanilla (jvm flags + game args) e quebrava o JVM.
fn merge_missing(parent: &mut Value, child: &Value) {
    if let (Some(pm), Some(cm)) = (parent.as_object_mut(), child.as_object()) {
        for (k, v) in cm {
            if k == "libraries" || k == "inheritsFrom" {
                continue;
            }
            if k == "arguments" {
                let mut merged_args = pm.get("arguments").cloned().unwrap_or_else(|| json!({}));
                if let (Some(ma), Some(ca)) = (merged_args.as_object_mut(), v.as_object()) {
                    for key in ["game", "jvm"] {
                        let mut list: Vec<Value> = ma
                            .get(key)
                            .and_then(|x| x.as_array())
                            .cloned()
                            .unwrap_or_default();
                        if let Some(child_list) = ca.get(key).and_then(|x| x.as_array()) {
                            list.extend(child_list.iter().cloned());
                        }
                        if !list.is_empty() {
                            ma.insert(key.to_string(), Value::Array(list));
                        }
                    }
                }
                pm.insert(k.clone(), merged_args);
                continue;
            }
            if !pm.contains_key(k) || k == "mainClass" || k == "assetIndex" {
                pm.insert(k.clone(), v.clone());
            }
        }
    }
}

/* ================================================================
 * regras de bibliotecas/argumentos
 * ================================================================ */

fn rules_allow(rules: Option<&Value>) -> bool {
    let Some(rules) = rules.and_then(|v| v.as_array()) else {
        return true; // sem regras = permitido
    };
    if rules.is_empty() {
        return true;
    }
    let mut allowed = false;
    for rule in rules {
        let action = rule.get("action").and_then(|v| v.as_str()).unwrap_or("allow");
        let os_ok = rule
            .get("os")
            .and_then(|o| o.get("name"))
            .and_then(|v| v.as_str())
            .map(|n| n == "windows")
            .unwrap_or(true);
        // features: pedimos nenhuma feature extra; regra com feature exigida não casa
        let feat_ok = rule
            .get("features")
            .and_then(|f| f.as_object())
            .map(|f| f.is_empty())
            .unwrap_or(true);
        if os_ok && feat_ok {
            allowed = action == "allow";
        }
    }
    allowed
}

/* ================================================================
 * bibliotecas → classpath (natives 26.x ficam NO classpath, sem extrair)
 * ================================================================ */

/// name maven ("org.ow2.asm:asm:9.10.1") + classifier opcional → caminho relativo no repositório.
fn maven_rel_with_classifier(gav: &str, classifier: Option<&str>) -> Option<String> {
    let parts: Vec<&str> = gav.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let (g, a, v) = (parts[0], parts[1], parts[2]);
    match classifier {
        Some(cls) if !cls.is_empty() => {
            Some(format!("{}/{a}/{v}/{a}-{v}-{cls}.jar", g.replace('.', "/")))
        }
        _ => Some(format!("{}/{a}/{v}/{a}-{v}.jar", g.replace('.', "/"))),
    }
}

fn maven_rel(gav: &str) -> Option<String> {
    maven_rel_with_classifier(gav, None)
}

fn resolve_libraries(v: &Value, libs_dir: &Path, natives_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut cp = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let Some(libs) = v.get("libraries").and_then(|l| l.as_array()) else {
        return Ok(cp);
    };
    for lib in libs {
        if !rules_allow(lib.get("rules")) {
            continue;
        }
        // versões antigas (≤ 1.12): DLLs em jars separados, precisam ser
        // extraídas — o LWJGL 2 não abre jar, procura o arquivo solto.
        let mut has_maven_natives = false;
        if let Some(cls) = lib
            .get("natives")
            .and_then(|n| n.get("windows"))
            .and_then(|s| s.as_str())
        {
            let cls = cls.replace(
                "${arch}",
                if cfg!(target_pointer_width = "64") { "64" } else { "32" },
            );
            if let Some(art) = lib
                .get("downloads")
                .and_then(|d| d.get("classifiers"))
                .and_then(|c| c.get(&cls))
            {
                let url = art.get("url").and_then(|u| u.as_str()).unwrap_or("");
                let sha1 = art.get("sha1").and_then(|s| s.as_str());
                let rel = art.get("path").and_then(|p| p.as_str()).unwrap_or("");
                if !url.is_empty() && !rel.is_empty() {
                    let jar = libs_dir.join(rel);
                    download_to(url, &jar, sha1)?;
                    unzip_natives(&jar, natives_dir)?;
                }
            } else if lib.get("downloads").is_none()
                && let Some(name) = lib.get("name").and_then(|n| n.as_str())
                && let Some(rel) = maven_rel_with_classifier(name, Some(&cls))
            {
                // formato Legacy Fabric (name + url + natives sem bloco `downloads`)
                has_maven_natives = true;
                let base = lib
                    .get("url")
                    .and_then(|u| u.as_str())
                    .unwrap_or("https://maven.fabricmc.net/");
                let base = if base.ends_with('/') {
                    base.to_string()
                } else {
                    format!("{base}/")
                };
                let jar = libs_dir.join(&rel);
                if !jar.exists() {
                    let sha1 = lib.get("sha1").and_then(|s| s.as_str());
                    download_to(&format!("{base}{rel}"), &jar, sha1)?;
                }
                unzip_natives(&jar, natives_dir)?;
            }
        }
        let Some(artifact) = lib
            .get("downloads")
            .and_then(|d| d.get("artifact"))
        else {
            // tem bloco `downloads` sem artifact, ou natives Maven já extraídas acima
            if lib.get("downloads").is_some() || has_maven_natives {
                continue;
            }
            // formato Fabric (name + url de maven): g:a:v → caminho maven
            let Some(name) = lib.get("name").and_then(|n| n.as_str()) else {
                continue;
            };
            let Some(rel) = maven_rel(name) else {
                continue;
            };
            if !seen.insert(rel.clone()) {
                continue;
            }
            let dest = libs_dir.join(&rel);
            if !dest.exists() {
                let base = lib
                    .get("url")
                    .and_then(|u| u.as_str())
                    .unwrap_or("https://maven.fabricmc.net/");
                let base = if base.ends_with('/') {
                    base.to_string()
                } else {
                    format!("{base}/")
                };
                let sha1 = lib.get("sha1").and_then(|s| s.as_str());
                download_to(&format!("{}{}", base, rel), &dest, sha1)?;
            }
            cp.push(dest);
            continue;
        };
        let Some(rel) = artifact.get("path").and_then(|p| p.as_str()) else {
            continue;
        };
        if !seen.insert(rel.to_string()) {
            continue;
        }
        let dest = libs_dir.join(rel);
        let url = artifact.get("url").and_then(|u| u.as_str()).unwrap_or("");
        let sha1 = artifact.get("sha1").and_then(|s| s.as_str());
        if !url.is_empty() {
            download_to(url, &dest, sha1)?;
        }
        cp.push(dest);
    }
    Ok(cp)
}

/// Extrai só as bibliotecas nativas (.dll) de um jar para a pasta do LWJGL.
fn unzip_natives(jar: &Path, dest: &Path) -> Result<(), String> {
    use std::io::Read;
    let file = std::fs::File::open(jar).map_err(|e| format!("abrir {}: {e}", jar.display()))?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|e| format!("zip {}: {e}", jar.display()))?;
    std::fs::create_dir_all(dest).ok();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        if name.starts_with("META-INF/")
            || name.ends_with(".class")
            || name.ends_with(".java")
            || name.ends_with(".sha1")
        {
            continue;
        }
        let Some(base) = Path::new(&name)
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_string())
        else {
            continue;
        };
        let out = dest.join(&base);
        if out.exists() {
            continue;
        }
        let mut buf = Vec::new();
        entry
            .read_to_end(&mut buf)
            .map_err(|e| format!("{name}: {e}"))?;
        std::fs::write(&out, buf).map_err(|e| format!("gravar {}: {e}", out.display()))?;
    }
    Ok(())
}

fn ensure_assets(app: Option<&AppHandle>, v: &Value, mc: &Path) -> Result<PathBuf, String> {
    let idx = v
        .get("assetIndex")
        .ok_or("assetIndex ausente no JSON da versão")?;
    let id = idx.get("id").and_then(|s| s.as_str()).unwrap_or("legacy");
    let url = idx.get("url").and_then(|s| s.as_str()).unwrap_or("");
    let sha1 = idx.get("sha1").and_then(|s| s.as_str());

    let indexes = mc.join("assets").join("indexes");
    let index_path = indexes.join(format!("{id}.json"));
    if !url.is_empty() {
        download_to(url, &index_path, sha1)?;
    }

    let raw = std::fs::read_to_string(&index_path).map_err(|e| format!("index {id}: {e}"))?;
    let index: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let objects = index
        .get("objects")
        .and_then(|o| o.as_object())
        .ok_or("objects ausente no asset index")?;

    let total = objects.len();
    let objects_dir = mc.join("assets").join("objects");
    let mut done = 0usize;
    let mut errors = 0usize;
    for (_name, meta) in objects {
        let hash = meta.get("hash").and_then(|h| h.as_str()).unwrap_or("");
        if hash.len() < 2 {
            continue;
        }
        let dest = objects_dir.join(&hash[0..2]).join(hash);
        if dest.exists() {
            done += 1;
            continue;
        }
        let url = format!("https://resources.download.minecraft.net/{}/{}", &hash[0..2], hash);
        match download_to(&url, &dest, Some(hash)) {
            Ok(()) => done += 1,
            Err(e) => {
                errors += 1;
                if errors < 4 {
                    eprintln!("[astucy] asset falhou: {e}");
                }
            }
        }
        if done % 200 == 0 {
            stage(app, "assets", done, total, "baixando objetos");
        }
    }
    if errors > 0 {
        return Err(format!("{errors} assets com falha (rede?). Repita o launch."));
    }
    Ok(mc.join("assets"))
}

/* ================================================================
 * java
 * ================================================================ */

/// Versão major do Java (parse de `java -version`): "1.8.0" → 8, "21.0.3" → 21.
fn java_major(path: &Path) -> Option<u32> {
    // javaw.exe não escreve no console — sondar o java.exe irmão
    let probe = if path.file_name().map(|n| n.to_string_lossy().eq_ignore_ascii_case("javaw.exe")).unwrap_or(false) {
        path.with_file_name("java.exe")
    } else {
        path.to_path_buf()
    };
    let mut cmd = std::process::Command::new(&probe);
    cmd.arg("-version");
    let out = silence_cmd(&mut cmd).output().ok()?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let start = text.find("version \"")? + 9;
    let end = text[start..].find('"')? + start;
    let ver = &text[start..end];
    let mut parts = ver.split('.');
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 {
        parts.next()?.parse().ok()
    } else {
        Some(first)
    }
}

/// Ajustes do usuário lidos do settings.json do launcher (plugin store).
/// Chaves: "settings.ram" (MB), "settings.res_w", "settings.res_h", "settings.jvm".
/// Defaults conservadores quando ausentes (RAM 2560, resolução 1280×720).
#[derive(Default, Clone)]
pub struct UserSettings {
    pub ram: u32,
    pub res_w: u32,
    pub res_h: u32,
    pub rust_engine: bool,
    jvm: Option<String>,
}

fn load_user_settings() -> UserSettings {
    let mut s = UserSettings {
        ram: 2560,
        res_w: 1280,
        res_h: 720,
        rust_engine: true,
        jvm: None,
    };
    let Ok(dir) = config_base_dir() else {
        return s;
    };
    let path = dir.join("settings.json");
    let Ok(text) = std::fs::read_to_string(path) else {
        return s;
    };
    let Ok(d) = serde_json::from_str::<serde_json::Value>(&text) else {
        return s;
    };
    if let Some(v) = d.get("settings.ram").and_then(|x| x.as_u64()) {
        if (512..=65536).contains(&v) {
            s.ram = v as u32;
        }
    }
    if let Some(v) = d.get("settings.res_w").and_then(|x| x.as_u64()) {
        if (640..=7680).contains(&v) {
            s.res_w = v as u32;
        }
    }
    if let Some(v) = d.get("settings.res_h").and_then(|x| x.as_u64()) {
        if (480..=4320).contains(&v) {
            s.res_h = v as u32;
        }
    }
    if let Some(v) = d.get("settings.rust_engine").and_then(|x| x.as_bool()) {
        s.rust_engine = v;
    }
    if let Some(j) = d.get("settings.jvm").and_then(|x| x.as_str()) {
        let clean = j.trim().to_string();
        if !clean.is_empty() {
            s.jvm = Some(clean);
        }
    }
    s
}

/* ================================================================
 * Motor Rust (Horizon 26.3 — Astucy Native Rust Client)
 * ================================================================ */

#[cfg(windows)]
const HORIZON_DIST_SUBDIR: &str = "horizon-windows-x64";
#[cfg(not(windows))]
const HORIZON_DIST_SUBDIR: &str = "horizon-linux-x64";

#[cfg(windows)]
const HORIZON_CLIENT_BIN: &str = "horizon-client.exe";
#[cfg(not(windows))]
const HORIZON_CLIENT_BIN: &str = "horizon-client";

#[cfg(windows)]
const HORIZON_PREPARE_BIN: &str = "horizon-prepare.exe";
#[cfg(not(windows))]
const HORIZON_PREPARE_BIN: &str = "horizon-prepare";

pub fn horizon_root() -> Option<PathBuf> {
    Some(data_base_dir().ok()?.join("horizon"))
}

pub fn horizon_dist_dir() -> Option<PathBuf> {
    if let Some(root) = horizon_root() {
        let dist = root.join("dist").join(HORIZON_DIST_SUBDIR);
        if dist.join(HORIZON_CLIENT_BIN).exists() && dist.join(HORIZON_PREPARE_BIN).exists() {
            return Some(dist);
        }
    }
    #[cfg(target_os = "linux")]
    for sys_dir in ["/usr/share/astucy", "/usr/local/share/astucy"] {
        let dist = PathBuf::from(sys_dir);
        if dist.join(HORIZON_CLIENT_BIN).exists() && dist.join(HORIZON_PREPARE_BIN).exists() {
            return Some(dist);
        }
    }
    None
}

pub fn horizon_resources_dir() -> Option<PathBuf> {
    Some(horizon_root()?.join("resources").join("26.3"))
}

pub fn horizon_available() -> bool {
    horizon_dist_dir().is_some()
}

fn has_prepare_data(dist: &Path) -> bool {
    dist.join("research-lock.json").is_file()
        && (dist.join("mods").join("horizon").join("src").join("test").join("java").is_dir()
            || dist.join("exporters").is_dir())
}

fn extract_zip_to(bytes: &[u8], dest: &Path) -> Result<(), String> {
    let reader = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(reader).map_err(|e| format!("zip: {e}"))?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("zip entry: {e}"))?;
        let Some(rel) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let out_path = dest.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)
                .map_err(|e| format!("criar pasta zip: {e}"))?;
        } else {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("criar pasta pai zip: {e}"))?;
            }
            let mut out = std::fs::File::create(&out_path)
                .map_err(|e| format!("criar arquivo zip: {e}"))?;
            std::io::copy(&mut entry, &mut out)
                .map_err(|e| format!("extrair arquivo zip: {e}"))?;
        }
    }
    Ok(())
}

fn ensure_prepare_data_from_github(dist: &Path) -> Result<(), String> {
    if has_prepare_data(dist) {
        return Ok(());
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent(concat!("Astucy-Launcher/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("http: {e}"))?;
    let bytes = client
        .get("https://github.com/bemegaaaa/astucy/releases/latest/download/horizon-prepare-data.zip")
        .send()
        .map_err(|e| format!("download prepare-data: {e}"))?
        .error_for_status()
        .map_err(|e| format!("status prepare-data: {e}"))?
        .bytes()
        .map_err(|e| format!("bytes prepare-data: {e}"))?;
    if !bytes.starts_with(b"PK") {
        return Err("horizon-prepare-data.zip inválido".into());
    }
    extract_zip_to(&bytes, dist)
}

#[derive(Clone, Debug, Default)]
pub struct UpdateReport {
    pub latest_tag: String,
    pub updated: bool,
    pub launcher_updated: bool,
    pub client_updated: bool,
}

/// Verifica a última release em `bemegaaaa/astucy` no GitHub e atualiza
/// `horizon-client.exe`, `horizon-prepare.exe` e `launcher.exe` quando houver tag nova.
pub fn check_github_updates() -> Result<UpdateReport, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .user_agent(concat!("Astucy-Launcher/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("http: {e}"))?;

    let rel: Value = client
        .get("https://api.github.com/repos/bemegaaaa/astucy/releases/latest")
        .send()
        .map_err(|e| format!("github: {e}"))?
        .error_for_status()
        .map_err(|e| format!("github status: {e}"))?
        .json()
        .map_err(|e| format!("github json: {e}"))?;

    let tag = rel
        .get("tag_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "tag ausente".to_string())?
        .to_string();

    let h_root = horizon_root().ok_or_else(|| "diretório de dados ausente".to_string())?;
    let dist = h_root.join("dist").join(HORIZON_DIST_SUBDIR);
    let tag_file = h_root.join(".github-release-tag");
    let current_tag = std::fs::read_to_string(&tag_file).unwrap_or_default();
    if current_tag.trim() == tag {
        if dist.exists() && !has_prepare_data(&dist) {
            let _ = ensure_prepare_data_from_github(&dist);
        }
        return Ok(UpdateReport {
            latest_tag: tag,
            updated: false,
            launcher_updated: false,
            client_updated: false,
        });
    }

    let assets = rel
        .get("assets")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let download_asset = |names: &[&str], dest: &Path| -> Result<bool, String> {
        let Some(url) = assets.iter().find_map(|a| {
            let n = a.get("name").and_then(|v| v.as_str())?;
            names
                .iter()
                .any(|cand| n.eq_ignore_ascii_case(cand))
                .then(|| a.get("browser_download_url").and_then(|v| v.as_str()))
                .flatten()
        }) else {
            return Ok(false);
        };
        let bytes = client
            .get(url)
            .send()
            .map_err(|e| format!("download: {e}"))?
            .error_for_status()
            .map_err(|e| format!("download status: {e}"))?
            .bytes()
            .map_err(|e| format!("download bytes: {e}"))?;
        #[cfg(windows)]
        let magic_ok = bytes.starts_with(b"MZ");
        #[cfg(target_os = "linux")]
        let magic_ok = bytes.starts_with(b"\x7fELF");
        #[cfg(not(any(windows, target_os = "linux")))]
        let magic_ok = true;
        if bytes.len() < 1024 || !magic_ok {
            return Err("asset inválido".into());
        }
        if let Some(parent) = dest.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = dest.with_extension("tmp");
        std::fs::write(&tmp, &bytes).map_err(|e| format!("gravar update: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
        }
        if std::fs::rename(&tmp, dest).is_err() {
            let old = dest.with_extension("old");
            let _ = std::fs::remove_file(&old);
            if std::fs::rename(dest, &old).is_ok() {
                std::fs::rename(&tmp, dest).map_err(|e| format!("substituir binário: {e}"))?;
                let _ = std::fs::remove_file(&old);
            } else {
                let _ = std::fs::remove_file(&tmp);
                return Ok(false);
            }
        }
        Ok(true)
    };

    #[cfg(windows)]
    let (client_assets, prepare_assets, launcher_assets) = (
        ["horizon-client.exe", "horizon-client-windows-x64.exe"],
        ["horizon-prepare.exe", "horizon-prepare-windows-x64.exe"],
        ["launcher.exe", "Astucy-Launcher.exe"],
    );
    #[cfg(not(windows))]
    let (client_assets, prepare_assets, launcher_assets) = (
        ["horizon-client-linux-x64", "horizon-client"],
        ["horizon-prepare-linux-x64", "horizon-prepare"],
        ["Astucy-Launcher-linux-x64", "astucy-launcher"],
    );

    let mut client_updated = false;
    if download_asset(&client_assets, &dist.join(HORIZON_CLIENT_BIN))? {
        client_updated = true;
    }
    if download_asset(&prepare_assets, &dist.join(HORIZON_PREPARE_BIN))? {
        client_updated = true;
    }
    if let Some(prep_url) = assets.iter().find_map(|a| {
        let n = a.get("name").and_then(|v| v.as_str())?;
        n.eq_ignore_ascii_case("horizon-prepare-data.zip")
            .then(|| a.get("browser_download_url").and_then(|v| v.as_str()))
            .flatten()
    }) {
        let bytes = client
            .get(prep_url)
            .send()
            .map_err(|e| format!("download prepare-data: {e}"))?
            .error_for_status()
            .map_err(|e| format!("download prepare-data status: {e}"))?
            .bytes()
            .map_err(|e| format!("download prepare-data bytes: {e}"))?;
        if bytes.starts_with(b"PK") {
            extract_zip_to(&bytes, &dist)?;
        }
    }

    let tag_ver = tag.trim_start_matches(['v', 'V']);
    let mut launcher_updated = false;
    if tag_ver != env!("CARGO_PKG_VERSION")
        && let Ok(exe) = std::env::current_exe()
        && download_asset(&launcher_assets, &exe)?
    {
        launcher_updated = true;
    }

    let updated = client_updated || launcher_updated;
    if updated {
        let _ = std::fs::create_dir_all(&h_root);
        let _ = std::fs::write(&tag_file, format!("{tag}\n"));
    }
    Ok(UpdateReport {
        latest_tag: tag,
        updated,
        launcher_updated,
        client_updated,
    })
}

fn launch_horizon_rust(
    app: Option<&AppHandle>,
    nick: &str,
    session: Option<&crate::auth::Session>,
    target_version: &str,
) -> Result<u32, String> {
    let dist = horizon_dist_dir().ok_or_else(|| {
        fail(
            app,
            "Astucy Client não encontrado. Verifique a instalação ou a conexão com o GitHub.",
        )
    })?;
    let is_189 = target_version == "1.8.9";
    let h_root = horizon_root().ok_or_else(|| fail(app, "diretório de dados não definido"))?;
    let res_dir = h_root.join("resources").join("26.3");
    let home_dir = if is_189 {
        h_root.join("home-1.8.9")
    } else {
        h_root.join("home")
    };
    std::fs::create_dir_all(&res_dir).ok();
    std::fs::create_dir_all(&home_dir).ok();

    // Fast-path: if 26.3 + Horizon resources are already prepared on disk, skip slow checks & subprocesses!
    let p = paths("26.3")?;
    let ready_fast = res_dir.join("horizon-resources.json").exists()
        && p.mc.join("versions/26.3/26.3.json").exists()
        && p.mc.join("versions/26.3/26.3.jar").exists();

    if !ready_fast {
        stage(app, "astucy", 0, 5, "verificando Minecraft 26.3");
        ensure_version(app, "26.3")?;
    }

fn prepare_root_dir(dist: &Path, h_root: &Path) -> PathBuf {
    if dist.starts_with(h_root) && dist.join("research-lock.json").is_file() {
        return dist.to_path_buf();
    }
    let prep_root = h_root.join("prepare-root");
    let _ = std::fs::create_dir_all(&prep_root);
    for entry in ["research-lock.json", "exporters", "mods"] {
        let src = dist.join(entry);
        let dst = prep_root.join(entry);
        if src.exists() && !dst.exists() {
            #[cfg(unix)]
            {
                let _ = std::os::unix::fs::symlink(&src, &dst);
            }
            #[cfg(windows)]
            if src.is_file() {
                let _ = std::fs::copy(&src, &dst);
            }
        }
    }
    prep_root
}

    // 2. Verificar se o bundle de recursos do Horizon já está pronto
    let prepare_exe = dist.join(HORIZON_PREPARE_BIN);
    if !ready_fast && !has_prepare_data(&dist) {
        stage(app, "astucy", 0, 5, "baixando dados de preparo…");
        ensure_prepare_data_from_github(&dist)
            .map_err(|e| fail(app, &format!("Falha ao baixar dados de preparo: {e}")))?;
    }
    let prep_root = prepare_root_dir(&dist, &h_root);
    let check_ok = ready_fast
        || (res_dir.join("horizon-resources.json").exists()
            && {
                let mut chk = std::process::Command::new(&prepare_exe);
                chk.args(["--check", "--root"])
                    .arg(&prep_root)
                    .arg("--output")
                    .arg(&res_dir)
                    .current_dir(&prep_root)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null());
                silence_cmd(&mut chk)
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
            });

    if !check_ok {
        let v = version_json(&p.mc, "26.3")?;
        stage(app, "astucy", 1, 5, "verificando bibliotecas 26.3");
        let _ = resolve_libraries(&v, &p.mc.join("libraries"), &p.natives)?;

        stage(app, "astucy", 2, 5, "verificando assets 26.3");
        let _ = ensure_assets(app, &v, &p.mc)?;

        // 3. Baixar server-26.3.jar (exigido pelo horizon-prepare na 1ª execução)
        let server_jar = h_root.join("server-26.3.jar");
        if let Some(srv) = v.get("downloads").and_then(|d| d.get("server")) {
            let url = srv.get("url").and_then(|s| s.as_str()).unwrap_or("");
            let sha1 = srv.get("sha1").and_then(|s| s.as_str());
            if !url.is_empty() {
                stage(app, "astucy", 3, 5, "verificando server-26.3.jar");
                download_to(url, &server_jar, sha1)?;
            }
        }
        if !server_jar.exists() {
            return Err(fail(app, "server-26.3.jar ausente para preparar os recursos do jogo."));
        }

        // JDK 25 exigido pelos exporters do 26.3 (precisa de javac)
        stage(app, "astucy", 3, 5, "verificando JDK 25…");
        let (java_exe, _) = pick_jdk(25)?;
        let java_home = java_exe
            .parent()
            .and_then(|b| b.parent())
            .map(|p| p.to_path_buf())
            .unwrap_or_default();

        stage(
            app,
            "astucy",
            4,
            5,
            "preparando recursos 26.3 (1ª vez)…",
        );
        let mut prep_cmd = std::process::Command::new(&prepare_exe);
        prep_cmd
            .arg("--prepare")
            .arg("--root")
            .arg(&prep_root)
            .arg("--minecraft-dir")
            .arg(&p.mc)
            .arg("--server-jar")
            .arg(&server_jar)
            .arg("--output")
            .arg(&res_dir)
            .arg("--complete")
            .arg("--progress")
            .arg("json")
            .current_dir(&prep_root)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        silence_cmd(&mut prep_cmd);
        if !java_home.as_os_str().is_empty() {
            prep_cmd.arg("--java-home").arg(&java_home);
            prep_cmd.env("JAVA_HOME", &java_home);
        }
        let mut prep_child = prep_cmd
            .spawn()
            .map_err(|e| fail(app, &format!("horizon-prepare: {e}")))?;

        let mut last_err = String::new();
        let stderr_handle = prep_child.stderr.take().map(|err_pipe| {
            std::thread::spawn(move || {
                use std::io::Read;
                let mut s = String::new();
                let _ = std::io::BufReader::new(err_pipe).read_to_string(&mut s);
                s
            })
        });
        if let Some(out) = prep_child.stdout.take() {
            use std::io::{BufRead, BufReader};
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Ok(j) = serde_json::from_str::<Value>(&line) {
                    if let Some(msg) = j.get("message").and_then(|m| m.as_str()) {
                        stage(app, "astucy", 4, 5, msg);
                    }
                    if let Some(err) = j.get("error").and_then(|m| m.as_str()) {
                        last_err = err.to_string();
                    }
                }
            }
        }
        let status = prep_child
            .wait()
            .map_err(|e| fail(app, &format!("horizon-prepare wait: {e}")))?;
        let stderr_text = stderr_handle
            .and_then(|h| h.join().ok())
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if !status.success() {
            let detail = if !last_err.is_empty() {
                last_err
            } else if !stderr_text.is_empty() {
                stderr_text
            } else {
                format!("código {status}")
            };
            return Err(fail(
                app,
                &format!("Falha ao preparar recursos do jogo: {detail}"),
            ));
        }
    }

    // 4. Iniciar horizon-client.exe
    if is_189 {
        let _ = crate::profile::set_rust_addon_enabled("combat18", true);
    }
    stage(
        app,
        "astucy",
        5,
        5,
        if is_189 {
            "iniciando Astucy 1.8.9 (Beta)"
        } else {
            "iniciando Astucy 26.3"
        },
    );
    let client_exe = dist.join(HORIZON_CLIENT_BIN);
    expose_gpu(&client_exe);

    let base_game_dir = p.mc.join("astucy-profile");
    let game_dir = if is_189 {
        p.mc.join("astucy-profile-1.8.9")
    } else {
        base_game_dir.clone()
    };
    std::fs::create_dir_all(&game_dir).ok();
    if is_189 {
        std::fs::create_dir_all(game_dir.join("saves")).ok();
        let base_rp = base_game_dir.join("resourcepacks");
        let rp_189 = game_dir.join("resourcepacks");
        std::fs::create_dir_all(&base_rp).ok();
        if !rp_189.exists() {
            #[cfg(windows)]
            {
                let mut mk = std::process::Command::new("cmd");
                mk.args([
                    "/C",
                    "mklink",
                    "/J",
                    &rp_189.to_string_lossy(),
                    &base_rp.to_string_lossy(),
                ]);
                let _ = silence_cmd(&mut mk).status();
            }
            #[cfg(unix)]
            {
                let _ = std::os::unix::fs::symlink(&base_rp, &rp_189);
            }
        }
        for fname in ["servers.dat", "options.txt"] {
            let src = base_game_dir.join(fname);
            let dst = game_dir.join(fname);
            if src.exists() && !dst.exists() {
                let _ = std::fs::copy(&src, &dst);
            }
        }
        let src_cfg = base_game_dir.join("astucy-rust.json");
        if src_cfg.exists() {
            let _ = std::fs::copy(&src_cfg, game_dir.join("astucy-rust.json"));
        }
    }
    // Grava também horizon-player.txt para singleplayer/offline
    let _ = std::fs::write(game_dir.join("horizon-player.txt"), format!("{nick}\n"));

    let user = load_user_settings();
    let mut argv: Vec<String> = vec![
        "--resources".into(),
        res_dir.to_string_lossy().into(),
        "--game-dir".into(),
        game_dir.to_string_lossy().into(),
        "--home".into(),
        home_dir.to_string_lossy().into(),
        "--width".into(),
        user.res_w.to_string(),
        "--height".into(),
        user.res_h.to_string(),
    ];
    if session.is_some() {
        argv.push("--session-stdin".into());
    } else {
        argv.push("--name".into());
        argv.push(nick.to_string());
    }

    let log_dir = p
        .meta
        .parent()
        .map(|d| d.join("logs"))
        .unwrap_or_else(|| p.meta.clone());
    std::fs::create_dir_all(&log_dir).ok();
    let log_path = log_dir.join(format!(
        "launch-rust-{target_version}-{}.log",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    ));
    let log_file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path);
    let (out, err) = match &log_file {
        Ok(f) => (
            std::process::Stdio::from(f.try_clone().unwrap()),
            std::process::Stdio::from(f.try_clone().unwrap()),
        ),
        Err(_) => (std::process::Stdio::null(), std::process::Stdio::null()),
    };

    let launcher_exe = std::env::current_exe().unwrap_or_default();
    wait_previous_game();

    let mut cmd = std::process::Command::new(&client_exe);
    cmd.args(&argv)
        .current_dir(&game_dir)
        .env("ASTUCY_LAUNCHER", &launcher_exe)
        .env("ASTUCY_MC_VERSION", target_version)
        .stdin(if session.is_some() {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .stdout(out)
        .stderr(err);
    silence_cmd(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| fail(app, &format!("spawn {HORIZON_CLIENT_BIN}: {e}")))?;

    if let (Some(s), Some(mut stdin)) = (session, child.stdin.take()) {
        use std::io::Write;
        let payload = json!({
            "name": s.name,
            "uuid": s.uuid,
            "access_token": s.access_token,
            "user_type": "msa",
            "xuid": s.xuid,
        });
        let _ = writeln!(stdin, "{payload}");
    }

    let pid = child.id();
    std::thread::sleep(std::time::Duration::from_millis(50));
    if let Ok(Some(status)) = child.try_wait() {
        return Err(fail(
            app,
            &format!(
                "O Astucy Rust fechou ao abrir ({status}). Detalhes em {}",
                log_path.display()
            ),
        ));
    }
    if let Ok(mut g) = GAME.lock() {
        *g = Some(child);
    }
    verified_flush();
    if let Some(app) = app {
        let _ = app.emit(
            "launch://done",
            json!({ "pid": pid, "version": format!("{target_version} (Rust)"), "nick": nick, "log": log_path.display().to_string() }),
        );
    }
    Ok(pid)
}

/// Escolhe o melhor Java: major >= 21 exigido (MC 26.x / Fabric), preferindo o mais novo.
fn java_candidates() -> Vec<(PathBuf, u32)> {
    if let Some(cached) = JAVA_CACHE.lock().ok().and_then(|g| g.clone()) {
        return cached;
    }
    let out = java_candidates_scan();
    if let Ok(mut g) = JAVA_CACHE.lock() {
        *g = Some(out.clone());
    }
    out
}

/// Um `java -version` por candidato custa caro (~1 s cada). O resultado fica
/// em cache: a UI pergunta a cada 5 s e não pode varrer processos toda vez.
static JAVA_CACHE: std::sync::Mutex<Option<Vec<(PathBuf, u32)>>> =
    std::sync::Mutex::new(None);

fn java_candidates_scan() -> Vec<(PathBuf, u32)> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    #[cfg(windows)]
    let bin_names = ["javaw.exe", "java.exe"];
    #[cfg(not(windows))]
    let bin_names = ["java"];

    if let Ok(home) = std::env::var("JAVA_HOME") {
        for b in bin_names {
            candidates.push(Path::new(&home).join("bin").join(b));
        }
    }
    if let Ok(data) = data_base_dir() {
        let astucy_java = data.join("java");
        if let Ok(entries) = std::fs::read_dir(&astucy_java) {
            for e in entries.flatten() {
                for b in bin_names {
                    candidates.push(e.path().join("bin").join(b));
                }
            }
        }
    }
    #[cfg(windows)]
    {
        for root_var in ["PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA"] {
            if let Ok(root) = std::env::var(root_var) {
                for sub in ["Java", "Eclipse Adoptium", "Microsoft", "Zulu", "Programs"] {
                    let dir = Path::new(&root).join(sub);
                    if let Ok(entries) = std::fs::read_dir(&dir) {
                        for e in entries.flatten() {
                            for b in bin_names {
                                candidates.push(e.path().join("bin").join(b));
                            }
                        }
                    }
                }
            }
        }
        // runtime do Minecraft Launcher (MSI): Program Files (x86)\Minecraft Launcher\runtime\*
        if let Ok(x86) = std::env::var("PROGRAMFILES(X86)") {
            let dir = Path::new(&x86).join("Minecraft Launcher").join("runtime");
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for e in entries.flatten() {
                    for b in bin_names {
                        candidates.push(e.path().join("bin").join(b));
                    }
                }
            }
        }
        // runtime do Store launcher: %LOCALAPPDATA%\Packages\Microsoft.4297127D64EC6_*\LocalCache\Local\runtime
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let pkgs = Path::new(&local).join("Packages");
            if let Ok(entries) = std::fs::read_dir(&pkgs) {
                for e in entries
                    .flatten()
                    .filter(|x| x.file_name().to_string_lossy().starts_with("Microsoft.4297127D64EC6"))
                {
                    let rt = e.path().join("LocalCache").join("Local").join("runtime");
                    if let Ok(sites) = std::fs::read_dir(&rt) {
                        for s in sites.flatten() {
                            for b in bin_names {
                                candidates.push(s.path().join("bin").join(b));
                            }
                        }
                    }
                }
            }
        }
        let mut wh = std::process::Command::new("where");
        wh.arg("javaw");
        if let Ok(out) = silence_cmd(&mut wh).output()
            && out.status.success()
        {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                candidates.push(PathBuf::from(line.trim()));
            }
        }
    }
    #[cfg(not(windows))]
    {
        for jvm_root in ["/usr/lib/jvm", "/usr/lib64/jvm", "/opt/java"] {
            if let Ok(entries) = std::fs::read_dir(jvm_root) {
                for e in entries.flatten() {
                    candidates.push(e.path().join("bin").join("java"));
                }
            }
        }
        if let Ok(out) = std::process::Command::new("which").arg("java").output()
            && out.status.success()
        {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                candidates.push(PathBuf::from(line.trim()));
            }
        }
    }

    let mut out: Vec<(PathBuf, u32)> = Vec::new();
    for c in candidates {
        if !c.exists() {
            continue;
        }
        if let Some(major) = java_major(&c) {
            if !out.iter().any(|(p, _)| *p == c) {
                out.push((c, major));
            }
        }
    }
    out.sort_by_key(|(_, m)| *m);
    out
}

fn download_temurin_jre(major: u32) -> Result<(PathBuf, u32), String> {
    download_temurin(major, false)
}

fn download_temurin(major: u32, jdk: bool) -> Result<(PathBuf, u32), String> {
    let kind = if jdk { "jdk" } else { "jre" };
    #[cfg(not(windows))]
    {
        return Err(format!(
            "Java {major} ({kind}) não encontrado. No Fedora, instale com: sudo dnf install java-{major}-openjdk-devel"
        ));
    }
    #[cfg(windows)]
    {
    let base = data_base_dir()?.join("java");
    let dest_dir = base.join(format!("{kind}-{major}"));
    let exe_order = if jdk {
        ["java.exe", "javaw.exe"]
    } else {
        ["javaw.exe", "java.exe"]
    };
    let jdk_ok = !jdk || dest_dir.join("bin").join("javac.exe").is_file();
    if jdk_ok {
        for exe_name in exe_order {
            let existing = dest_dir.join("bin").join(exe_name);
            if existing.exists()
                && let Some(m) = java_major(&existing)
            {
                return Ok((existing, m));
            }
        }
    }
    std::fs::create_dir_all(&base).map_err(|e| format!("criar pasta java: {e}"))?;
    let zip_path = base.join(format!("{kind}-{major}.zip"));
    let url = format!(
        "https://api.adoptium.net/v3/binary/latest/{major}/ga/windows/x64/{kind}/hotspot/normal/eclipse"
    );
    download_to(&url, &zip_path, None)
        .map_err(|e| format!("falha ao baixar Java {major} ({kind}) automaticamente: {e}"))?;

    let tmp_dir = base.join(format!("{kind}-{major}.tmp"));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).map_err(|e| format!("pasta temp java: {e}"))?;
    let file = std::fs::File::open(&zip_path).map_err(|e| format!("abrir zip java: {e}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("zip java inválido: {e}"))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| format!("ler entrada zip java: {e}"))?;
        let Some(rel) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        // Remove o diretório raiz (ex.: jdk-25.0.1+8/) para ficar direto em {kind}-{major}/bin/...
        let mut comps = rel.components();
        let _root = comps.next();
        let stripped: PathBuf = comps.collect();
        if stripped.as_os_str().is_empty() {
            continue;
        }
        let out_path = tmp_dir.join(&stripped);
        if entry.is_dir() {
            let _ = std::fs::create_dir_all(&out_path);
        } else {
            if let Some(parent) = out_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let mut out_f = std::fs::File::create(&out_path)
                .map_err(|e| format!("extrair {}: {e}", out_path.display()))?;
            std::io::copy(&mut entry, &mut out_f)
                .map_err(|e| format!("gravar {}: {e}", out_path.display()))?;
        }
    }
    drop(zip);
    let _ = std::fs::remove_file(&zip_path);
    let _ = std::fs::remove_dir_all(&dest_dir);
    std::fs::rename(&tmp_dir, &dest_dir).map_err(|e| format!("mover java {major}: {e}"))?;

    if let Ok(mut guard) = JAVA_CACHE.lock() {
        *guard = None;
    }
    for exe_name in exe_order {
        let exe = dest_dir.join("bin").join(exe_name);
        if exe.exists() {
            let m = java_major(&exe).unwrap_or(major);
            return Ok((exe, m));
        }
    }
    Err(format!("Java {major} ({kind}) baixado, mas java.exe não encontrado"))
    }
}

fn has_javac(java_exe: &Path) -> bool {
    let bin = if cfg!(windows) { "javac.exe" } else { "javac" };
    java_exe.parent().is_some_and(|b| b.join(bin).is_file())
}

/// Escolhe um JDK completo (com `javac`) para o `horizon-prepare`.
fn pick_jdk(need: u32) -> Result<(PathBuf, u32), String> {
    let all = java_candidates();
    if let Some(c) = all.iter().rev().find(|(p, m)| *m >= need && has_javac(p)) {
        return Ok(c.clone());
    }
    download_temurin(need, true)
}

/// Escolhe o Java certo para a versão: Java 8 exato nas antigas (17+ quebra o
/// LWJGL 2) e o mais novo disponível (≥ mínimo) nas modernas. Se faltar, baixa
/// automaticamente o Temurin JRE necessário.
fn pick_java(need: u32) -> Result<(PathBuf, u32), String> {
    let all = java_candidates();
    if need <= 8 {
        if let Some(c) = all.iter().find(|(_, m)| *m == 8) {
            return Ok(c.clone());
        }
        if let Ok(downloaded) = download_temurin_jre(8) {
            return Ok(downloaded);
        }
        if let Some(c) = all.first() {
            return Ok(c.clone());
        }
    }
    if let Some(c) = all.iter().rev().find(|(_, m)| *m >= need) {
        return Ok(c.clone());
    }
    download_temurin_jre(need)
}

/* ================================================================
 * tokens + montagem de argv
 * ================================================================ */

fn interpolate(s: &str, map: &HashMap<String, String>) -> String {
    let mut out = s.to_string();
    for (k, v) in map {
        out = out.replace(&format!("${{{k}}}"), v);
    }
    out
}

/// CDS dinâmico: (arquivo de classes, precisa regravar?).
///
/// A primeira abertura do jogo termina gravando `astucy-classes.jsa`; as
/// seguintes mapeiam esse arquivo (as classes já vêm prontas) em vez de
/// parsear ~4 mil classes do zero. Se algum jar do classpath ficou mais novo
/// que o arquivo (versão nova, mod atualizado), regrava.
fn cds_plan(mc: &Path, cp: &str) -> (PathBuf, bool) {
    let archive = mc.join("astucy-classes.jsa");
    let newest = cp
        .split(';')
        .filter_map(|e| std::fs::metadata(e).ok())
        .filter_map(|m| m.modified().ok())
        .filter_map(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .max()
        .unwrap_or(0);
    let ok = std::fs::metadata(&archive)
        .ok()
        .filter(|m| m.len() > 1_000_000)
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() >= newest)
        .unwrap_or(false);
    (archive, !ok)
}

fn arg_entries(list: Option<&Value>, map: &HashMap<String, String>) -> Vec<String> {    let mut out = Vec::new();
    let Some(Value::Array(items)) = list else {
        return out;
    };
    for item in items {
        match item {
            Value::String(s) => {
                let v = interpolate(s, map);
                if !v.trim().is_empty() {
                    out.push(v);
                }
            }
            Value::Array(parts) => {
                // [ {rules…}, "valor", "valor"… ]
                let Some((rules, values)) = parts.split_first() else {
                    continue;
                };
                if rules_allow(Some(rules)) {
                    for v in values {
                        if let Some(s) = v.as_str() {
                            let v = interpolate(s, map);
                            if !v.trim().is_empty() {
                                out.push(v);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Remove o 2º+, 3º… par `flag valor` do argv (mantém o 1º).
fn dedupe_value_flags(argv: &mut Vec<String>, keys: &[&str]) {
    for key in keys {
        let mut seen = 0usize;
        let mut i = 0usize;
        while i < argv.len() {
            if argv[i] == *key {
                seen += 1;
                if seen == 1 {
                    i += 2;
                    continue;
                }
                let end = (i + 1).min(argv.len() - 1);
                argv.drain(i..=end);
                continue;
            }
            i += 1;
        }
    }
}

/// Journal de falhas de launch (a UI pode fechar antes de mostrar o toast).
fn journal_launch_error(version: &str, msg: &str) {
    let dir = data_base_dir()
        .map(|l| l.join("logs"))
        .unwrap_or_else(|_| PathBuf::from("."));
    let _ = std::fs::create_dir_all(&dir);
    let line = format!(
        "[{}] {version}: {}\n",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        msg.replace('\n', " | ")
    );
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("launch-errors.log"))
        .and_then(|mut f| std::io::Write::write_all(&mut f, line.as_bytes()));
}

/// Redige valores sensíveis (token, uuid, nick) de um argv para log/evento.
fn redact(args: &[String], secrets: &[&str]) -> Vec<String> {
    args.iter()
        .map(|a| {
            let mut s = a.clone();
            for sec in secrets {
                if !sec.is_empty() {
                    s = s.replace(sec, "***");
                }
            }
            s
        })
        .collect()
}

/// UUID offline clássico: md5("OfflinePlayer:<nick>") com bits de versão 3.
fn offline_uuid(nick: &str) -> String {
    use md5::{Digest, Md5};
    let mut h = Md5::new();
    h.update(format!("OfflinePlayer:{nick}").as_bytes());
    let mut b = h.finalize();
    b[6] = (b[6] & 0x0f) | 0x30; // versão 3
    b[8] = (b[8] & 0x3f) | 0x80; // variante RFC4122
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/* ================================================================
 * launch principal
 * ================================================================ */

fn fabric_meta_base(version: &str) -> &'static str {
    let mut parts = version.split('.');
    let major: u32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let minor: u32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    if major == 1 && minor <= 13 {
        "https://meta.legacyfabric.net"
    } else {
        "https://meta.fabricmc.net"
    }
}

/// Pede ao Fabric meta (ou Legacy Fabric para <=1.13) o loader mais novo para esta
/// versão do jogo e devolve o profile json pronto (mainClass + libraries + arguments).
fn fabric_profile(version: &str) -> Result<(String, serde_json::Value), String> {
    let client = reqwest::blocking::Client::builder()
        .user_agent("AstucyLauncher/0.1")
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("http: {e}"))?;

    let base = fabric_meta_base(version);
    let list: serde_json::Value = client
        .get(format!("{base}/v2/versions/loader/{version}"))
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.json())
        .map_err(|e| format!("fabric meta: {e}"))?;

    let loader = list
        .as_array()
        .and_then(|a| {
            a.iter()
                .find(|v| {
                    v.get("loader")
                        .and_then(|l| l.get("stable"))
                        .and_then(|b| b.as_bool())
                        == Some(true)
                })
                .or_else(|| a.first())
        })
        .and_then(|v| v.get("loader"))
        .and_then(|l| l.get("version"))
        .and_then(|s| s.as_str())
        .ok_or("Fabric meta não devolveu loader")?
        .to_string();

    let prof: serde_json::Value = client
        .get(format!(
            "{base}/v2/versions/loader/{version}/{loader}/profile/json"
        ))
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.json())
        .map_err(|e| format!("fabric profile: {e}"))?;

    Ok((loader, prof))
}

/// "Sempre Fabric": devolve o id de um perfil Fabric para a versão escolhida.
/// 1) versão já é Fabric → tal como está;
/// 2) consulta Fabric meta / Legacy Fabric meta para criar/atualizar `astucy-fabric-<v>`;
/// 3) se a versão não tiver suporte no meta (ex.: snapshot/offline sem cache), cai no vanilla.
fn ensure_fabric_profile(app: Option<&AppHandle>, version: &str) -> Result<String, String> {
    let versions = mc_root().join("versions");

    let is_fabric = |id: &str| -> bool {
        std::fs::read_to_string(versions.join(id).join(format!("{id}.json")))
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .and_then(|j| {
                j.get("mainClass")
                    .and_then(|m| m.as_str())
                    .map(|m| m.contains("Knot"))
            })
            .unwrap_or(false)
    };

    if is_fabric(version) {
        return Ok(version.to_string());
    }

    let profile = format!("astucy-fabric-{version}");
    let prof_path = versions.join(&profile).join(format!("{profile}.json"));

    if let Ok((loader_ver, mut prof)) = fabric_profile(version) {
        let already = std::fs::read_to_string(&prof_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .and_then(|j| j.get("_astucyLoader").and_then(|v| v.as_str()).map(|s| s == loader_ver))
            .unwrap_or(false);
        if !already {
            prof["id"] = serde_json::Value::String(profile.clone());
            prof["inheritsFrom"] = serde_json::Value::String(version.to_string());
            prof["_astucyLoader"] = serde_json::Value::String(loader_ver.clone());
            let dir = versions.join(&profile);
            std::fs::create_dir_all(&dir).map_err(|e| format!("dir {profile}: {e}"))?;
            std::fs::write(
                &prof_path,
                serde_json::to_string_pretty(&prof).unwrap_or_default(),
            )
            .map_err(|e| format!("gravar {profile}: {e}"))?;
        }
        stage(app, "versão", 0, 3, &format!("{version} + Fabric {loader_ver}"));
        return Ok(profile);
    }

    if is_fabric(&profile) {
        stage(app, "versão", 0, 3, &format!("{version} + Fabric (perfil pronto)"));
        return Ok(profile);
    }

    if !is_client_version(version) {
        return Ok(version.to_string());
    }

    // offline e sem perfil: copia o template local
    let mut template: Option<String> = None;
    if let Ok(entries) = std::fs::read_dir(&versions) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("fabric-loader-") && is_fabric(&name) {
                template = Some(name);
                break;
            }
        }
    }
    let template = template.ok_or_else(|| {
        "Sem internet para baixar o Fabric Loader e sem nenhum instalado na máquina. Conecte e tente de novo."
            .to_string()
    })?;

    let raw = std::fs::read_to_string(
        versions.join(&template).join(format!("{template}.json")),
    )
    .map_err(|e| format!("template {template}: {e}"))?;
    let mut prof: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| format!("template {template}: {e}"))?;
    prof["id"] = serde_json::Value::String(profile.clone());
    prof["inheritsFrom"] = serde_json::Value::String(version.to_string());

    let dir = versions.join(&profile);
    std::fs::create_dir_all(&dir).map_err(|e| format!("dir {profile}: {e}"))?;
    std::fs::write(
        dir.join(format!("{profile}.json")),
        serde_json::to_string_pretty(&prof).unwrap_or_default(),
    )
    .map_err(|e| format!("gravar {profile}: {e}"))?;

    stage(app, "versão", 0, 3, &format!("{version} + Fabric ({template})"));
    Ok(profile)
}

/// wrapper de diagnóstico: qualquer falha (antes ou depois do spawn)
/// fica no disco — a UI pode fechar antes de exibir o toast.
pub fn launch(
    app: Option<&AppHandle>,
    nick: &str,
    version: &str,
    account: Option<&str>,
) -> Result<u32, String> {
    match launch_inner(app, nick, version, account) {
        Ok(pid) => Ok(pid),
        Err(e) => {
            journal_launch_error(version, &e);
            Err(e)
        }
    }
}

fn launch_inner(
    app: Option<&AppHandle>,
    nick: &str,
    version: &str,
    account: Option<&str>,
) -> Result<u32, String> {
    let base_version = version.to_string();
    // Conta Microsoft (quando houver): o token é resolvido aqui no backend,
    // nunca no webview. Se a sessão expirou, o refresh acontece agora.
    let session = match account.filter(|a| !a.trim().is_empty()) {
        Some(uuid) => Some(crate::auth::session_for(uuid.trim()).map_err(|e| fail(app, &e))?),
        None => None,
    };
    let nick = match &session {
        Some(s) => s.name.as_str(),
        None => nick.trim(),
    };
    if nick.is_empty() {
        return Err(fail(app, "Escolha um nick para jogar offline"));
    }
    if !nick.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(fail(app, "Nick só pode ter letras, números e _"));
    }

    // 100% Rust Engine (Horizon 26.3 / 1.8.9):
    let target_ver = match rust_target_version(version) {
        Some(v) => v,
        None => "26.3",
    };
    return launch_horizon_rust(app, nick, session.as_ref(), target_ver);

    #[allow(unreachable_code)]
    let _ = base_version;

    // A versão pode não existir nesta máquina: baixa o JSON + jar da Mojang.
    ensure_version(app, version)?;

    // SEMPRE FABRIC: injeta o loader + mod do Astucy da versão selecionada.
    let version = ensure_fabric_profile(app, version)?;

    // (bloco legado Fabric/JVM removido)
    let p = paths(&version)?;

    stage(app, "versão", 0, 3, &version);
    let v = version_json(&p.mc, &version)?;

    // Java certo por versão: 8 nas antigas (17+ quebra o LWJGL 2), 17/21+ nas
    // modernas — o próprio JSON da versão diz o mínimo (`javaVersion`).
    let need = v
        .get("javaVersion")
        .and_then(|j| j.get("majorVersion"))
        .and_then(|m| m.as_u64())
        .map(|m| m as u32)
        .unwrap_or(8);
    let (java, java_ver) = pick_java(need)?;
    stage(app, "java", 3, 3, &format!("Java {java_ver} — {}", java.display()));
    expose_gpu(&java);

    // manifest geral (mantém o launcher sabido das versões; cache 24h via disco)
    let _ = fetch_json(MANIFEST_URL, Some(&p.meta.join("version_manifest_v2.json")));

    stage(app, "bibliotecas", 1, 3, "verificando por sha1");
    let mut classpath = resolve_libraries(&v, &p.mc.join("libraries"), &p.natives)?;

    stage(app, "assets", 2, 3, "verificando por sha1");
    let assets_root = ensure_assets(app, &v, &p.mc)?;

    // jar do cliente vai primeiro no classpadrão (estilo vanilla)
    let jar_id = v
        .get("jar")
        .and_then(|s| s.as_str())
        .or_else(|| v.get("id").and_then(|s| s.as_str()))
        .unwrap_or(&version);
    let client_jar = p
        .mc
        .join("versions")
        .join(jar_id)
        .join(format!("{jar_id}.jar"));
    if !client_jar.exists() {
        return Err(fail(
            app,
            &format!("Jar do cliente não encontrado: {jar_id}. Instale essa versão pelo launcher oficial ou pelo Astucy (em breve)."),
        ));
    }
    classpath.insert(0, client_jar);

    let cp_str = classpath
        .iter()
        .map(|s| s.to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join(";"); // Windows: sem wildcard, lista explícita

    // ---------- tokens ----------
    let (uuid, user_type, access_token, xuid) = match &session {
        Some(s) => (
            s.uuid.clone(),
            "msa".to_string(),
            s.access_token.clone(),
            s.xuid.clone(),
        ),
        None => (
            offline_uuid(nick),
            "legacy".to_string(),
            "0".to_string(),
            String::new(),
        ),
    };
    // cópia usada só para redigir o log/evento de launch — o token em si
    // continua só no argv do processo Java (nunca vai para arquivo)
    let redact_token = access_token.clone();
    let mut map: HashMap<String, String> = HashMap::new();
    map.insert("auth_player_name".into(), nick.into());
    map.insert("auth_uuid".into(), uuid.clone());
    map.insert("auth_access_token".into(), access_token);
    map.insert("user_type".into(), user_type);
    map.insert("user_properties".into(), "{}".into());
    map.insert("auth_xuid".into(), xuid);
    map.insert(
        "clientid".into(),
        crate::auth::client_id().unwrap_or_default(),
    );
    map.insert("version_name".into(), version.clone());
    map.insert("version_type".into(),
        v.get("type").and_then(|s| s.as_str()).unwrap_or("release").into());
    // Pasta do jogo (isola options.txt e configs entre gerações):
    //  - 26.x (client)          → astucy-profile (mods + tema)
    //  - 1.x com mod/legado     → astucy-versions/<versão> (evita conflito de options.txt/config)
    //  - resto                  → .minecraft normal
    let args = v.get("arguments");
    let has_legacy_args = v.get("minecraftArguments").and_then(|s| s.as_str()).is_some();
    let has_modern_game_args = args
        .and_then(|a| a.get("game"))
        .and_then(|g| g.as_array())
        .map(|a| !a.is_empty())
        .unwrap_or(false);
    let has_modern_jvm_args = args
        .and_then(|a| a.get("jvm"))
        .and_then(|g| g.as_array())
        .map(|a| !a.is_empty())
        .unwrap_or(false);
    let legacy = has_legacy_args && !has_modern_game_args;
    let knot = v
        .get("mainClass")
        .and_then(|s| s.as_str())
        .map(|m| m.contains("Knot"))
        .unwrap_or(false);
    let is_26x = base_version
        .split('.')
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .map(|m| m >= 26)
        .unwrap_or(false);
    let game_dir = if knot && is_26x {
        p.mc.join("astucy-profile")
    } else if knot || legacy {
        let safe_ver: String = base_version
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
            .collect();
        p.mc.join("astucy-versions").join(safe_ver)
    } else {
        p.mc.clone()
    };
    let _ = std::fs::create_dir_all(&game_dir);
    map.insert("game_directory".into(), game_dir.to_string_lossy().into());
    map.insert("assets_root".into(), assets_root.to_string_lossy().into());
    map.insert("assets_index_name".into(),
        v.get("assetIndex").and_then(|i| i.get("id")).and_then(|s| s.as_str()).unwrap_or("legacy").into());
    map.insert("natives_directory".into(), p.natives.to_string_lossy().into());
    map.insert("classpath".into(), cp_str.clone());
    map.insert("classpath_separator".into(), ";".into());
    map.insert("library_directory".into(), p.mc.join("libraries").to_string_lossy().into());
    map.insert("launcher_name".into(), "astucy".into());
    map.insert("launcher_version".into(), env!("CARGO_PKG_VERSION").into());
    map.insert("version_name".into(), version.clone());

    let mut argv = arg_entries(args.and_then(|a| a.get("jvm")), &map);

    // Ajustes do usuário (settings.json do launcher) — JVM primeiro, vence
    let user = load_user_settings();
    {
        let mut pre: Vec<String> = Vec::new();
        // Xms baixo = o heap cresce sob demanda: abre mais rápido e ocupa bem
        // menos RAM enquanto está no menu. Xmx continua o limite escolhido.
        let xms = (user.ram / 3).max(512).min(user.ram);
        pre.push(format!("-Xms{}m", xms));
        pre.push(format!("-Xmx{}m", user.ram));
        // G1 ajustado (base Aikar): menos pausa de GC = frametime mais estável.
        // Vem ANTES do jvm do usuário, então o usuário ainda pode sobrescrever.
        // Java 8 (versões antigas) não conhece várias dessas flags — usa o
        // conjunto mínimo para não recusar o boot.
        let flags: &[&str] = if java_ver >= 13 {
            &[
                "-XX:+UseG1GC",
                "-XX:+ParallelRefProcEnabled",
                // alvo de pausa curto: menos engasgo por frame. O G1 escolhe um
                // young gen menor e coleta mais vezes (cada pausa fica curta).
                "-XX:MaxGCPauseMillis=120",
                "-XX:+UnlockExperimentalVMOptions",
                "-XX:+DisableExplicitGC",
                // deduplica strings iguais (chat, nomes de asset) → menos heap
                "-XX:+UseStringDeduplication",
                "-XX:G1NewSizePercent=20",
                "-XX:G1MaxNewSizePercent=40",
                "-XX:G1HeapRegionSize=8M",
                "-XX:G1ReservePercent=20",
                "-XX:G1HeapWastePercent=5",
                "-XX:G1MixedGCCountTarget=4",
                "-XX:InitiatingHeapOccupancyPercent=15",
                "-XX:G1MixedGCLiveThresholdPercent=90",
                "-XX:G1RSetUpdatingPauseTimePercent=5",
                "-XX:SurvivorRatio=32",
                "-XX:MaxTenuringThreshold=1",
                "-XX:+PerfDisableSharedMem",
            ]
        } else {
            &[
                "-XX:+UseG1GC",
                "-XX:MaxGCPauseMillis=120",
                "-XX:+DisableExplicitGC",
                "-XX:+UseStringDeduplication",
            ]
        };
        for flag in flags {
            pre.push(flag.to_string());
        }

        // ---- CDS dinâmico ------------------------------------------------
        // A primeira abertura termina gravando um arquivo com as classes que
        // o jogo já carregou; as seguintes sobem lendo esse arquivo em vez de
        // parsear ~4 mil classes de novo. Se um jar mudou, regrava.
        // (só existe do Java 13 pra cima)
        if java_ver >= 13 {
            let (cds, regen) = cds_plan(&p.mc, &cp_str);
            if regen {
                pre.push(format!("-XX:ArchiveClassesAtExit={}", cds.to_string_lossy()));
            } else {
                pre.push(format!("-XX:SharedArchiveFile={}", cds.to_string_lossy()));
                pre.push("-Xshare:auto".into());
            }
        }

        // versões legadas (1.7.10/1.8.9) não trazem -Djava.library.path no JSON —
        // mesmo quando um loader injeta `arguments.jvm`, ainda precisamos das natives
        if !has_modern_jvm_args
            || !argv.iter().any(|a| a.starts_with("-Djava.library.path="))
        {
            pre.push(format!("-Djava.library.path={}", p.natives.display()));
        }
        if let Some(jvm) = &user.jvm {
            pre.extend(jvm.split_whitespace().map(str::to_string));
        }
        argv.splice(0..0, pre);
    }

    // -cp: só acrescenta se o JSON da versão não trouxe o próprio (evita duplicar)
    if !argv.iter().any(|a| a == "-cp" || a == "-classpath") {
        argv.push("-cp".into());
        argv.push(cp_str.clone());
    }

    let main_class = v
        .get("mainClass")
        .and_then(|s| s.as_str())
        .ok_or_else(|| fail(app, "mainClass ausente (ex.: KnotClient do Fabric)"))?;
    argv.push(main_class.into());
    argv.extend(arg_entries(args.and_then(|a| a.get("game")), &map));

    // Ajustes de resolução (vencem só quando o JSON não trouxe as próprias)
    if !argv.iter().any(|a| a == "--width" || a == "--height") {
        argv.push("--width".into());
        argv.push(user.res_w.to_string());
        argv.push("--height".into());
        argv.push(user.res_h.to_string());
    }

    // Perfil Fabric: pasta própria com mods por versão + tema visual (apenas 26.x)
    if knot {
        if let Ok(vmods) = crate::profile::mods_dir_for(&base_version) {
            // Garante que o Fabric Loader carregue apenas os mods da versão atual
            if let Some(idx) = argv.iter().position(|a| a == main_class) {
                argv.insert(idx, format!("-Dfabric.modsFolder={}", vmods.display()));
            }
        }
        if is_26x {
            let profile = p.mc.join("astucy-profile");
            if let Err(e) = ensure_theme_pack(&profile) {
                eprintln!("[astucy] tema: {e}");
            }
        }
    }

    // JSONs antigos podem não trazer --gameDir; garante a pasta escolhida
    if !argv.iter().any(|a| a == "--gameDir") {
        argv.push("--gameDir".into());
        argv.push(game_dir.to_string_lossy().into());
    }

    // fallback vanilla/legado: versões antigas sem arguments.game
    if !has_modern_game_args {
        if let Some(legacy_args) = v.get("minecraftArguments").and_then(|s| s.as_str()) {
            for t in legacy_args.split_whitespace() {
                argv.push(interpolate(t, &map));
            }
        }
    }

    // pares duplicados recusam o boot em versões antigas (jopt-simple):
    // o minecraftArguments legado já contém --gameDir/--username/…, e nós
    // empurramos o nosso por garantia — deixa só o primeiro par de cada.
    dedupe_value_flags(
        &mut argv,
        &[
            "--gameDir",
            "--username",
            "--version",
            "--assetsDir",
            "--assetIndex",
            "--uuid",
            "--accessToken",
            "--userProperties",
            "--userType",
            "--clientId",
            "--width",
            "--height",
        ],
    );

    // ---------- spawn ----------
    let display_argv = redact(&argv, &[&uuid, nick, redact_token.as_str(), "0"]);
    if let Some(app) = app {
        let _ = app.emit(
            "launch://argv",
            json!({ "java": java.display().to_string(), "args": display_argv }),
        );
    }

    // log de diagnóstico: argv redigido + stdout/stderr do JVM capturados
    let log_dir = p.meta.parent().map(|d| d.join("logs")).unwrap_or_else(|| p.meta.clone());
    std::fs::create_dir_all(&log_dir).ok();
    let log_path = log_dir.join(format!(
        "launch-{version}-{}.log",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    ));
    let log_text = format!(
        "java: {} (major {})\nversion: {}\nargv:\n  {}\n--- stdout/stderr ---\n",
        java.display(),
        java_ver,
        version,
        display_argv.join("\n  ")
    );
    let _ = std::fs::write(&log_path, &log_text);

    let log_file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path);
    let (out, err) = match &log_file {
        Ok(f) => (
            std::process::Stdio::from(f.try_clone().unwrap()),
            std::process::Stdio::from(f.try_clone().unwrap()),
        ),
        Err(_) => (std::process::Stdio::null(), std::process::Stdio::null()),
    };

    let launcher_exe = std::env::current_exe().unwrap_or_default();
    // troca de conta: o jogo anterior precisa fechar antes (mesma .minecraft)
    wait_previous_game();
    let mut jvm_cmd = std::process::Command::new(&java);
    jvm_cmd
        .args(&argv)
        .current_dir(&p.mc)
        // o mod usa isso pra saber qual launcher abrir ao trocar de conta
        .env("ASTUCY_LAUNCHER", &launcher_exe)
        .stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(err);
    silence_cmd(&mut jvm_cmd);
    let mut child = jvm_cmd
        .spawn()
        .map_err(|e| fail(app, &format!("spawn javaw: {e}")))?;

    let pid = child.id();
    // O JVM pode morrer na largada (RAM curta, Java errado, jar faltando).
    // Confere antes de dizer "jogo aberto" — e antes do launcher se fechar.
    std::thread::sleep(std::time::Duration::from_millis(900));
    if let Ok(Some(status)) = child.try_wait() {
        return Err(fail(
            app,
            &format!(
                "O jogo fechou logo ao abrir ({status}). Detalhes em {}",
                log_path.display()
            ),
        ));
    }
    if let Ok(mut g) = GAME.lock() {
        *g = Some(child);
    }
    verified_flush();
    if let Some(app) = app {
        let _ = app.emit(
            "launch://done",
            json!({ "pid": pid, "version": version, "nick": nick, "log": log_path.display().to_string() }),
        );
    }
    Ok(pid)
}

/* ================================================================
 * sistema + pastas (dados reais para a home do launcher)
 * ================================================================ */

#[cfg(windows)]
fn memory_mb() -> (u64, u64) {
    use windows_sys::Win32::System::SystemInformation::{
        GlobalMemoryStatusEx, MEMORYSTATUSEX,
    };
    unsafe {
        let mut st: MEMORYSTATUSEX = std::mem::zeroed();
        st.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut st) != 0 {
            return (
                st.ullTotalPhys / (1024 * 1024),
                st.ullAvailPhys / (1024 * 1024),
            );
        }
    }
    (0, 0)
}

#[cfg(target_os = "linux")]
fn memory_mb() -> (u64, u64) {
    let Ok(info) = std::fs::read_to_string("/proc/meminfo") else {
        return (0, 0);
    };
    let mut total_kb = 0u64;
    let mut avail_kb = 0u64;
    for line in info.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = rest.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kb = rest.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0);
        }
    }
    (total_kb / 1024, avail_kb / 1024)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn memory_mb() -> (u64, u64) {
    (0, 0)
}

/// RAM total/livre e pasta do jogo (instantâneo, sem executar `java -version`).
pub fn system_info() -> Value {
    let (total, avail) = memory_mb();
    json!({
        "total_mb": total,
        "avail_mb": avail,
        "java": [],
        "game_dir": mc_root().display().to_string(),
    })
}

pub fn open_folder(kind: &str) -> Result<(), String> {
    let mc = mc_root();
    let path = match kind {
        "logs" => mc.join("logs"),
        "mods" => mc.join("astucy-profile").join("horizon-mods"),
        "shaders" => mc.join("astucy-profile").join("shaderpacks"),
        "resourcepacks" => mc.join("astucy-profile").join("resourcepacks"),
        "versions" => mc.join("versions"),
        "profile" => mc.join("astucy-profile"),
        _ => mc.clone(),
    };
    std::fs::create_dir_all(&path).ok();
    open_path_in_fm(&path)
}

pub fn open_url_external(url: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", "", url]);
        silence_cmd(&mut c)
            .spawn()
            .map_err(|e| format!("abrir url: {e}"))?;
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("abrir url: {e}"))?;
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("abrir url: {e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fabric_meta_routes_legacy_and_modern_versions() {
        assert_eq!(fabric_meta_base("1.7.10"), "https://meta.legacyfabric.net");
        assert_eq!(fabric_meta_base("1.8.9"), "https://meta.legacyfabric.net");
        assert_eq!(fabric_meta_base("1.20.1"), "https://meta.fabricmc.net");
        assert_eq!(fabric_meta_base("1.21.4"), "https://meta.fabricmc.net");
        assert_eq!(fabric_meta_base("26.2"), "https://meta.fabricmc.net");
    }

    #[test]
    fn maven_rel_handles_classifiers() {
        assert_eq!(
            maven_rel("net.fabricmc:fabric-loader:0.20.1").as_deref(),
            Some("net/fabricmc/fabric-loader/0.20.1/fabric-loader-0.20.1.jar")
        );
        assert_eq!(
            maven_rel_with_classifier(
                "org.lwjgl.lwjgl:lwjgl-platform:2.9.4+legacyfabric.17",
                Some("natives-windows")
            )
            .as_deref(),
            Some("org/lwjgl/lwjgl/lwjgl-platform/2.9.4+legacyfabric.17/lwjgl-platform-2.9.4+legacyfabric.17-natives-windows.jar")
        );
    }

    #[test]
    fn merge_libraries_lets_legacy_fabric_override_vanilla_lwjgl() {
        let parent = json!({
            "libraries": [
                { "name": "org.lwjgl.lwjgl:lwjgl:2.9.1" },
                { "name": "org.lwjgl.lwjgl:lwjgl-platform:2.9.1", "natives": { "windows": "natives-windows" } },
                { "name": "com.google.guava:guava:15.0" }
            ]
        });
        let child = json!({
            "libraries": [
                { "name": "org.lwjgl.lwjgl:lwjgl:2.9.4+legacyfabric.17" },
                { "name": "org.lwjgl.lwjgl:lwjgl-platform:2.9.4+legacyfabric.17", "natives": { "windows": "natives-windows" } }
            ]
        });
        let merged = merge_libraries(&parent, &child);
        let names: Vec<&str> = merged
            .iter()
            .filter_map(|l| l.get("name").and_then(|s| s.as_str()))
            .collect();
        assert_eq!(
            names,
            vec![
                "com.google.guava:guava:15.0",
                "org.lwjgl.lwjgl:lwjgl:2.9.4+legacyfabric.17",
                "org.lwjgl.lwjgl:lwjgl-platform:2.9.4+legacyfabric.17",
            ]
        );
    }
}
