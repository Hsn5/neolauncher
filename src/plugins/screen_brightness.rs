use crate::plugin::{
    Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult,
};

pub struct ScreenBrightnessPlugin;

impl Plugin for ScreenBrightnessPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "eb0c1059-1824-4fa6-b04e-aaeb4303cbe1".to_string(),
            name: "ScreenBrightness".to_string(),
            description: "Adjust monitor brightness asynchronously (sb 50 | sb +10 | sb -10)".to_string(),
            version: "0.0.10".to_string(),
            keywords: vec!["sb".to_string()],
            builtin: false,
            usage_example: "sb 75 | sb +10 | sb -10".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.as_deref() != Some("sb") {
            return Vec::new();
        }
        let arg = q.search.trim();
        let current = ctx.caches.current_brightness.read().unwrap().unwrap_or(50);

        if let Some(delta_str) = arg.strip_prefix('+') {
            if let Ok(d) = delta_str.parse::<i32>() {
                let target = (current as i32 + d).clamp(0, 100) as u32;
                return vec![SearchResult {
                    id: format!("sb:{}", target),
                    title: format!("Increase brightness to {}% (+{})", target, d),
                    subtitle: format!("Current cached brightness: {}%", current),
                    score: 1000,
                    plugin_id: self.meta().id,
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::SetBrightness(target),
                    context_actions: Vec::new(),
                }];
            }
        }
        if let Some(delta_str) = arg.strip_prefix('-') {
            if let Ok(d) = delta_str.parse::<i32>() {
                let target = (current as i32 - d).clamp(0, 100) as u32;
                return vec![SearchResult {
                    id: format!("sb:{}", target),
                    title: format!("Decrease brightness to {}% (-{})", target, d),
                    subtitle: format!("Current cached brightness: {}%", current),
                    score: 1000,
                    plugin_id: self.meta().id,
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::SetBrightness(target),
                    context_actions: Vec::new(),
                }];
            }
        }
        if let Ok(val) = arg.parse::<u32>() {
            let target = val.min(100);
            return vec![SearchResult {
                id: format!("sb:{}", target),
                title: format!("Set screen brightness to {}%", target),
                subtitle: format!("Current cached brightness: {}%", current),
                score: 1000,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::SetBrightness(target),
                context_actions: Vec::new(),
            }];
        }

        [100u32, 75, 50, 25, 10]
            .into_iter()
            .map(|pct| SearchResult {
                id: format!("sb:preset:{}", pct),
                title: format!("Set brightness to {}%", pct),
                subtitle: format!("Current cached brightness: {}% (or type sb 0..100 / sb +10)", current),
                score: 500 + pct as i64,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::SetBrightness(pct),
                context_actions: Vec::new(),
            })
            .collect()
    }
}
