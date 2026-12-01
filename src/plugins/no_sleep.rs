use crate::plugin::{
    NoSleepCommand, Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult,
};

pub struct NoSleepPlugin;

fn parse_duration_minutes(s: &str) -> Option<u64> {
    let s = s.trim().to_lowercase();
    if let Some(m) = s.strip_suffix('m') {
        return m.parse::<u64>().ok();
    }
    if let Some(h) = s.strip_suffix('h') {
        return h.parse::<u64>().ok().map(|v| v * 60);
    }
    s.parse::<u64>().ok()
}

impl Plugin for NoSleepPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "9EE99C394F05429991E286E4731BAB81".to_string(),
            name: "NoSleep".to_string(),
            description: "Keep PC awake indefinitely or for a duration (ns on | ns off | ns 30m | ns 2h)".to_string(),
            version: "1.4.0".to_string(),
            keywords: vec!["ns".to_string()],
            builtin: false,
            usage_example: "ns on | ns off | ns 30m | ns 2h".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.as_deref() != Some("ns") {
            return Vec::new();
        }
        let state = ctx.caches.no_sleep.read().unwrap().clone();
        let arg = q.search.trim().to_lowercase();

        if let Some(mins) = parse_duration_minutes(&arg) {
            if mins > 0 {
                return vec![SearchResult {
                    id: format!("ns:{}m", mins),
                    title: format!("Keep Awake for {} minutes", mins),
                    subtitle: "Prevents system sleep and display off until timer expires".to_string(),
                    score: 1000,
                    plugin_id: self.meta().id,
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::NoSleep(NoSleepCommand::EnableMinutes(mins)),
                    context_actions: Vec::new(),
                }];
            }
        }

        let status_line = if state.active {
            "Currently ACTIVE — PC will stay awake"
        } else {
            "Currently INACTIVE — normal Windows sleep policy"
        };

        let mut results = vec![
            SearchResult {
                id: "ns:on".to_string(),
                title: "Enable NoSleep (Indefinite)".to_string(),
                subtitle: status_line.to_string(),
                score: if state.active { 500 } else { 900 },
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::NoSleep(NoSleepCommand::EnableIndefinite),
                context_actions: Vec::new(),
            },
            SearchResult {
                id: "ns:off".to_string(),
                title: "Disable NoSleep".to_string(),
                subtitle: status_line.to_string(),
                score: if state.active { 900 } else { 400 },
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::NoSleep(NoSleepCommand::Disable),
                context_actions: Vec::new(),
            },
            SearchResult {
                id: "ns:30m".to_string(),
                title: "Keep Awake for 30 minutes".to_string(),
                subtitle: "Auto-disables after 30m".to_string(),
                score: 700,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::NoSleep(NoSleepCommand::EnableMinutes(30)),
                context_actions: Vec::new(),
            },
            SearchResult {
                id: "ns:2h".to_string(),
                title: "Keep Awake for 2 hours".to_string(),
                subtitle: "Auto-disables after 120m".to_string(),
                score: 650,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::NoSleep(NoSleepCommand::EnableMinutes(120)),
                context_actions: Vec::new(),
            },
        ];

        if !arg.is_empty() {
            results.retain(|r| r.title.to_lowercase().contains(&arg) || r.id.contains(&arg));
        }
        results.sort_by(|a, b| b.score.cmp(&a.score));
        results
    }
}
