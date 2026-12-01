use crate::plugin::{
    fuzzy_score, Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult, SysCmd,
};

pub struct SysCommandsPlugin;

struct SysItem {
    name: &'static str,
    subtitle: &'static str,
    cmd: SysCmd,
}

const ITEMS: &[SysItem] = &[
    SysItem { name: "Shutdown", subtitle: "Shut down computer", cmd: SysCmd::Shutdown },
    SysItem { name: "Restart", subtitle: "Restart computer", cmd: SysCmd::Restart },
    SysItem { name: "Log Off", subtitle: "Sign out of Windows", cmd: SysCmd::Logoff },
    SysItem { name: "Lock", subtitle: "Lock workstation", cmd: SysCmd::Lock },
    SysItem { name: "Sleep", subtitle: "Put computer to sleep", cmd: SysCmd::Sleep },
    SysItem { name: "Hibernate", subtitle: "Hibernate computer", cmd: SysCmd::Hibernate },
    SysItem { name: "Empty Recycle Bin", subtitle: "Empty Windows Recycle Bin", cmd: SysCmd::EmptyRecycleBin },
    SysItem { name: "Neolauncher Settings", subtitle: "Open Neolauncher settings panel (Ctrl+I)", cmd: SysCmd::OpenSettings },
    SysItem { name: "Reload Plugin Data", subtitle: "Refresh programs, bookmarks, games, and uninstaller caches", cmd: SysCmd::Reload },
    SysItem { name: "Exit Neolauncher", subtitle: "Quit Neolauncher", cmd: SysCmd::Exit },
];

impl Plugin for SysCommandsPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "CEA08895D2544B019B2E9C5009600DF4".to_string(),
            name: "System Commands".to_string(),
            description: "Shutdown, Restart, Lock, Sleep, Empty Recycle Bin, Settings, Exit".to_string(),
            version: "0.2.0".to_string(),
            keywords: vec!["*".to_string()],
            builtin: true,
            usage_example: "lock | sleep | restart | empty recycle bin".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, _ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.is_some() || q.search.trim().is_empty() {
            return Vec::new();
        }
        let needle = q.search.trim();
        let mut results = Vec::new();
        for item in ITEMS {
            if let Some(score) = fuzzy_score(needle, item.name) {
                results.push(SearchResult {
                    id: format!("sys:{}", item.name),
                    title: item.name.to_string(),
                    subtitle: item.subtitle.to_string(),
                    score,
                    plugin_id: self.meta().id,
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::SystemCommand(item.cmd.clone()),
                    context_actions: Vec::new(),
                });
            }
        }
        results.sort_by(|a, b| b.score.cmp(&a.score));
        results
    }
}
