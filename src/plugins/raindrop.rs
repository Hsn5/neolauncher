use crate::plugin::{
    ContextAction, Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

pub struct RaindropPlugin {
    cache: Arc<RwLock<HashMap<String, (Vec<RaindropItem>, Instant)>>>,
}

impl RaindropPlugin {
    pub fn new() -> Self {
        Self {
            cache: Arc::new(RwLock::new(HashMap::new())),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
struct RaindropResp {
    items: Vec<RaindropItem>,
}

#[derive(Debug, Clone, Deserialize)]
struct RaindropItem {
    title: String,
    link: String,
    #[serde(default)]
    domain: String,
}

impl Plugin for RaindropPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "B9B8174812E4474D96C148317BE2BFB7".to_string(),
            name: "FlowRaindrop".to_string(),
            description: "Search Raindrop.io bookmarks (rd <query>)".to_string(),
            version: "1.0.0".to_string(),
            keywords: vec!["rd".to_string()],
            builtin: false,
            usage_example: "rd rust | rd design".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.as_deref() != Some("rd") {
            return Vec::new();
        }
        let (token, ttl) = {
            let cfg = ctx.config.read().unwrap();
            (cfg.raindrop_token.clone(), cfg.raindrop_cache_ttl_secs)
        };

        if token.trim().is_empty() {
            return vec![SearchResult {
                id: "rd:notoken".to_string(),
                title: "Raindrop.io API token not configured".to_string(),
                subtitle: "Press Enter to open Settings (Ctrl+I) and paste your Raindrop API token".to_string(),
                score: 1000,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::OpenSettings,
                context_actions: Vec::new(),
            }];
        }

        let needle = q.search.trim();
        if needle.is_empty() {
            return vec![SearchResult {
                id: "rd:prompt".to_string(),
                title: "Type to search Raindrop.io bookmarks...".to_string(),
                subtitle: "Example: rd rust async".to_string(),
                score: 100,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::None,
                context_actions: Vec::new(),
            }];
        }

        let cached = {
            let map = self.cache.read().unwrap();
            map.get(needle).and_then(|(items, ts)| {
                if ts.elapsed() < Duration::from_secs(ttl) {
                    Some(items.clone())
                } else {
                    None
                }
            })
        };

        let items = if let Some(c) = cached {
            c
        } else {
            let url = format!(
                "https://api.raindrop.io/rest/v1/raindrops/0?search={}",
                urlencoding::encode(needle)
            );
            let client = ctx.http.clone();
            let tok = token.clone();
            let fetched = ctx.rt.block_on(async move {
                let resp = client
                    .get(&url)
                    .bearer_auth(tok)
                    .timeout(Duration::from_secs(5))
                    .send()
                    .await
                    .ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                resp.json::<RaindropResp>().await.ok().map(|r| r.items)
            });
            if let Some(ref list) = fetched {
                self.cache
                    .write()
                    .unwrap()
                    .insert(needle.to_string(), (list.clone(), Instant::now()));
            }
            fetched.unwrap_or_default()
        };

        items
            .into_iter()
            .take(10)
            .enumerate()
            .map(|(i, item)| SearchResult {
                id: format!("rd:{}:{}", i, item.link),
                title: item.title,
                subtitle: format!("{} — {}", item.domain, item.link),
                score: 900 - i as i64,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::OpenUrl(item.link.clone()),
                context_actions: vec![ContextAction {
                    label: "Copy URL".to_string(),
                    action: ResultAction::CopyText(item.link),
                }],
            })
            .collect()
    }
}
