use serde::Deserialize;
use std::io::Read;
use std::path::{Path, PathBuf};

const INDEX_URL: &str = "https://horizon-rust.github.io/horizon-mods/index.json";

#[derive(Clone, Debug)]
pub struct RegistryProject {
    pub id: String,
    pub kind: String, // "mod", "native-mod", "shader", "shaderpack", "resourcepack"
    pub name: String,
    pub summary: String,
    pub author: String,
    pub icon: Option<String>,
    pub downloads: u64,
    pub version: String,
    pub file_name: String,
    pub file_url: String,
    pub file_size: u64,
}

#[derive(Clone, Debug)]
pub struct InstalledItem {
    pub id: String,
    pub kind: String, // "mod", "shader", "resourcepack"
    pub file_name: String,
    pub enabled: bool,
    pub bytes: u64,
    pub is_dir: bool,
}

#[derive(Deserialize)]
struct RawIndex {
    #[serde(default)]
    projects: Vec<RawProject>,
}

#[derive(Deserialize)]
struct RawProject {
    id: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    authors: Vec<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    versions: Vec<RawVersion>,
}

#[derive(Deserialize)]
struct RawVersion {
    #[serde(default)]
    version: String,
    #[serde(default)]
    game: String,
    file: Option<RawFile>,
}

#[derive(Deserialize)]
struct RawFile {
    #[serde(default)]
    name: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    size: u64,
}

pub fn profile_dir() -> PathBuf {
    crate::engine::mc_root().join("astucy-profile")
}

fn cache_path() -> PathBuf {
    profile_dir().join("mod-browser").join("horizon-index.json")
}

pub fn fetch_registry() -> Result<Vec<RegistryProject>, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .user_agent("AstucyLauncher/0.4.0")
        .build()
        .map_err(|e| format!("http client: {e}"))?;

    let text = match client.get(INDEX_URL).send() {
        Ok(resp) if resp.status().is_success() => {
            let mut body = String::new();
            resp.take(16 * 1024 * 1024)
                .read_to_string(&mut body)
                .map_err(|e| format!("ler catálogo: {e}"))?;
            let cache = cache_path();
            if let Some(parent) = cache.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&cache, &body);
            body
        }
        Ok(resp) => {
            let status = resp.status();
            std::fs::read_to_string(cache_path())
                .map_err(|_| format!("playhorizon.dev retornou HTTP {status}"))?
        }
        Err(e) => std::fs::read_to_string(cache_path())
            .map_err(|_| format!("não foi possível acessar playhorizon.dev/mods: {e}"))?,
    };

    let parsed: RawIndex =
        serde_json::from_str(&text).map_err(|e| format!("catálogo inválido: {e}"))?;
    let mut out = Vec::new();
    for p in parsed.projects {
        if !matches!(
            p.kind.as_str(),
            "mod" | "native-mod" | "shader" | "shaderpack" | "resourcepack"
        ) {
            continue;
        }
        let ver = p
            .versions
            .iter()
            .find(|v| v.game == "26.3" && v.file.is_some())
            .or_else(|| p.versions.iter().find(|v| v.file.is_some()));
        let Some(v) = ver else {
            continue;
        };
        let Some(f) = &v.file else {
            continue;
        };
        if f.url.is_empty() || f.name.is_empty() {
            continue;
        }
        out.push(RegistryProject {
            id: p.id.clone(),
            kind: p.kind,
            name: if p.name.is_empty() { p.id } else { p.name },
            summary: p.summary,
            author: p.authors.first().cloned().unwrap_or_default(),
            icon: p.icon,
            downloads: p.downloads,
            version: v.version.clone(),
            file_name: f.name.clone(),
            file_url: f.url.clone(),
            file_size: f.size,
        });
    }
    out.sort_by(|a, b| b.downloads.cmp(&a.downloads));
    Ok(out)
}

fn read_enabled_hmods(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("horizon-mods.txt"))
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(ToString::to_string)
        .collect()
}

fn write_enabled_hmods(dir: &Path, ids: &[String]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("pasta perfil: {e}"))?;
    let mut body = String::from("# Horizon mods ativos\n");
    for id in ids {
        body.push_str(id);
        body.push('\n');
    }
    std::fs::write(dir.join("horizon-mods.txt"), body)
        .map_err(|e| format!("gravar horizon-mods.txt: {e}"))
}

