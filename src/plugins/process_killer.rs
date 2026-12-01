use crate::plugin::{
    fuzzy_score, ContextAction, Plugin, PluginContext, PluginMeta, Query, ResultAction,
    SearchResult,
};
use sysinfo::System;

pub struct ProcessKillerPlugin;

impl Plugin for ProcessKillerPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "b64d0a79-329a-48b0-b53f-d658318a1bf6".to_string(),
            name: "Process Killer".to_string(),
            description: "Search and terminate running processes (kill <name>)".to_string(),
            version: "0.2.0".to_string(),
            keywords: vec!["kill".to_string()],
            builtin: true,
            usage_example: "kill chrome | kill node".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, _ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.as_deref() != Some("kill") {
            return Vec::new();
        }
        let needle = q.search.trim();
        let mut sys = System::new();
        sys.refresh_processes(sysinfo::ProcessesToUpdate::All);

        let mut results = Vec::new();
        for (pid, proc_) in sys.processes() {
            let name = proc_.name().to_string_lossy().to_string();
            let pid_u32 = pid.as_u32();
            if let Some(score) = fuzzy_score(needle, &name) {
                let mem_mb = proc_.memory() / (1024 * 1024);
                let exe_path = proc_.exe().map(|p| p.to_string_lossy().to_string());
                results.push(SearchResult {
                    id: format!("kill:{}:{}", pid_u32, name),
                    title: format!("{} (PID: {})", name, pid_u32),
                    subtitle: format!("Memory: {} MB — Enter to kill PID, Ctrl+O to kill all", mem_mb),
                    score: score + (mem_mb.min(500) as i64 / 20),
                    plugin_id: self.meta().id,
                    icon_path: exe_path,
                    is_folder: false,
                    action: ResultAction::KillProcess {
                        pid: pid_u32,
                        name: name.clone(),
                        kill_all: false,
                    },
                    context_actions: vec![
                        ContextAction {
                            label: format!("Kill all '{}'", name),
                            action: ResultAction::KillProcess {
                                pid: pid_u32,
                                name: name.clone(),
                                kill_all: true,
                            },
                        },
                        ContextAction {
                            label: "Copy PID".to_string(),
                            action: ResultAction::CopyText(pid_u32.to_string()),
                        },
                    ],
                });
            }
        }
        results.sort_by(|a, b| b.score.cmp(&a.score));
        results.truncate(12);
        results
    }
}
