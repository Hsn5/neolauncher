use crate::plugin::{
    fuzzy_score, ClipboardEntry, Plugin, PluginContext, PluginMeta, Query, ResultAction,
    SearchResult,
};

pub struct ClipboardHistoryPlugin;

impl Plugin for ClipboardHistoryPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "8025ce8b-b1ce-49cd-af48-b343a0df8606".to_string(),
            name: "Clipboard History".to_string(),
            description: "Search and paste recent clipboard text entries (cb <filter>)".to_string(),
            version: "1.1.1".to_string(),
            keywords: vec!["cb".to_string()],
            builtin: false,
            usage_example: "cb | cb password".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.as_deref() != Some("cb") {
            return Vec::new();
        }
        let needle = q.search.trim();
        let history = ctx.caches.clipboard.read().unwrap();
        if history.is_empty() {
            return vec![SearchResult {
                id: "cb:empty".to_string(),
                title: "Clipboard history is empty".to_string(),
                subtitle: "Copy text anywhere and it will appear here".to_string(),
                score: 100,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::None,
                context_actions: Vec::new(),
            }];
        }

        let mut results = Vec::new();
        for (idx, item) in history.iter().enumerate() {
            if let Some(score) = fuzzy_score(needle, &item.text) {
                let single_line = item.text.replace(['\r', '\n'], " ");
                let preview: String = single_line.chars().take(90).collect();
                results.push(SearchResult {
                    id: format!("cb:{}", idx),
                    title: preview,
                    subtitle: format!("Copied at {} ({} chars) — Enter to copy", item.timestamp, item.text.len()),
                    score: if needle.is_empty() { 1000 - idx as i64 } else { score },
                    plugin_id: self.meta().id,
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::CopyText(item.text.clone()),
                    context_actions: Vec::new(),
                });
            }
        }
        results.sort_by(|a, b| b.score.cmp(&a.score));
        results.truncate(12);
        results
    }
}

pub fn record_clipboard_text(caches: &crate::plugin::SharedCaches, text: String) {
    if text.trim().is_empty() {
        return;
    }
    let mut list = caches.clipboard.write().unwrap();
    if list.first().map(|e| e.text == text).unwrap_or(false) {
        return;
    }
    list.retain(|e| e.text != text);
    list.insert(
        0,
        ClipboardEntry {
            text,
            timestamp: chrono::Local::now().format("%H:%M:%S").to_string(),
        },
    );
    list.truncate(100);
}
