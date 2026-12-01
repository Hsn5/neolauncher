use crate::plugin::{
    ContextAction, Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult,
};

pub struct UrlPlugin;

pub fn detect_url(input: &str) -> Option<String> {
    let s = input.trim();
    if s.is_empty() || s.contains(' ') {
        return None;
    }
    if s.starts_with("http://") || s.starts_with("https://") {
        return Some(s.to_string());
    }
    if s.starts_with("localhost:") || s == "localhost" {
        return Some(format!("http://{}", s));
    }
    if s.contains('.') && !s.starts_with('.') && !s.ends_with('.') && !s.contains('\\') {
        let host = s.split('/').next().unwrap_or("");
        if let Some((_, tld)) = host.rsplit_once('.') {
            if tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphanumeric() || c == ':') {
                return Some(format!("https://{}", s));
            }
        }
    }
    None
}

impl Plugin for UrlPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "0308FD86DE0A4DEE8D62B9B535370992".to_string(),
            name: "URL".to_string(),
            description: "Open typed URLs and domains directly in your default browser".to_string(),
            version: "0.2.0".to_string(),
            keywords: vec!["*".to_string()],
            builtin: true,
            usage_example: "github.com | localhost:3000 | https://example.com".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, _ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.is_some() {
            return Vec::new();
        }
        let Some(url) = detect_url(&q.search) else {
            return Vec::new();
        };
        vec![SearchResult {
            id: format!("url:{}", url),
            title: format!("Open {}", url),
            subtitle: "Open URL in default browser".to_string(),
            score: 900,
            plugin_id: self.meta().id,
            icon_path: None,
            is_folder: false,
            action: ResultAction::OpenUrl(url.clone()),
            context_actions: vec![ContextAction {
                label: "Copy URL".to_string(),
                action: ResultAction::CopyText(url),
            }],
        }]
    }
}
