use crate::plugin::{
    ContextAction, Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult,
};

pub struct MapPastePlugin;

pub fn build_google_maps_url(
    query: &str,
    default_loc: &str,
    append_default: bool,
    utm_app: &str,
) -> String {
    let effective = if append_default && !default_loc.trim().is_empty() {
        format!("{} {}", query.trim(), default_loc.trim())
    } else {
        query.trim().to_string()
    };
    let mut url = format!(
        "https://www.google.com/maps/search/?api=1&query={}",
        urlencoding::encode(&effective)
    );
    if !utm_app.trim().is_empty() {
        url.push_str("&utm_source=");
        url.push_str(&urlencoding::encode(utm_app.trim()));
    }
    url
}

impl Plugin for MapPastePlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "3361362c-97e0-46f3-9461-31d24975f0a9".to_string(),
            name: "MapPaste".to_string(),
            description: "Search Google Maps from typed or clipboard text (mp <location>)".to_string(),
            version: "0.1.4".to_string(),
            keywords: vec!["mp".to_string()],
            builtin: false,
            usage_example: "mp cairo | mp (uses clipboard)".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.as_deref() != Some("mp") {
            return Vec::new();
        }
        let mut search = q.search.trim().to_string();
        if search.is_empty() {
            if let Some(latest) = ctx.caches.clipboard.read().unwrap().first() {
                let first_line = latest.text.lines().next().unwrap_or("").trim();
                if !first_line.is_empty() {
                    search = first_line.chars().take(120).collect();
                }
            }
        }
        if search.is_empty() {
            return vec![SearchResult {
                id: "mp:help".to_string(),
                title: "Paste or type a Google Maps search".to_string(),
                subtitle: "Example: mp coffee near Cairo".to_string(),
                score: 100,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::None,
                context_actions: Vec::new(),
            }];
        }

        let cfg = ctx.config.read().unwrap();
        let url = build_google_maps_url(
            &search,
            &cfg.map_paste_default_location,
            cfg.map_paste_append_default,
            &cfg.map_paste_utm_app,
        );
        vec![SearchResult {
            id: format!("mp:{}", search),
            title: format!("Search Google Maps: {}", search),
            subtitle: url.clone(),
            score: 1000,
            plugin_id: self.meta().id,
            icon_path: None,
            is_folder: false,
            action: ResultAction::OpenUrl(url.clone()),
            context_actions: vec![ContextAction {
                label: "Copy Maps URL".to_string(),
                action: ResultAction::CopyText(url),
            }],
        }]
    }
}
