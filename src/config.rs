use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ThemeMode {
    RofiLightMica,
    Win11DarkMica,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub hotkey: String,
    pub theme: ThemeMode,
    pub max_results: usize,
    pub show_clock: bool,
    #[serde(default = "default_true")]
    pub hide_on_blur: bool,
    pub window_width: f32,
    pub disabled_plugins: HashSet<String>,
    pub everything_in_global_search: bool,
    pub everything_max_results: u32,
    // Plugin-specific settings
    pub raindrop_token: String,
    pub raindrop_cache_ttl_secs: u64,
    pub ocr_backend: String,
    pub ocr_ollama_url: String,
    pub ocr_hf_api_key: String,
    pub libretranslate_url: String,
    pub map_paste_default_location: String,
    pub map_paste_append_default: bool,
    pub map_paste_utm_app: String,
    pub steam_path: Option<String>,
    pub games_sync_steam: bool,
    pub games_sync_epic: bool,
    pub games_sync_gog: bool,
    pub no_sleep_keep_display: bool,
    #[serde(default)]
    pub custom_plugin_keywords: HashMap<String, Vec<String>>,
    pub custom_plugin_settings: HashMap<String, String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: "Alt+Space".to_string(),
            theme: ThemeMode::RofiLightMica,
            max_results: 6,
            show_clock: true,
            hide_on_blur: true,
            window_width: 680.0,
            disabled_plugins: HashSet::new(),
            everything_in_global_search: true,
            everything_max_results: 6,
            raindrop_token: String::new(),
            raindrop_cache_ttl_secs: 300,
            ocr_backend: "ollama".to_string(),
            ocr_ollama_url: "http://localhost:11434".to_string(),
            ocr_hf_api_key: String::new(),
            libretranslate_url: "https://libretranslate.com/translate".to_string(),
            map_paste_default_location: String::new(),
            map_paste_append_default: false,
            map_paste_utm_app: "map-paste".to_string(),
            steam_path: None,
            games_sync_steam: true,
            games_sync_epic: true,
            games_sync_gog: true,
            no_sleep_keep_display: true,
            custom_plugin_keywords: HashMap::new(),
            custom_plugin_settings: HashMap::new(),
        }
    }
}

impl Config {
    pub fn app_data_dir() -> PathBuf {
        if let Some(proj) = directories::BaseDirs::new() {
            proj.data_dir().join("Neolauncher")
        } else {
            PathBuf::from(".")
        }
    }

    pub fn config_path() -> PathBuf {
        Self::app_data_dir().join("config.json")
    }

    pub fn history_path() -> PathBuf {
        Self::app_data_dir().join("history.json")
    }

    pub fn load_or_init() -> Self {
        let path = Self::config_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(cfg) = serde_json::from_str::<Config>(&raw) {
                return cfg;
            }
        }
        let mut cfg = Self::default();
        cfg.import_from_flow_launcher();
        let _ = cfg.save();
        cfg
    }

    pub fn save(&self) -> Result<(), String> {
        let dir = Self::app_data_dir();
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(Self::config_path(), json).map_err(|e| e.to_string())
    }

    pub fn is_plugin_enabled(&self, id: &str) -> bool {
        !self.disabled_plugins.contains(id)
    }

    pub fn toggle_plugin(&mut self, id: &str) -> bool {
        if self.disabled_plugins.contains(id) {
            self.disabled_plugins.remove(id);
            true
        } else {
            self.disabled_plugins.insert(id.to_string());
            false
        }
    }

    pub fn effective_keywords(&self, plugin_id: &str, defaults: &[String]) -> Vec<String> {
        if let Some(custom) = self.custom_plugin_keywords.get(plugin_id) {
            if !custom.is_empty() {
                return custom.clone();
            }
        }
        defaults.to_vec()
    }

    pub fn set_plugin_keywords(&mut self, plugin_id: &str, keywords: Vec<String>) {
        if keywords.is_empty() {
            self.custom_plugin_keywords.remove(plugin_id);
        } else {
            self.custom_plugin_keywords
                .insert(plugin_id.to_string(), keywords);
        }
    }

    pub fn import_from_flow_launcher(&mut self) {
        let Some(base) = directories::BaseDirs::new() else {
            return;
        };
        let fl_settings = base.data_dir().join("FlowLauncher").join("Settings");
        if !fl_settings.exists() {
            return;
        }

        if let Ok(raw) = fs::read_to_string(fl_settings.join("Settings.json")) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(theme) = v.get("Theme").and_then(|x| x.as_str()) {
                    if theme.to_lowercase().contains("dark") {
                        self.theme = ThemeMode::Win11DarkMica;
                    }
                }
                if let Some(clock) = v.get("UseClock").and_then(|x| x.as_bool()) {
                    self.show_clock = clock;
                }
            }
        }

        let plugins_dir = fl_settings.join("Plugins");

        if let Ok(raw) = fs::read_to_string(plugins_dir.join("FlowOCR").join("Settings.json")) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(b) = v.get("backend").and_then(|x| x.as_str()) {
                    self.ocr_backend = b.to_string();
                }
                if let Some(u) = v.get("ollama_entrypoint").and_then(|x| x.as_str()) {
                    self.ocr_ollama_url = u.to_string();
                }
                if let Some(k) = v.get("hf_api_key").and_then(|x| x.as_str()) {
                    self.ocr_hf_api_key = k.to_string();
                }
            }
        }

        if let Ok(raw) = fs::read_to_string(plugins_dir.join("FlowRaindrop").join("Settings.json")) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(t) = v.get("api_token").and_then(|x| x.as_str()) {
                    self.raindrop_token = t.to_string();
                }
            }
        }

        if let Ok(raw) = fs::read_to_string(plugins_dir.join("MapPaste").join("Settings.json")) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(b) = v.get("appendDefaultLocation").and_then(|x| x.as_bool()) {
                    self.map_paste_append_default = b;
                }
                if let Some(d) = v.get("defaultLocation").and_then(|x| x.as_str()) {
                    self.map_paste_default_location = d.to_string();
                }
                if let Some(a) = v.get("appNameForUtm").and_then(|x| x.as_str()) {
                    self.map_paste_utm_app = a.to_string();
                }
            }
        }

        if let Ok(raw) = fs::read_to_string(plugins_dir.join("Steam Search").join("Settings.json")) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(p) = v.get("steam_path").and_then(|x| x.as_str()) {
                    self.steam_path = Some(p.to_string());
                }
            }
        }
    }
}

pub fn load_history() -> Vec<String> {
    let path = Config::history_path();
    if let Ok(raw) = fs::read_to_string(path) {
        if let Ok(h) = serde_json::from_str::<Vec<String>>(&raw) {
            return h;
        }
    }
    Vec::new()
}

pub fn push_history(history: &mut Vec<String>, query: &str) {
    let q = query.trim();
    if q.is_empty() {
        return;
    }
    history.retain(|item| item != q);
    history.insert(0, q.to_string());
    history.truncate(50);
    if let Ok(json) = serde_json::to_string_pretty(history) {
        std::thread::spawn(move || {
            let _ = fs::create_dir_all(Config::app_data_dir());
            let _ = fs::write(Config::history_path(), json);
        });
    }
}
