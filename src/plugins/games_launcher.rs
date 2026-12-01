use crate::plugin::{
    fuzzy_score, GameEntry, Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult,
};
use crate::plugins::steam_search::scan_steam_games;
use serde_json::Value;
use std::fs;
use std::path::Path;

pub struct GamesLauncherPlugin;

impl GamesLauncherPlugin {
    pub fn scan_all_games(steam_path_override: Option<&str>) -> Vec<GameEntry> {
        let mut games = scan_steam_games(steam_path_override);

        let epic_dir = Path::new(r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests");
        if epic_dir.is_dir() {
            if let Ok(rd) = fs::read_dir(epic_dir) {
                for entry in rd.filter_map(|e| e.ok()) {
                    let p = entry.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("item") {
                        if let Ok(raw) = fs::read_to_string(&p) {
                            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                                let name = v.get("DisplayName").and_then(|x| x.as_str()).unwrap_or("");
                                let app = v.get("AppName").and_then(|x| x.as_str()).unwrap_or("");
                                let ns = v.get("CatalogNamespace").and_then(|x| x.as_str()).unwrap_or("");
                                let item_id = v.get("CatalogItemId").and_then(|x| x.as_str()).unwrap_or("");
                                if !name.is_empty() && !app.is_empty() {
                                    games.push(GameEntry {
                                        name: name.to_string(),
                                        platform: "Epic Games".to_string(),
                                        launch_target: format!(
                                            "com.epicgames.launcher://apps/{}%3A{}%3A{}?action=launch&silent=true",
                                            ns, item_id, app
                                        ),
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        if let Some(base) = directories::BaseDirs::new() {
            let custom_dir = base
                .data_dir()
                .join("FlowLauncher")
                .join("Settings")
                .join("Plugins")
                .join("GamesLauncher Custom Shortcuts");
            if custom_dir.is_dir() {
                if let Ok(rd) = fs::read_dir(&custom_dir) {
                    for entry in rd.filter_map(|e| e.ok()) {
                        let p = entry.path();
                        if p.is_file() {
                            let name = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
                            if !name.is_empty() {
                                games.push(GameEntry {
                                    name,
                                    platform: "Custom Shortcut".to_string(),
                                    launch_target: p.to_string_lossy().to_string(),
                                });
                            }
                        }
                    }
                }
            }
        }

        games
    }
}

impl Plugin for GamesLauncherPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "54545DC7B3A542DBB6C7DA50DEAD455B".to_string(),
            name: "GamesLauncher".to_string(),
            description: "Search and launch Steam, Epic Games, and Custom Shortcuts (gl <game>)".to_string(),
            version: "1.9.3".to_string(),
            keywords: vec!["gl".to_string()],
            builtin: false,
            usage_example: "gl god of war | gl signalis".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.as_deref() != Some("gl") {
            return Vec::new();
        }
        let needle = q.search.trim();
        let games = ctx.caches.games.read().unwrap();
        let mut results = Vec::new();
        for g in games.iter() {
            if let Some(score) = fuzzy_score(needle, &g.name) {
                let icon_path = if Path::new(&g.launch_target).exists() {
                    Some(g.launch_target.clone())
                } else {
                    None
                };
                results.push(SearchResult {
                    id: format!("gl:{}:{}", g.platform, g.launch_target),
                    title: g.name.clone(),
                    subtitle: format!("[{}] Launch game", g.platform),
                    score,
                    plugin_id: self.meta().id,
                    icon_path,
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
