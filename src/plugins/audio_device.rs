use crate::plugin::{
    fuzzy_score, Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult,
};

pub struct AudioDevicePlugin;

impl Plugin for AudioDevicePlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "C04175CF5284406DAA9E30A85EC7DA76".to_string(),
            name: "Audio Device Selector".to_string(),
            description: "Switch default Windows audio playback device (ad <name>)".to_string(),
            version: "1.0.3".to_string(),
            keywords: vec!["ad".to_string()],
            builtin: false,
            usage_example: "ad speakers | ad headphones".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.as_deref() != Some("ad") {
            return Vec::new();
        }
        let needle = q.search.trim();
        let devices = ctx.caches.audio_devices.read().unwrap();
        if devices.is_empty() {
            return vec![SearchResult {
                id: "ad:loading".to_string(),
                title: "Refreshing audio playback devices...".to_string(),
                subtitle: "Devices load asynchronously; Enter to open Sound settings".to_string(),
                score: 100,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::OpenUrl("ms-settings:sound".to_string()),
                context_actions: Vec::new(),
            }];
        }

        let mut results = Vec::new();
        for (entry, is_default) in devices.iter() {
            let (name, id) = entry.split_once("||").unwrap_or((entry.as_str(), ""));
            if let Some(score) = fuzzy_score(needle, name) {
                results.push(SearchResult {
                    id: format!("ad:{}", id),
                    title: if *is_default {
                        format!("{} (Active)", name)
                    } else {
                        name.to_string()
                    },
                    subtitle: if *is_default {
                        "Current default playback device".to_string()
                    } else {
                        "Enter to set as default playback device".to_string()
                    },
                    score: if *is_default { score + 50 } else { score },
                    plugin_id: self.meta().id,
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::SwitchAudio(id.to_string()),
                    context_actions: Vec::new(),
                });
            }
        }
        results.sort_by(|a, b| b.score.cmp(&a.score));
        results
    }
}
