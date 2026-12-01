use crate::plugin::{
    fuzzy_score, MediaCommand, Plugin, PluginContext, PluginMeta, Query, ResultAction,
    SearchResult,
};

pub struct MediaControlPlugin;

struct MediaAction {
    name: &'static str,
    subtitle: &'static str,
    cmd: MediaCommand,
}

const ACTIONS: &[MediaAction] = &[
    MediaAction { name: "Play / Pause", subtitle: "Toggle media playback", cmd: MediaCommand::PlayPause },
    MediaAction { name: "Next Track", subtitle: "Skip to next media track", cmd: MediaCommand::Next },
    MediaAction { name: "Previous Track", subtitle: "Go to previous media track", cmd: MediaCommand::Previous },
    MediaAction { name: "Stop", subtitle: "Stop media playback", cmd: MediaCommand::Stop },
    MediaAction { name: "Mute / Unmute", subtitle: "Toggle system audio mute", cmd: MediaCommand::Mute },
    MediaAction { name: "Volume Up", subtitle: "Increase system volume", cmd: MediaCommand::VolumeUp },
    MediaAction { name: "Volume Down", subtitle: "Decrease system volume", cmd: MediaCommand::VolumeDown },
];

impl Plugin for MediaControlPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "C7529F50-2A71-441D-8200-D5C3BCAADAB2".to_string(),
            name: "MediaControl".to_string(),
            description: "Control media playback and system volume (mc)".to_string(),
            version: "1.0.2".to_string(),
            keywords: vec!["mc".to_string()],
            builtin: false,
            usage_example: "mc play | mc next | mc mute".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, _ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.as_deref() != Some("mc") {
            return Vec::new();
        }
        let needle = q.search.trim();
        let mut results = Vec::new();
        for a in ACTIONS {
            if let Some(score) = fuzzy_score(needle, a.name) {
                results.push(SearchResult {
                    id: format!("mc:{}", a.name),
                    title: a.name.to_string(),
                    subtitle: a.subtitle.to_string(),
                    score,
                    plugin_id: self.meta().id,
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::MediaKey(a.cmd.clone()),
                    context_actions: Vec::new(),
                });
            }
        }
        results.sort_by(|a, b| b.score.cmp(&a.score));
        results
    }
}
