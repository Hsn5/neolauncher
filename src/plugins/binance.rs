use crate::plugin::{
    ContextAction, Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

pub struct BinancePlugin {
    cache: Arc<RwLock<HashMap<String, (f64, Instant)>>>,
}

impl BinancePlugin {
    pub fn new() -> Self {
        Self {
            cache: Arc::new(RwLock::new(HashMap::new())),
        }
    }
}

#[derive(Deserialize)]
struct TickerPrice {
    price: String,
}

pub fn parse_binance_query(input: &str) -> (f64, String) {
    let parts: Vec<&str> = input.split_whitespace().collect();
    if parts.len() >= 2 {
        if let Ok(qty) = parts[0].parse::<f64>() {
            return (qty, parts[1].to_uppercase());
        }
    }
    (1.0, parts.first().copied().unwrap_or("").to_uppercase())
}

impl Plugin for BinancePlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "9E3D73EA-6618-40B4-AA2A-60F6F60CDD15".to_string(),
            name: "BinancePrice".to_string(),
            description: "Get live cryptocurrency USDT prices from Binance (bn btc | bn 2.5 eth)".to_string(),
            version: "1.0.0".to_string(),
            keywords: vec!["bn".to_string()],
            builtin: false,
            usage_example: "bn btc | bn 2.5 eth".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.as_deref() != Some("bn") {
            return Vec::new();
        }
        let (count, coin) = parse_binance_query(&q.search);
        if coin.len() < 2 {
            return vec![SearchResult {
                id: "bn:prompt".to_string(),
                title: "Type a coin symbol (e.g. bn btc or bn 2.5 eth)".to_string(),
                subtitle: "Fetches live USDT price from Binance API".to_string(),
                score: 100,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::None,
                context_actions: Vec::new(),
            }];
        }

        let symbol = if coin.ends_with("USDT") {
            coin.clone()
        } else {
            format!("{}USDT", coin)
        };

        let cached_price = {
            let map = self.cache.read().unwrap();
            map.get(&symbol).and_then(|(p, t)| {
                if t.elapsed() < Duration::from_secs(15) {
                    Some(*p)
                } else {
                    None
                }
            })
        };

        let price = if let Some(p) = cached_price {
            Some(p)
        } else {
            let url = format!("https://api.binance.com/api/v3/ticker/price?symbol={}", symbol);
            let client = ctx.http.clone();
            let fetched = ctx.rt.block_on(async move {
                let resp = client
                    .get(&url)
                    .timeout(Duration::from_secs(4))
                    .send()
                    .await
                    .ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                let data = resp.json::<TickerPrice>().await.ok()?;
                data.price.parse::<f64>().ok()
            });
            if let Some(p) = fetched {
                self.cache.write().unwrap().insert(symbol.clone(), (p, Instant::now()));
            }
            fetched
        };

        match price {
            Some(unit_price) => {
                let total = unit_price * count;
                let formatted = if total >= 1.0 {
                    format!("{:.2}", total)
                } else {
                    format!("{:.6}", total)
                };
                let trade_url = format!(
                    "https://www.binance.com/en/trade/{}_USDT",
                    symbol.trim_end_matches("USDT")
                );
                vec![SearchResult {
                    id: format!("bn:{}", symbol),
                    title: format!("{} {} = ${} USDT", count, symbol.trim_end_matches("USDT"), formatted),
                    subtitle: format!("1 {} = ${} | Enter to copy price", symbol.trim_end_matches("USDT"), unit_price),
                    score: 1000,
                    plugin_id: self.meta().id,
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::CopyText(formatted),
                    context_actions: vec![ContextAction {
                        label: "Open on Binance".to_string(),
                        action: ResultAction::OpenUrl(trade_url),
                    }],
                }]
            }
            None => vec![SearchResult {
                id: "bn:notfound".to_string(),
                title: format!("Symbol '{}' not found on Binance", symbol),
                subtitle: "Check ticker symbol or network connectivity".to_string(),
                score: 100,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::None,
                context_actions: Vec::new(),
            }],
        }
    }
}
