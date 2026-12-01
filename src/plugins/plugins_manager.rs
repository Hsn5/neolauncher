use crate::plugin::{
    fuzzy_score, ContextAction, Plugin, PluginContext, PluginMeta, Query, ResultAction,
    SearchResult,
};
use crate::store::is_store_language_compatible;

pub struct PluginsManagerPlugin {
    pub catalog: Vec<PluginMeta>,
}

impl Plugin for PluginsManagerPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "9f8f9b14-2518-4907-b211-35ab6290dee7".to_string(),
            name: "Plugins Manager & Store".to_string(),
            description: "Toggle plugins (pm <name>) or import from Flow Launcher Store (store <name>)".to_string(),
            version: "0.3.0".to_string(),
            keywords: vec!["pm".to_string(), "store".to_string()],
            builtin: true,
            usage_example: "pm | pm binance | store calc | pm install accent".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
        let kw = q.keyword.as_deref();
        if !matches!(kw, Some("pm") | Some("store")) {
            return Vec::new();
        }
        let needle_raw = q.search.trim();
        let is_store_mode = kw == Some("store") || needle_raw.to_lowercase().starts_with("install ");
        let needle = if let Some(rest) = needle_raw.strip_prefix("install ") {
            rest.trim()
        } else {
            needle_raw
        };

        if is_store_mode {
            let store_list = ctx.caches.store_plugins.read().unwrap();
            if store_list.is_empty() {
                return vec![SearchResult {
                    id: "store:open".to_string(),
                    title: "Open Flow Launcher Community Store".to_string(),
                    subtitle: "Browse & import 380+ Flow Launcher plugins (Ctrl+I -> Store)".to_string(),
                    score: 1000,
                    plugin_id: self.meta().id,
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::OpenStore,
                    context_actions: Vec::new(),
                }];
            }

            let mut results = Vec::new();
            for sp in store_list.iter() {
                let hay = format!("{} {} {}", sp.name, sp.description, sp.author);
                if let Some(mut score) = fuzzy_score(needle, &hay) {
                    let compat = is_store_language_compatible(&sp.language);
                    if compat {
                        score += 60;
                    }
                    let status_tag = if compat {
                        "Compatible — Enter to Import"
                    } else {
                        "C#/.NET — Enter to open GitHub"
                    };
                    results.push(SearchResult {
                        id: format!("store:{}", sp.id),
                        title: format!("{} (v{} • {})", sp.name, sp.version, sp.language),
                        subtitle: format!("[{}] {} — {}", status_tag, sp.author, sp.description),
                        score,
                        plugin_id: self.meta().id,
                        icon_path: None,
                        is_folder: false,
                        action: ResultAction::InstallStorePlugin {
                            id: sp.id.clone(),
                            name: sp.name.clone(),
                            version: sp.version.clone(),
                            language: sp.language.clone(),
                            url_download: sp.url_download.clone(),
                            website: if sp.website.is_empty() {
                                sp.url_source_code.clone()
                            } else {
                                sp.website.clone()
                            },
                        },
                        context_actions: vec![ContextAction {
                            label: "Open Plugin Website".to_string(),
                            action: ResultAction::OpenUrl(sp.website.clone()),
                        }],
                    });
                }
            }
            results.sort_by(|a, b| b.score.cmp(&a.score));
            results.truncate(12);
            return results;
        }

        let cfg = ctx.config.read().unwrap();
        let mut results = Vec::new();
        if needle.is_empty() {
            results.push(SearchResult {
                id: "pm:open_settings".to_string(),
                title: "Open Plugins Settings & Flow Store (Ctrl+I)".to_string(),
                subtitle: "Configure keywords, API tokens, and import Flow Launcher plugins".to_string(),
                score: 2000,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::OpenSettings,
                context_actions: Vec::new(),
            });
        }

        for meta in &self.catalog {
            if let Some(score) = fuzzy_score(needle, &meta.name) {
                let enabled = cfg.is_plugin_enabled(&meta.id);
                let status = if enabled { "Enabled" } else { "Disabled" };
                let kind = if meta.builtin {
                    "Native"
                } else if meta.plugin_dir.is_some() {
                    "Store"
                } else {
                    "Ported"
                };
                let mut ctx_acts = vec![ContextAction {
                    label: "Open Plugins Settings (Ctrl+I)".to_string(),
                    action: ResultAction::OpenSettings,
                }];
                if let Some(ref dir) = meta.plugin_dir {
                    ctx_acts.push(ContextAction {
                        label: "Uninstall Store Plugin".to_string(),
                        action: ResultAction::UninstallStorePlugin {
                            id: meta.id.clone(),
                            name: meta.name.clone(),
                            plugin_dir: dir.clone(),
                        },
                    });
                }
                results.push(SearchResult {
                    id: format!("pm:{}", meta.id),
                    title: format!("{} ({})", meta.name, status),
                    subtitle: format!("[{}] v{} — {} — Enter to toggle", kind, meta.version, meta.description),
                    score,
                    plugin_id: self.meta().id,
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::TogglePlugin(meta.id.clone()),
                    context_actions: ctx_acts,
                });
            }
        }
        results.sort_by(|a, b| b.score.cmp(&a.score));
        results
    }
}
