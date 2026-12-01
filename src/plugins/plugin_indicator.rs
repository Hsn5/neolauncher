use crate::plugin::{
    fuzzy_score, ContextAction, Plugin, PluginContext, PluginMeta, Query, ResultAction,
    SearchResult,
};

pub struct PluginIndicatorPlugin {
    pub catalog: Vec<PluginMeta>,
}

impl Plugin for PluginIndicatorPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "6A122269676E40EB86EB543B945932B9".to_string(),
            name: "Plugin Indicator & Guide".to_string(),
            description: "List all plugins, keywords, and usage examples (? or guide)".to_string(),
            version: "0.3.0".to_string(),
            keywords: vec!["?".to_string(), "guide".to_string()],
            builtin: true,
            usage_example: "? | guide | guide everything".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
        let kw = q.keyword.as_deref();
        if !matches!(kw, Some("?") | Some("guide")) {
            return Vec::new();
        }
        let needle = q.search.trim();
        let cfg = ctx.config.read().unwrap();
        let mut results = Vec::new();

        if needle.is_empty() {
            results.push(SearchResult {
                id: "guide:open_hub".to_string(),
                title: "Open Interactive Plugins Guide (Ctrl+G)".to_string(),
                subtitle: "Browse all plugins, usage examples, and keyboard shortcuts".to_string(),
                score: 2000,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::OpenGuide,
                context_actions: Vec::new(),
            });
        }

        for meta in &self.catalog {
            let eff = cfg.effective_keywords(&meta.id, &meta.keywords);
            let first_kw = eff.first().map(String::as_str).unwrap_or("*");
            let label = format!("{} {} {}", first_kw, meta.name, meta.usage_example);
            if let Some(score) = fuzzy_score(needle, &label) {
                let autocomplete = if first_kw == "*" {
                    String::new()
                } else if first_kw == ">" || first_kw == "?" || first_kw == "doc:" {
                    first_kw.to_string()
                } else {
                    format!("{} ", first_kw)
                };
                results.push(SearchResult {
                    id: format!("ind:{}", meta.id),
                    title: format!("{}  [{}]", meta.name, eff.join(", ")),
                    subtitle: format!("Try: {}  —  {}", meta.usage_example, meta.description),
                    score,
                    plugin_id: self.meta().id,
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::Autocomplete(autocomplete),
                    context_actions: vec![ContextAction {
                        label: "Open Full Plugins Guide (Ctrl+G)".to_string(),
                        action: ResultAction::OpenGuide,
                    }],
                });
            }
        }
        results.sort_by(|a, b| b.score.cmp(&a.score));
        results
    }
}
