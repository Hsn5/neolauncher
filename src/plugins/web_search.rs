use crate::plugin::{
    ContextAction, Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult,
};

pub struct WebSearchPlugin;

struct SearchEngine {
    keyword: &'static str,
    title: &'static str,
    url_template: &'static str,
}

const ENGINES: &[SearchEngine] = &[
    SearchEngine { keyword: "g", title: "Google", url_template: "https://www.google.com/search?q={q}" },
    SearchEngine { keyword: "sc", title: "Google Scholar", url_template: "https://scholar.google.com/scholar?q={q}" },
    SearchEngine { keyword: "wiki", title: "Wikipedia", url_template: "https://en.wikipedia.org/w/index.php?search={q}" },
    SearchEngine { keyword: "findicon", title: "FindIcons", url_template: "https://findicons.com/search/{q}" },
    SearchEngine { keyword: "facebook", title: "Facebook", url_template: "https://www.facebook.com/search/top/?q={q}" },
    SearchEngine { keyword: "twitter", title: "X / Twitter", url_template: "https://x.com/search?q={q}" },
    SearchEngine { keyword: "maps", title: "Google Maps", url_template: "https://www.google.com/maps/search/?api=1&query={q}" },
    SearchEngine { keyword: "translate", title: "Google Translate", url_template: "https://translate.google.com/?sl=auto&tl=en&text={q}" },
    SearchEngine { keyword: "duckduckgo", title: "DuckDuckGo", url_template: "https://duckduckgo.com/?q={q}" },
    SearchEngine { keyword: "github", title: "GitHub", url_template: "https://github.com/search?q={q}" },
    SearchEngine { keyword: "gist", title: "GitHub Gist", url_template: "https://gist.github.com/search?q={q}" },
    SearchEngine { keyword: "gmail", title: "Gmail", url_template: "https://mail.google.com/mail/u/0/#search/{q}" },
    SearchEngine { keyword: "drive", title: "Google Drive", url_template: "https://drive.google.com/drive/search?q={q}" },
    SearchEngine { keyword: "wolframalpha", title: "WolframAlpha", url_template: "https://www.wolframalpha.com/input/?i={q}" },
    SearchEngine { keyword: "stackoverflow", title: "Stack Overflow", url_template: "https://stackoverflow.com/search?q={q}" },
    SearchEngine { keyword: "lucky", title: "I'm Feeling Lucky", url_template: "https://www.google.com/search?btnI=I&q={q}" },
    SearchEngine { keyword: "image", title: "Google Images", url_template: "https://www.google.com/search?tbm=isch&q={q}" },
    SearchEngine { keyword: "youtube", title: "YouTube", url_template: "https://www.youtube.com/results?search_query={q}" },
    SearchEngine { keyword: "bing", title: "Bing", url_template: "https://www.bing.com/search?q={q}" },
    SearchEngine { keyword: "yahoo", title: "Yahoo", url_template: "https://search.yahoo.com/search?p={q}" },
    SearchEngine { keyword: "bd", title: "Baidu", url_template: "https://www.baidu.com/s?wd={q}" },
];

pub fn build_search_url(template: &str, query: &str) -> String {
    template.replace("{q}", &urlencoding::encode(query))
}

impl Plugin for WebSearchPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "565B73353DBF4806919830B9202EE3BF".to_string(),
            name: "Web Searches".to_string(),
            description: "Search Google, GitHub, YouTube, Wikipedia, StackOverflow, Maps, and 15+ engines".to_string(),
            version: "0.2.0".to_string(),
            keywords: [
                "*", "g", "sc", "wiki", "findicon", "facebook", "twitter", "maps", "translate",
                "duckduckgo", "github", "gist", "gmail", "drive", "wolframalpha", "stackoverflow",
                "lucky", "image", "youtube", "bing", "yahoo", "bd",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            builtin: true,
            usage_example: "g rust | wiki cairo | github tokio | youtube lofi".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, _ctx: &PluginContext) -> Vec<SearchResult> {
        if let Some(kw) = &q.keyword {
            let kw_lower = kw.to_lowercase();
            if let Some(engine) = ENGINES.iter().find(|e| e.keyword == kw_lower) {
                let search = q.search.trim();
                let url = build_search_url(engine.url_template, search);
                let title = if search.is_empty() {
                    format!("Search {}", engine.title)
                } else {
                    format!("Search {} for '{}'", engine.title, search)
                };
                return vec![SearchResult {
                    id: format!("web:{}:{}", engine.keyword, search),
                    title,
                    subtitle: url.clone(),
                    score: 1000,
                    plugin_id: self.meta().id,
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::OpenUrl(url.clone()),
                    context_actions: vec![ContextAction {
                        label: "Copy URL".to_string(),
                        action: ResultAction::CopyText(url),
                    }],
                }];
            }
            return Vec::new();
        }

        let search = q.search.trim();
        if search.is_empty() {
            return Vec::new();
        }
        let url = build_search_url("https://www.google.com/search?q={q}", search);
        vec![SearchResult {
            id: format!("web:fallback:{}", search),
            title: format!("Search Google for '{}'", search),
            subtitle: url.clone(),
            score: 5,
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
