use crate::plugin::{
    fuzzy_score, BookmarkEntry, ContextAction, Plugin, PluginContext, PluginMeta, Query,
    ResultAction, SearchResult,
};
use serde_json::Value;
use std::fs;
use std::path::Path;

pub struct BookmarksPlugin;

pub fn parse_chromium_bookmarks_json(raw: &str, browser: &str) -> Vec<BookmarkEntry> {
    let mut out = Vec::new();
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return out;
    };
    fn walk(node: &Value, browser: &str, out: &mut Vec<BookmarkEntry>) {
        if let Some(obj) = node.as_object() {
            if obj.get("type").and_then(|t| t.as_str()) == Some("url") {
                let title = obj.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
                let url = obj.get("url").and_then(|u| u.as_str()).unwrap_or("").to_string();
                if !url.is_empty() {
                    out.push(BookmarkEntry {
                        title: if title.is_empty() { url.clone() } else { title },
                        url,
                        browser: browser.to_string(),
                    });
                }
            }
            if let Some(children) = obj.get("children").and_then(|c| c.as_array()) {
                for ch in children {
                    walk(ch, browser, out);
                }
            }
        }
    }
    if let Some(roots) = v.get("roots").and_then(|r| r.as_object()) {
        for (_, root_node) in roots {
            walk(root_node, browser, &mut out);
        }
    }
    out
}

impl BookmarksPlugin {
    pub fn scan_bookmarks() -> Vec<BookmarkEntry> {
        let mut all = Vec::new();
        let Ok(local_app_data) = std::env::var("LOCALAPPDATA") else {
            return all;
        };
        let candidates = [
            ("Chrome", format!(r"{}\Google\Chrome\User Data\Default\Bookmarks", local_app_data)),
            ("Edge", format!(r"{}\Microsoft\Edge\User Data\Default\Bookmarks", local_app_data)),
            ("Brave", format!(r"{}\BraveSoftware\Brave-Browser\User Data\Default\Bookmarks", local_app_data)),
        ];
        for (browser, path) in candidates {
            if Path::new(&path).exists() {
                if let Ok(raw) = fs::read_to_string(&path) {
                    all.extend(parse_chromium_bookmarks_json(&raw, browser));
                }
            }
        }
        all
    }
}

impl Plugin for BookmarksPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "0ECADE17459B49F587BF81DC3A125110".to_string(),
            name: "Browser Bookmarks".to_string(),
            description: "Search Chrome, Edge, and Brave bookmarks (b <query>)".to_string(),
            version: "0.2.0".to_string(),
            keywords: vec!["b".to_string()],
            builtin: true,
            usage_example: "b github | b docs".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.as_deref() != Some("b") {
            return Vec::new();
        }
        let needle = q.search.trim();
        let bookmarks = ctx.caches.bookmarks.read().unwrap();
        let mut results = Vec::new();
        for bm in bookmarks.iter() {
            let s_title = fuzzy_score(needle, &bm.title);
            let s_url = fuzzy_score(needle, &bm.url).map(|s| s / 2);
            if let Some(score) = s_title.max(s_url) {
                results.push(SearchResult {
                    id: format!("bm:{}:{}", bm.browser, bm.url),
                    title: bm.title.clone(),
                    subtitle: format!("[{}] {}", bm.browser, bm.url),
                    score,
                    plugin_id: self.meta().id,
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::OpenUrl(bm.url.clone()),
                    context_actions: vec![ContextAction {
                        label: "Copy URL".to_string(),
                        action: ResultAction::CopyText(bm.url.clone()),
                    }],
                });
            }
        }
        results.sort_by(|a, b| b.score.cmp(&a.score));
        results.truncate(10);
        results
    }
}
