use crate::plugin::{
    ContextAction, Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult,
};

pub struct ShellPlugin;

impl Plugin for ShellPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "D409510CD0D2481F853690A07E6DC426".to_string(),
            name: "Shell".to_string(),
            description: "Execute PowerShell or CMD commands directly (> command)".to_string(),
            version: "0.2.0".to_string(),
            keywords: vec![">".to_string()],
            builtin: true,
            usage_example: "> ipconfig /all | > cargo --version".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, _ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.as_deref() != Some(">") {
            return Vec::new();
        }
        let cmd = q.search.trim();
        if cmd.is_empty() {
            return vec![SearchResult {
                id: "shell:help".to_string(),
                title: "Type a PowerShell or CMD command...".to_string(),
                subtitle: "Example: > ipconfig /all".to_string(),
                score: 100,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::None,
                context_actions: Vec::new(),
            }];
        }

        vec![
            SearchResult {
                id: format!("shell:ps:{}", cmd),
                title: format!("PowerShell: {}", cmd),
                subtitle: "Run in PowerShell (Enter to run, Ctrl+O for Admin)".to_string(),
                score: 1000,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::RunShell {
                    command: cmd.to_string(),
                    powershell: true,
                    admin: false,
                    keep_open: true,
                },
                context_actions: vec![
                    ContextAction {
                        label: "Run PowerShell as Administrator".to_string(),
                        action: ResultAction::RunShell {
                            command: cmd.to_string(),
                            powershell: true,
                            admin: true,
                            keep_open: true,
                        },
                    },
                    ContextAction {
                        label: "Run in CMD".to_string(),
                        action: ResultAction::RunShell {
                            command: cmd.to_string(),
                            powershell: false,
                            admin: false,
                            keep_open: true,
                        },
                    },
                ],
            },
            SearchResult {
                id: format!("shell:cmd:{}", cmd),
                title: format!("CMD: {}", cmd),
                subtitle: "Run in Command Prompt".to_string(),
                score: 800,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::RunShell {
                    command: cmd.to_string(),
                    powershell: false,
                    admin: false,
                    keep_open: true,
                },
                context_actions: vec![ContextAction {
                    label: "Run CMD as Administrator".to_string(),
                    action: ResultAction::RunShell {
                        command: cmd.to_string(),
                        powershell: false,
                        admin: true,
                        keep_open: true,
                    },
                }],
            },
        ]
    }
}
