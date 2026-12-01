use crate::plugin::{
    fuzzy_score, ContextAction, Plugin, PluginContext, PluginMeta, Query, ResultAction,
    SearchResult, UninstallEntry,
};
use std::collections::HashSet;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use winreg::RegKey;

pub struct UninstallerPlugin;

impl UninstallerPlugin {
    pub fn scan_uninstallers() -> Vec<UninstallEntry> {
        let mut entries = Vec::new();
        let mut seen = HashSet::new();

        let roots = [
            (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
            (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
            (HKEY_CURRENT_USER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
        ];

        for (hive, subkey_path) in roots {
            let root = RegKey::predef(hive);
            let Ok(uninst_key) = root.open_subkey(subkey_path) else {
                continue;
            };
            for sub_name in uninst_key.enum_keys().filter_map(|k| k.ok()) {
                let Ok(app_key) = uninst_key.open_subkey(&sub_name) else {
                    continue;
                };
                let sys_comp: u32 = app_key.get_value("SystemComponent").unwrap_or(0);
                if sys_comp == 1 {
                    continue;
                }
                let Ok(name) = app_key.get_value::<String, _>("DisplayName") else {
                    continue;
                };
                let Ok(uninstall_string) = app_key.get_value::<String, _>("UninstallString") else {
                    continue;
                };
                let name = name.trim().to_string();
                if name.is_empty() || uninstall_string.trim().is_empty() {
                    continue;
                }
                if seen.insert(name.to_lowercase()) {
                    let publisher = app_key.get_value::<String, _>("Publisher").unwrap_or_default();
                    let version = app_key.get_value::<String, _>("DisplayVersion").unwrap_or_default();
                    entries.push(UninstallEntry {
                        name,
                        publisher,
                        version,
                        uninstall_string,
                    });
                }
            }
        }
        entries
    }
}

impl Plugin for UninstallerPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "dd2fd217-e332-4fbd-9012-4940e08d41a7".to_string(),
            name: "Uninstaller+".to_string(),
            description: "Search and uninstall installed Windows applications (uni <app>)".to_string(),
            version: "2.0.5".to_string(),
            keywords: vec!["uni".to_string()],
            builtin: false,
            usage_example: "uni vlc | uni node".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.as_deref() != Some("uni") {
            return Vec::new();
        }
        let needle = q.search.trim();
        let list = ctx.caches.uninstallers.read().unwrap();
        let mut results = Vec::new();
        for item in list.iter() {
            if let Some(score) = fuzzy_score(needle, &item.name) {
                results.push(SearchResult {
                    id: format!("uni:{}", item.name),
                    title: if item.version.is_empty() {
                        item.name.clone()
                    } else {
                        format!("{} ({})", item.name, item.version)
                    },
                    subtitle: format!(
                        "{} — Enter to run uninstaller",
                        if item.publisher.is_empty() {
                            &item.uninstall_string
                        } else {
                            &item.publisher
                        }
                    ),
                    score,
                    plugin_id: self.meta().id,
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::Uninstall(item.uninstall_string.clone()),
                    context_actions: vec![ContextAction {
                        label: "Copy Uninstall Command".to_string(),
                        action: ResultAction::CopyText(item.uninstall_string.clone()),
                    }],
                });
            }
        }
        results.sort_by(|a, b| b.score.cmp(&a.score));
        results.truncate(10);
        results
    }
}