pub fn list_installed() -> Vec<InstalledItem> {
    let root = profile_dir();
    let enabled_list = read_enabled_hmods(&root);
    let mut out = Vec::new();

    if let Ok(entries) = std::fs::read_dir(root.join("horizon-mods")) {
        for entry in entries.flatten() {
            let p = entry.path();
            let fname = entry.file_name().to_string_lossy().to_string();
            if fname.starts_with('.') {
                continue;
            }
            let is_dir = p.is_dir();
            if !is_dir && !fname.to_ascii_lowercase().ends_with(".hmod") {
                continue;
            }
            let id = if is_dir {
                fname.clone()
            } else {
                fname
                    .strip_suffix(".hmod")
                    .or_else(|| fname.strip_suffix(".HMOD"))
                    .unwrap_or(&fname)
                    .to_string()
            };
            let bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let enabled = enabled_list.iter().any(|x| x == &id);
            out.push(InstalledItem {
                id,
                kind: "mod".into(),
                file_name: fname,
                enabled,
                bytes,
                is_dir,
            });
        }
    }

    if let Ok(entries) = std::fs::read_dir(root.join("shaderpacks")) {
        for entry in entries.flatten() {
            let p = entry.path();
            let fname = entry.file_name().to_string_lossy().to_string();
            let lower = fname.to_ascii_lowercase();
            if p.is_file() && (lower.ends_with(".hshader") || lower.ends_with(".zip")) {
                let bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
                out.push(InstalledItem {
                    id: fname.clone(),
                    kind: "shader".into(),
                    file_name: fname,
                    enabled: true,
                    bytes,
                    is_dir: false,
                });
            }
        }
    }

    if let Ok(entries) = std::fs::read_dir(root.join("resourcepacks")) {
        for entry in entries.flatten() {
            let p = entry.path();
            let fname = entry.file_name().to_string_lossy().to_string();
            if p.is_file() && fname.to_ascii_lowercase().ends_with(".zip") {
                let bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
                out.push(InstalledItem {
                    id: fname.clone(),
                    kind: "resourcepack".into(),
                    file_name: fname,
                    enabled: true,
                    bytes,
                    is_dir: false,
                });
            }
        }
    }

    out.sort_by(|a, b| a.id.to_lowercase().cmp(&b.id.to_lowercase()));
    out
}

pub fn install_project(project: &RegistryProject) -> Result<String, String> {
    if project.kind == "native-mod" {
        let url = format!("https://playhorizon.dev/mods/{}", project.id);
        let _ = crate::engine::open_url_external(&url);
        return Ok(format!(
            "{} é mod nativo (C++/Rust) — página aberta no navegador.",
            project.name
        ));
    }

    let root = profile_dir();
    let (target_dir, dest_name) = match project.kind.as_str() {
        "shader" | "shaderpack" => (root.join("shaderpacks"), project.file_name.clone()),
        "resourcepack" => (root.join("resourcepacks"), project.file_name.clone()),
        _ => (root.join("horizon-mods"), format!("{}.hmod", project.id)),
    };
    std::fs::create_dir_all(&target_dir).map_err(|e| format!("criar pasta: {e}"))?;

    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .user_agent("AstucyLauncher/0.4.0")
        .build()
        .map_err(|e| format!("http client: {e}"))?;
    let resp = client
        .get(&project.file_url)
        .send()
        .map_err(|e| format!("baixar {}: {e}", project.name))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {} ao baixar {}", resp.status(), project.name));
    }
    let bytes = resp.bytes().map_err(|e| format!("ler download: {e}"))?;
    let dest = target_dir.join(&dest_name);
    std::fs::write(&dest, &bytes).map_err(|e| format!("salvar arquivo: {e}"))?;

    if project.kind == "mod" {
        let mut enabled = read_enabled_hmods(&root);
        if !enabled.iter().any(|x| x == &project.id) {
            enabled.push(project.id.clone());
            write_enabled_hmods(&root, &enabled)?;
        }
    }

    Ok(format!("{} instalado!", project.name))
}

pub fn toggle_hmod(mod_id: &str) -> Result<bool, String> {
    let root = profile_dir();
    let mut list = read_enabled_hmods(&root);
    let next = if let Some(pos) = list.iter().position(|x| x == mod_id) {
        list.remove(pos);
        false
    } else {
        list.push(mod_id.to_string());
        true
    };
    write_enabled_hmods(&root, &list)?;
    Ok(next)
}

pub fn remove_installed(kind: &str, file_name: &str, mod_id: &str) -> Result<(), String> {
    let root = profile_dir();
    let folder = match kind {
        "shader" | "shaderpack" => "shaderpacks",
        "resourcepack" => "resourcepacks",
        _ => "horizon-mods",
    };
    let target = root.join(folder).join(file_name);
    if target.is_dir() {
        std::fs::remove_dir_all(&target).map_err(|e| format!("remover pasta: {e}"))?;
    } else if target.exists() {
        std::fs::remove_file(&target).map_err(|e| format!("remover arquivo: {e}"))?;
    }
    if kind == "mod" {
        let mut list = read_enabled_hmods(&root);
        list.retain(|x| x != mod_id);
        write_enabled_hmods(&root, &list)?;
    }
    Ok(())
}
