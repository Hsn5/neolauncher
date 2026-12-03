use crate::everything::{EverythingItem, EverythingStatus};
use crate::plugin::{
    fuzzy_score, ContextAction, Plugin, PluginContext, PluginMeta, Query, ResultAction,
    SearchResult,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use walkdir::WalkDir;

pub struct ExplorerPlugin;

fn expand_path_prefix(raw: &str) -> Option<PathBuf> {
    let s = raw.trim();
    if s.starts_with('~') {
        if let Some(base) = directories::UserDirs::new() {
            let rest = s.trim_start_matches('~').trim_start_matches(['\\', '/']);
            return Some(base.home_dir().join(rest));
        }
    }
    if s.len() >= 2 && s.as_bytes()[0].is_ascii_alphabetic() && s.as_bytes()[1] == b':' {
        return Some(PathBuf::from(s));
    }
    if s.starts_with(r"\\") {
        return Some(PathBuf::from(s));
    }
    None
}

fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

fn everything_item_to_result(
    item: EverythingItem,
    idx: usize,
    base_score: i64,
    plugin_id: &str,
) -> SearchResult {
    let subtitle = match (item.is_folder, item.size) {
        (true, _) => format!("Folder — {}", item.path),
        (false, Some(sz)) => format!("{} — {}", format_size(sz), item.path),
        (false, None) => item.full_path.clone(),
    };
    let action = if item.is_folder {
        ResultAction::OpenFolder(item.full_path.clone())
    } else {
        ResultAction::RunExe {
            path: item.full_path.clone(),
            args: Vec::new(),
            working_dir: None,
            admin: false,
        }
    };
    let mut context_actions = vec![
        ContextAction {
            label: "Open Containing Folder".to_string(),
            action: ResultAction::OpenFolder(item.full_path.clone()),
        },
        ContextAction {
            label: "Copy Full Path".to_string(),
            action: ResultAction::CopyText(item.full_path.clone()),
        },
    ];
    if !item.is_folder {
        context_actions.insert(
            0,
            ContextAction {
                label: "Run as Administrator".to_string(),
                action: ResultAction::RunExe {
                    path: item.full_path.clone(),
                    args: Vec::new(),
                    working_dir: None,
                    admin: true,
                },
            },
        );
    }

    SearchResult {
        id: format!("ev:{}", item.full_path),
        title: item.name,
        subtitle,
        score: base_score - idx as i64,
        plugin_id: plugin_id.to_string(),
        icon_path: Some(item.full_path),
        is_folder: item.is_folder,
        action,
        context_actions,
    }
}

impl Plugin for ExplorerPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "572be03c74c642baae319fc283e561a8".to_string(),
            name: "Explorer + Everything".to_string(),
            description: "Real-time Everything file/folder search (*, ev, f), doc:, and path browsing".to_string(),
            version: "0.2.0".to_string(),
            keywords: vec![
                "*".to_string(),
                "ev".to_string(),
                "f".to_string(),
                "doc:".to_string(),
            ],
            builtin: true,
            usage_example: "ev *.pdf | f invoice | doc:notes | C:\\Users".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
        let plugin_id = self.meta().id;
        let kw = q.keyword.as_deref();

        // 1. Explicit Everything file search: `ev <query>` or `f <query>`
        if matches!(kw, Some("ev") | Some("f")) {
            let search = q.search.trim();
            if search.is_empty() {
                return vec![SearchResult {
                    id: "ev:prompt".to_string(),
                    title: "Search files & folders with Everything".to_string(),
                    subtitle: "Type filename, extension (ext:pdf), or path filter".to_string(),
                    score: 100,
                    plugin_id,
                    icon_path: None,
                    is_folder: true,
                    action: ResultAction::None,
                    context_actions: Vec::new(),
                }];
            }

            let max_res = ctx.config.read().unwrap().everything_max_results.max(8);
            let gen_id = ctx.query_gen.current();
            return match ctx.everything.search_cancellable(
                search,
                max_res,
                Duration::from_millis(900),
                Some((ctx.query_gen.clone(), gen_id)),
            ) {
                Ok(items) => items
                    .into_iter()
                    .enumerate()
                    .map(|(i, it)| everything_item_to_result(it, i, 1000, &plugin_id))
                    .collect(),
                Err(EverythingStatus::NotRunning { exe_path }) => vec![SearchResult {
                    id: "ev:start".to_string(),
                    title: "Everything is not running — Start Everything".to_string(),
                    subtitle: format!("Launch {} in background to enable instant file search", exe_path),
                    score: 900,
                    plugin_id,
                    icon_path: Some(exe_path.clone()),
                    is_folder: false,
                    action: ResultAction::RunExe {
                        path: exe_path,
                        args: vec!["-startup".to_string()],
                        working_dir: None,
                        admin: false,
                    },
                    context_actions: Vec::new(),
                }],
                Err(EverythingStatus::NotInstalled) => vec![SearchResult {
                    id: "ev:missing".to_string(),
                    title: "Everything by Voidtools is not installed".to_string(),
                    subtitle: "Enter to open https://www.voidtools.com".to_string(),
                    score: 900,
                    plugin_id,
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::OpenUrl("https://www.voidtools.com/".to_string()),
                    context_actions: Vec::new(),
                }],
                Err(EverythingStatus::Connected { .. }) => Vec::new(),
            };
        }

        // 2. `doc:` mode
        if kw == Some("doc:") {
            let needle = q.search.trim();
            let Some(user_dirs) = directories::UserDirs::new() else {
                return Vec::new();
            };
            let mut dirs = Vec::new();
            if let Some(d) = user_dirs.document_dir() {
                dirs.push(d.to_path_buf());
            }
            if let Some(d) = user_dirs.desktop_dir() {
                dirs.push(d.to_path_buf());
            }
            if let Some(d) = user_dirs.download_dir() {
                dirs.push(d.to_path_buf());
            }
            let mut results = Vec::new();
            for dir in dirs {
                for entry in WalkDir::new(&dir).max_depth(3).into_iter().filter_map(|e| e.ok()) {
                    let p = entry.path();
                    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    if name.is_empty() {
                        continue;
                    }
                    if let Some(score) = fuzzy_score(needle, name) {
                        let p_str = p.to_string_lossy().to_string();
                        let is_dir = p.is_dir();
                        results.push(SearchResult {
                            id: format!("doc:{}", p_str),
                            title: name.to_string(),
                            subtitle: p_str.clone(),
                            score,
                            plugin_id: plugin_id.clone(),
                            icon_path: Some(p_str.clone()),
                            is_folder: is_dir,
                            action: if is_dir {
                                ResultAction::OpenFolder(p_str.clone())
                            } else {
                                ResultAction::RunExe {
                                    path: p_str.clone(),
                                    args: Vec::new(),
                                    working_dir: None,
                                    admin: false,
                                }
                            },
                            context_actions: vec![
                                ContextAction {
                                    label: "Open Containing Folder".to_string(),
                                    action: ResultAction::OpenFolder(p_str.clone()),
                                },
                                ContextAction {
                                    label: "Copy Path".to_string(),
                                    action: ResultAction::CopyText(p_str),
                                },
                            ],
                        });
                    }
                }
            }
            results.sort_by(|a, b| b.score.cmp(&a.score));
            results.truncate(8);
            return results;
        }

        if kw.is_some() {
            return Vec::new();
        }

        // 3. Direct path browsing (`C:\...` or `~`)
        if let Some(path) = expand_path_prefix(&q.search) {
            let (dir_to_list, filter) = if path.is_dir() {
                (path.clone(), String::new())
            } else {
                let parent = path.parent().unwrap_or(Path::new("")).to_path_buf();
                let file_part = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                (parent, file_part)
            };

            let mut results = Vec::new();
            if dir_to_list.is_dir() {
                let dir_str = dir_to_list.to_string_lossy().to_string();
                if filter.is_empty() {
                    results.push(SearchResult {
                        id: format!("exp:open:{}", dir_str),
                        title: format!("Open {}", dir_str),
                        subtitle: "Open folder in Windows Explorer".to_string(),
                        score: 1000,
                        plugin_id: plugin_id.clone(),
                        icon_path: Some(dir_str.clone()),
                        is_folder: true,
                        action: ResultAction::OpenFolder(dir_str),
                        context_actions: Vec::new(),
                    });
                }
                if let Ok(rd) = fs::read_dir(&dir_to_list) {
                    for entry in rd.filter_map(|e| e.ok()).take(100) {
                        let p = entry.path();
                        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                        if !filter.is_empty() && !name.to_lowercase().contains(&filter) {
                            continue;
                        }
                        let p_str = p.to_string_lossy().to_string();
                        let is_dir = p.is_dir();
                        results.push(SearchResult {
                            id: format!("exp:{}", p_str),
                            title: name.to_string(),
                            subtitle: p_str.clone(),
                            score: if is_dir { 500 } else { 400 },
                            plugin_id: plugin_id.clone(),
                            icon_path: Some(p_str.clone()),
                            is_folder: is_dir,
                            action: if is_dir {
                                ResultAction::Autocomplete(format!("{}\\", p_str))
                            } else {
                                ResultAction::RunExe {
                                    path: p_str.clone(),
                                    args: Vec::new(),
                                    working_dir: None,
                                    admin: false,
                                }
                            },
                            context_actions: vec![
                                ContextAction {
                                    label: "Open in Explorer".to_string(),
                                    action: ResultAction::OpenFolder(p_str.clone()),
                                },
                                ContextAction {
                                    label: "Copy Path".to_string(),
                                    action: ResultAction::CopyText(p_str),
                                },
                            ],
                        });
                    }
                }
            }
            results.truncate(8);
            return results;
        }

        // 4. Global `*` real-time Everything search (for queries >= 2 chars)
        let (ev_enabled, ev_max) = {
            let cfg = ctx.config.read().unwrap();
            (cfg.everything_in_global_search, cfg.everything_max_results)
        };
        let search = q.search.trim();
        if ev_enabled && search.len() >= 2 {
            let gen_id = ctx.query_gen.current();
            if let Ok(items) = ctx.everything.search_cancellable(
                search,
                ev_max,
                Duration::from_millis(600),
                Some((ctx.query_gen.clone(), gen_id)),
            ) {
                return items
                    .into_iter()
                    .enumerate()
                    .map(|(i, it)| everything_item_to_result(it, i, 75, &plugin_id))
                    .collect();
            }
        }

        Vec::new()
    }
}
