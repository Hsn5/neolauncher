use crate::config::Config;
use crate::everything::EverythingClient;
use crate::icons::IconCache;
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config as MatcherConfig, Matcher, Utf32Str};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use tokio::runtime::Handle;

#[derive(Clone, Default)]
pub struct QueryGeneration {
    counter: Arc<AtomicU64>,
}

impl QueryGeneration {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn next(&self) -> u64 {
        self.counter.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn current(&self) -> u64 {
        self.counter.load(Ordering::Acquire)
    }

    pub fn is_stale(&self, gen: u64) -> bool {
        self.current() != gen
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub raw: String,
    pub keyword: Option<String>,
    pub search: String,
}

impl Query {
    pub fn parse(raw: &str, registered_keywords: &[String]) -> Self {
        let trimmed = raw.trim_start();
        if trimmed.is_empty() {
            return Self {
                raw: raw.to_string(),
                keyword: None,
                search: String::new(),
            };
        }

        // Symbol / colon prefixes that work immediately without a trailing space
        for sym in [">", "?"] {
            if let Some(rest) = trimmed.strip_prefix(sym) {
                if registered_keywords.iter().any(|k| k == sym) {
                    return Self {
                        raw: raw.to_string(),
                        keyword: Some(sym.to_string()),
                        search: rest.trim_start().to_string(),
                    };
                }
            }
        }

        if let Some(rest) = trimmed.strip_prefix("doc:") {
            if registered_keywords.iter().any(|k| k == "doc:") {
                return Self {
                    raw: raw.to_string(),
                    keyword: Some("doc:".to_string()),
                    search: rest.trim_start().to_string(),
                };
            }
        }

        // Word/letter keywords require trailing whitespace so typing "g", "git", "google" never hijacks mid-word
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let first = parts.next().unwrap_or("");
        if let Some(rest_raw) = parts.next() {
            let first_lower = first.to_lowercase();
            if let Some(matched) = registered_keywords
                .iter()
                .find(|k| *k != "*" && k.to_lowercase() == first_lower)
            {
                return Self {
                    raw: raw.to_string(),
                    keyword: Some(matched.clone()),
                    search: rest_raw.trim_start().to_string(),
                };
            }
        }

        Self {
            raw: raw.to_string(),
            keyword: None,
            search: trimmed.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaCommand {
    PlayPause,
    Next,
    Previous,
    Stop,
    Mute,
    VolumeUp,
    VolumeDown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoSleepCommand {
    EnableIndefinite,
    EnableMinutes(u64),
    Disable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SysCmd {
    Shutdown,
    Restart,
    Logoff,
    Lock,
    Sleep,
    Hibernate,
    EmptyRecycleBin,
    OpenSettings,
    Reload,
    Exit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResultAction {
    OpenUrl(String),
    RunExe {
        path: String,
        args: Vec<String>,
        working_dir: Option<String>,
        admin: bool,
    },
    RunShell {
        command: String,
        powershell: bool,
        admin: bool,
        keep_open: bool,
    },
    OpenFolder(String),
    CopyText(String),
    KillProcess {
        pid: u32,
        name: String,
        kill_all: bool,
    },
    SetBrightness(u32),
    SwitchAudio(String),
    MediaKey(MediaCommand),
    NoSleep(NoSleepCommand),
    TriggerOcr,
    TogglePinWindow {
        hwnd: isize,
        title: String,
        pin: bool,
    },
    SendToAntigravity {
        prompt: String,
        submit: bool,
    },
    PickScreenColor,
    Uninstall(String),
    SystemCommand(SysCmd),
    Autocomplete(String),
    TogglePlugin(String),
    OpenSettings,
    OpenGuide,
    OpenStore,
    InstallStorePlugin {
        id: String,
        name: String,
        version: String,
        language: String,
        url_download: String,
        website: String,
    },
    UninstallStorePlugin {
        id: String,
        name: String,
        plugin_dir: String,
    },
    JsonRpcAction {
        plugin_dir: String,
        execute_file: String,
        language: String,
        method: String,
        parameters: Vec<serde_json::Value>,
    },
    None,
}

#[derive(Debug, Clone)]
pub struct ContextAction {
    pub label: String,
    pub action: ResultAction,
}

#[derive(Debug, Clone)]
pub struct SearchResult {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub score: i64,
    pub plugin_id: String,
    pub icon_path: Option<String>,
    pub is_folder: bool,
    pub action: ResultAction,
    pub context_actions: Vec<ContextAction>,
}

#[derive(Debug, Clone)]
pub struct PluginMeta {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub keywords: Vec<String>,
    pub builtin: bool,
    pub usage_example: String,
    pub plugin_dir: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ProgramEntry {
    pub name: String,
    pub path: String,
    pub subtitle: String,
    pub is_uwp: bool,
}

#[derive(Debug, Clone)]
pub struct BookmarkEntry {
    pub title: String,
    pub url: String,
    pub browser: String,
}

#[derive(Debug, Clone)]
pub struct GameEntry {
    pub name: String,
    pub platform: String,
    pub launch_target: String,
}

#[derive(Debug, Clone)]
pub struct UninstallEntry {
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub uninstall_string: String,
}

#[derive(Debug, Clone)]
pub struct ClipboardEntry {
    pub text: String,
    pub timestamp: String,
}

#[derive(Debug, Clone)]
pub struct NoSleepState {
    pub active: bool,
    pub until_epoch_secs: Option<u64>,
}

pub struct SharedCaches {
    pub programs: RwLock<Vec<ProgramEntry>>,
    pub bookmarks: RwLock<Vec<BookmarkEntry>>,
    pub games: RwLock<Vec<GameEntry>>,
    pub uninstallers: RwLock<Vec<UninstallEntry>>,
    pub clipboard: RwLock<Vec<ClipboardEntry>>,
    pub no_sleep: RwLock<NoSleepState>,
    pub current_brightness: RwLock<Option<u32>>,
    pub audio_devices: RwLock<Vec<(String, bool)>>,
    pub store_plugins: RwLock<Vec<crate::store::StorePlugin>>,
}

impl Default for SharedCaches {
    fn default() -> Self {
        Self {
            programs: RwLock::new(Vec::new()),
            bookmarks: RwLock::new(Vec::new()),
            games: RwLock::new(Vec::new()),
            uninstallers: RwLock::new(Vec::new()),
            clipboard: RwLock::new(Vec::new()),
            no_sleep: RwLock::new(NoSleepState {
                active: false,
                until_epoch_secs: None,
            }),
            current_brightness: RwLock::new(None),
            audio_devices: RwLock::new(Vec::new()),
            store_plugins: RwLock::new(Vec::new()),
        }
    }
}

#[derive(Clone)]
pub struct PluginContext {
    pub config: Arc<RwLock<Config>>,
    pub caches: Arc<SharedCaches>,
    pub icons: Arc<IconCache>,
    pub everything: EverythingClient,
    pub http: reqwest::Client,
    pub rt: Handle,
    pub query_gen: QueryGeneration,
}

pub trait Plugin: Send + Sync {
    fn meta(&self) -> PluginMeta;
    fn is_instant(&self) -> bool {
        false
    }
    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult>;
}

pub fn fuzzy_score(needle: &str, haystack: &str) -> Option<i64> {
    if needle.is_empty() {
        return Some(10);
    }
    let mut matcher = Matcher::new(MatcherConfig::DEFAULT);
    let pattern = Pattern::parse(needle, CaseMatching::Ignore, Normalization::Smart);
    let mut buf = Vec::new();
    let haystack_utf32 = Utf32Str::new(haystack, &mut buf);
    pattern
        .score(haystack_utf32, &mut matcher)
        .map(|s| s as i64)
}
