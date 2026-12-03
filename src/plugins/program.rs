use crate::plugin::{
    fuzzy_score, ContextAction, Plugin, PluginContext, PluginMeta, ProgramEntry, Query,
    ResultAction, SearchResult,
};
use crate::win_utils::run_hidden_powershell;
use std::collections::HashSet;
use std::path::Path;
use walkdir::WalkDir;

pub struct ProgramPlugin;

impl ProgramPlugin {
    pub fn scan_programs() -> Vec<ProgramEntry> {
        let mut entries = Vec::new();
        let mut seen = HashSet::new();

        let mut roots = Vec::new();
        if let Ok(pd) = std::env::var("ProgramData") {
            roots.push(format!(r"{}\Microsoft\Windows\Start Menu\Programs", pd));
        }
        if let Ok(ad) = std::env::var("APPDATA") {
            roots.push(format!(r"{}\Microsoft\Windows\Start Menu\Programs", ad));
        }

        for root in roots {
            if !Path::new(&root).exists() {
                continue;
            }
            for entry in WalkDir::new(&root).into_iter().filter_map(|e| e.ok()) {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                if !matches!(ext.as_str(), "lnk" | "exe" | "url") {
                    continue;
                }
                let name = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string();
                if name.is_empty() || name.to_lowercase().contains("uninstall") {
                    continue;
                }
                let key = name.to_lowercase();
                if seen.insert(key) {
                    entries.push(ProgramEntry {
                        name,
                        path: path.to_string_lossy().to_string(),
                        subtitle: path.to_string_lossy().to_string(),
                        is_uwp: false,
                    });
                }
            }
        }

        if let Ok(out) =
            run_hidden_powershell("Get-StartApps | ForEach-Object { \"$($_.Name)|$($_.AppID)\" }")
        {
            for line in out.lines() {
                if let Some((name, app_id)) = line.split_once('|') {
                    let name = name.trim().to_string();
                    let app_id = app_id.trim().to_string();
                    if name.is_empty() || app_id.is_empty() {
                        continue;
                    }
                    let key = name.to_lowercase();
                    if seen.insert(key) {
                        entries.push(ProgramEntry {
                            name,
                            path: format!("shell:AppsFolder\\{}", app_id),
                            subtitle: format!("Windows App: {}", app_id),
                            is_uwp: true,
                        });
                    }
                }
            }
        }

        entries
    }
}

impl Plugin for ProgramPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "791FC278BA414111B8D1886DFE447410".to_string(),
            name: "Program".to_string(),
            description: "Search Start Menu shortcuts & UWP apps with native icons".to_string(),
            version: "0.2.0".to_string(),
            keywords: vec!["*".to_string()],
            builtin: true,
            usage_example: "chrome | notepad | code".to_string(),
            plugin_dir: None,
        }
    }

    fn is_instant(&self) -> bool {
        true
    }

    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.is_some() || q.search.trim().is_empty() {
            return Vec::new();
        }
        let needle = q.search.trim();
        let needle_lower = needle.to_lowercase();
        let programs = ctx.caches.programs.read().unwrap();
        let mut results = Vec::new();

        for prog in programs.iter() {
            if let Some(mut score) = fuzzy_score(needle, &prog.name) {
                if prog.name.to_lowercase().starts_with(&needle_lower) {
                    score += 120;
                }
                if !prog.is_uwp {
                    score += 25;
                }
                let mut context_actions = vec![
                    ContextAction {
                        label: "Run as Administrator".to_string(),
                        action: ResultAction::RunExe {
                            path: prog.path.clone(),
                            args: Vec::new(),
                            working_dir: None,
                            admin: true,
                        },
                    },
                    ContextAction {
                        label: "Copy Path".to_string(),
                        action: ResultAction::CopyText(prog.path.clone()),
                    },
                ];
                if !prog.is_uwp {
                    context_actions.push(ContextAction {
                        label: "Open Containing Folder".to_string(),
                        action: ResultAction::OpenFolder(prog.path.clone()),
                    });
                }
                results.push(SearchResult {
                    id: format!("prog:{}", prog.path),
                    title: prog.name.clone(),
                    subtitle: prog.subtitle.clone(),
                    score: score + 40,
                    plugin_id: self.meta().id,
                    icon_path: if prog.is_uwp {
                        None
                    } else {
                        Some(prog.path.clone())
                    },
                    is_folder: false,
                    action: ResultAction::RunExe {
                        path: prog.path.clone(),
                        args: Vec::new(),
                        working_dir: None,
                        admin: false,
                    },
                    context_actions,
                });
            }
        }
        results.sort_by(|a, b| b.score.cmp(&a.score));
        results.truncate(8);
        results
    }
}
