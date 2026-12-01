use crate::plugin::{
    fuzzy_score, GameEntry, Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult,
};
use std::fs;
use std::path::PathBuf;
use winreg::enums::HKEY_LOCAL_MACHINE;
use winreg::RegKey;

pub struct SteamSearchPlugin;

pub fn parse_vdf_kv(content: &str, key_name: &str) -> Vec<String> {
    let mut vals = Vec::new();
    let needle = format!("\"{}\"", key_name.to_lowercase());
    for line in content.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_lowercase();
        if lower.starts_with(&needle) {
            let rest = trimmed[needle.len()..].trim();
            if let Some(inner) = rest.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                vals.push(inner.replace("\\\\", "\\"));
            }
        }
    }
    vals
}

pub fn parse_acf_manifest(content: &str) -> Option<(String, String)> {
    let appid = parse_vdf_kv(content, "appid").into_iter().next()?;
    let name = parse_vdf_kv(content, "name").into_iter().next()?;
    Some((appid, name))
}

pub fn find_steam_install_path(override_path: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = override_path {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return Some(pb);
        }
    }
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    if let Ok(key) = hklm.open_subkey(r"SOFTWARE\WOW6432Node\Valve\Steam") {
        if let Ok(path) = key.get_value::<String, _>("InstallPath") {
            let pb = PathBuf::from(path);
            if pb.exists() {
                return Some(pb);
            }
        }
    }
    let default = PathBuf::from(r"C:\Program Files (x86)\Steam");
    if default.exists() {
        Some(default)
    } else {
        None
    }
}

pub fn scan_steam_games(override_path: Option<&str>) -> Vec<GameEntry> {
    let Some(steam_dir) = find_steam_install_path(override_path) else {
        return Vec::new();
    };
    let mut library_paths = vec![steam_dir.clone()];
    let lib_vdf = steam_dir.join("steamapps").join("libraryfolders.vdf");
    if let Ok(raw) = fs::read_to_string(&lib_vdf) {
        for p in parse_vdf_kv(&raw, "path") {
            let pb = PathBuf::from(p);
            if pb.exists() && !library_paths.contains(&pb) {
                library_paths.push(pb);
            }
        }
    }

    let mut games = Vec::new();
    for lib in library_paths {
        let steamapps = lib.join("steamapps");
        if !steamapps.is_dir() {
            continue;
        }
        if let Ok(rd) = fs::read_dir(&steamapps) {
            for entry in rd.filter_map(|e| e.ok()) {
                let p = entry.path();
                let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                if fname.starts_with("appmanifest_") && fname.ends_with(".acf") {
                    if let Ok(raw) = fs::read_to_string(&p) {
                        if let Some((appid, name)) = parse_acf_manifest(&raw) {
                            if appid == "228980" {
                                continue;
                            }
                            games.push(GameEntry {
                                name,
                                platform: "Steam".to_string(),
                                launch_target: format!("steam://rungameid/{}", appid),
                            });
                        }
                    }
                }
            }
        }
    }
    games
}

impl Plugin for SteamSearchPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "4D5DF575E4964C6AAADCF86134F09CC0".to_string(),
            name: "Steam Search".to_string(),
            description: "Search and launch installed Steam games (st <game>)".to_string(),
            version: "10.0.1".to_string(),
            keywords: vec!["st".to_string()],
            builtin: false,
            usage_example: "st elden ring".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.as_deref() != Some("st") {
            return Vec::new();
        }
        let needle = q.search.trim();
        let games = ctx.caches.games.read().unwrap();
        let mut results = Vec::new();
        for g in games.iter().filter(|g| g.platform == "Steam") {
            if let Some(score) = fuzzy_score(needle, &g.name) {
                results.push(SearchResult {
                    id: format!("st:{}", g.launch_target),
                    title: g.name.clone(),
                    subtitle: format!("Launch via Steam ({})", g.launch_target),
                    score,
                    plugin_id: self.meta().id,
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::OpenUrl(g.launch_target.clone()),
                    context_actions: Vec::new(),
                });
            }
        }
        results.sort_by(|a, b| b.score.cmp(&a.score));
        results.truncate(10);
        results
    }
}
