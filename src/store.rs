use crate::config::Config;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tokio::runtime::Handle;

const MANIFEST_MIRRORS: &[&str] = &[
    "https://gcore.jsdelivr.net/gh/Flow-Launcher/Flow.Launcher.PluginsManifest@main/plugins.json",
    "https://fastly.jsdelivr.net/gh/Flow-Launcher/Flow.Launcher.PluginsManifest@main/plugins.json",
    "https://cdn.jsdelivr.net/gh/Flow-Launcher/Flow.Launcher.PluginsManifest@main/plugins.json",
    "https://raw.githubusercontent.com/Flow-Launcher/Flow.Launcher.PluginsManifest/main/plugins.json",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorePlugin {
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Description", default)]
    pub description: String,
    #[serde(rename = "Author", default)]
    pub author: String,
    #[serde(rename = "Version", default)]
    pub version: String,
    #[serde(rename = "Language", default)]
    pub language: String,
    #[serde(rename = "Website", default)]
    pub website: String,
    #[serde(rename = "UrlDownload", default)]
    pub url_download: String,
    #[serde(rename = "UrlSourceCode", default)]
    pub url_source_code: String,
    #[serde(rename = "IcoPath", default)]
    pub ico_path: String,
    #[serde(rename = "Tested", default)]
    pub tested: bool,
}

pub fn is_store_language_compatible(lang: &str) -> bool {
    matches!(
        lang.to_lowercase().as_str(),
        "python" | "python_v2" | "javascript" | "javascript_v2" | "typescript" | "executable"
    )
}

pub fn store_cache_path() -> PathBuf {
    Config::app_data_dir().join("store_manifest.json")
}

pub fn plugins_install_root() -> PathBuf {
    Config::app_data_dir().join("Plugins")
}

pub fn fetch_store_manifest(
    http: &reqwest::Client,
    rt: &Handle,
    force_refresh: bool,
) -> Result<Vec<StorePlugin>, String> {
    let cache_file = store_cache_path();
    if !force_refresh && cache_file.is_file() {
        if let Ok(meta) = fs::metadata(&cache_file) {
            if let Ok(modified) = meta.modified() {
                if SystemTime::now()
                    .duration_since(modified)
                    .unwrap_or(Duration::MAX)
                    < Duration::from_secs(24 * 3600)
                {
                    if let Ok(raw) = fs::read_to_string(&cache_file) {
                        if let Ok(list) = serde_json::from_str::<Vec<StorePlugin>>(&raw) {
                            if !list.is_empty() {
                                return Ok(list);
                            }
                        }
                    }
                }
            }
        }
    }

    let client = http.clone();
    let raw_json = rt.block_on(async move {
        for url in MANIFEST_MIRRORS {
            if let Ok(resp) = client
                .get(*url)
                .timeout(Duration::from_secs(8))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(txt) = resp.text().await {
                        if txt.trim_start().starts_with('[') {
                            return Ok(txt);
                        }
                    }
                }
            }
        }
        Err("Failed to fetch Flow Launcher Store manifest from all mirrors".to_string())
    })?;

    let list: Vec<StorePlugin> =
        serde_json::from_str(&raw_json).map_err(|e| format!("Invalid manifest JSON: {}", e))?;

    let _ = fs::create_dir_all(Config::app_data_dir());
    let _ = fs::write(&cache_file, &raw_json);
    Ok(list)
}

fn sanitize_folder_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Safely extracts a plugin `.zip` archive into `dest_dir`, blocking zip-slip paths
/// and auto-flattening a single top-level wrapper folder if `plugin.json` lives inside it.
pub fn extract_plugin_zip_bytes(zip_bytes: &[u8], dest_dir: &Path) -> Result<PathBuf, String> {
    let reader = Cursor::new(zip_bytes);
    let mut archive =
        zip::ZipArchive::new(reader).map_err(|e| format!("Invalid zip archive: {}", e))?;

    if dest_dir.exists() {
        let _ = fs::remove_dir_all(dest_dir);
    }
    fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;

    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel_path) = file.enclosed_name().map(|p| p.to_path_buf()) else {
            return Err("Blocked unsafe path in zip archive".to_string());
        };
        let out_path = dest_dir.join(&rel_path);
        if file.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut buf = Vec::new();
            file.read_to_end(&mut buf).map_err(|e| e.to_string())?;
            fs::write(&out_path, &buf).map_err(|e| e.to_string())?;
        }
    }

    // Auto-flatten single wrapper directory if `plugin.json` is one level down
    if !dest_dir.join("plugin.json").is_file() {
        let entries: Vec<PathBuf> = fs::read_dir(dest_dir)
            .map_err(|e| e.to_string())?
            .filter_map(|e| e.ok().map(|x| x.path()))
            .collect();
        if entries.len() == 1 && entries[0].is_dir() && entries[0].join("plugin.json").is_file() {
            let wrapper = &entries[0];
            let inner: Vec<PathBuf> = fs::read_dir(wrapper)
                .map_err(|e| e.to_string())?
                .filter_map(|e| e.ok().map(|x| x.path()))
                .collect();
            for item in inner {
                if let Some(fname) = item.file_name() {
                    let target = dest_dir.join(fname);
                    fs::rename(&item, &target).map_err(|e| e.to_string())?;
                }
            }
            let _ = fs::remove_dir_all(wrapper);
        }
    }

    if !dest_dir.join("plugin.json").is_file() {
        return Err("Extracted archive does not contain plugin.json".to_string());
    }
    Ok(dest_dir.to_path_buf())
}

pub fn install_store_plugin(
    name: &str,
    version: &str,
    url_download: &str,
    http: &reqwest::Client,
    rt: &Handle,
) -> Result<PathBuf, String> {
    if url_download.trim().is_empty() {
        return Err("Plugin has no UrlDownload in manifest".to_string());
    }
    let client = http.clone();
    let url = url_download.to_string();
    let bytes = rt.block_on(async move {
        let resp = client
            .get(&url)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| format!("Download failed: {}", e))?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {} downloading plugin", resp.status()));
        }
        resp.bytes()
            .await
            .map(|b| b.to_vec())
            .map_err(|e| format!("Failed reading bytes: {}", e))
    })?;

    let safe = sanitize_folder_name(name);
    let folder = if version.trim().is_empty() {
        safe
    } else {
        format!("{}-{}", safe, sanitize_folder_name(version))
    };
    let dest = plugins_install_root().join(folder);
    extract_plugin_zip_bytes(&bytes, &dest)
}

pub fn uninstall_store_plugin(dir: &Path) -> Result<(), String> {
    let root = plugins_install_root();
    let canon_root = fs::canonicalize(&root).unwrap_or(root);
    let canon_dir = fs::canonicalize(dir).map_err(|e| e.to_string())?;
    if !canon_dir.starts_with(&canon_root) || canon_dir == canon_root {
        return Err("Refusing to remove directory outside Neolauncher\\Plugins".to_string());
    }
    fs::remove_dir_all(&canon_dir).map_err(|e| e.to_string())
}
