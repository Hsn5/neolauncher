use crate::plugin::{
    ContextAction, Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult,
};
use serde::Deserialize;
use std::time::Duration;

pub struct LibreTranslatePlugin;

#[derive(Deserialize)]
struct MyMemoryResp {
    #[serde(rename = "responseData")]
    response_data: MyMemoryData,
}

#[derive(Deserialize)]
struct MyMemoryData {
    #[serde(rename = "translatedText")]
    translated_text: String,
}

#[derive(Deserialize)]
struct LibreResp {
    #[serde(rename = "translatedText")]
    translated_text: String,
}

pub fn parse_translate_query(input: &str) -> (&str, &str, &str) {
    let trimmed = input.trim();
    if let Some((first, rest)) = trimmed.split_once(' ') {
        if let Some((src, dst)) = first.split_once('-') {
            if src.len() == 2
                && dst.len() == 2
                && src.chars().all(|c| c.is_ascii_alphabetic())
                && dst.chars().all(|c| c.is_ascii_alphabetic())
            {
                return (src, dst, rest.trim());
            }
        }
    }
    ("en", "ar", trimmed)
}

impl Plugin for LibreTranslatePlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "81b8c8c8-72ef-427c-a9c1-17cf8f1c766c".to_string(),
            name: "LibreTranslate".to_string(),
            description: "Translate text (tr <text> or tr en-es <text>) with LibreTranslate + MyMemory fallback".to_string(),
            version: "1.0.1".to_string(),
            keywords: vec!["tr".to_string()],
            builtin: false,
            usage_example: "tr hello | tr en-ar good morning".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.as_deref() != Some("tr") {
            return Vec::new();
        }
        let (src, dst, text) = parse_translate_query(&q.search);
        if text.is_empty() {
            return vec![SearchResult {
                id: "tr:help".to_string(),
                title: "Type text to translate (e.g. tr en-ar hello world)".to_string(),
                subtitle: "Default: en -> ar. Enter copies translation.".to_string(),
                score: 100,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::None,
                context_actions: Vec::new(),
            }];
        }

        let libre_url = ctx.config.read().unwrap().libretranslate_url.clone();
        let client = ctx.http.clone();
        let src_s = src.to_string();
        let dst_s = dst.to_string();
        let text_s = text.to_string();

        let translated = ctx.rt.block_on(async move {
            let body = serde_json::json!({
                "q": text_s,
                "source": src_s,
                "target": dst_s,
                "format": "text"
            });
            if let Ok(resp) = client
                .post(&libre_url)
                .json(&body)
                .timeout(Duration::from_secs(3))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(r) = resp.json::<LibreResp>().await {
                        if !r.translated_text.is_empty() {
                            return Some((r.translated_text, "LibreTranslate"));
                        }
                    }
                }
            }

            let mm_url = format!(
                "https://api.mymemory.translated.net/get?q={}&langpair={}|{}",
                urlencoding::encode(&text_s),
                src_s,
                dst_s
            );
            let resp = client
                .get(&mm_url)
                .timeout(Duration::from_secs(4))
                .send()
                .await
                .ok()?;
            let r = resp.json::<MyMemoryResp>().await.ok()?;
            Some((r.response_data.translated_text, "MyMemory"))
        });

        match translated {
            Some((out, provider)) => vec![SearchResult {
                id: format!("tr:{}:{}:{}", src, dst, text),
                title: out.clone(),
                subtitle: format!("[{} -> {} via {}] Enter to copy", src, dst, provider),
                score: 1000,
                plugin_id: self.meta().id,
                icon_path: None,
                is_folder: false,
                action: ResultAction::CopyText(out.clone()),
                context_actions: vec![ContextAction {
                    label: "Copy Translation".to_string(),
                    action: ResultAction::CopyText(out),
                }],
            }],
            None => vec![SearchResult {
                id: "tr:err".to_string(),
                title: "Translation failed".to_string(),
                subtitle: "Check network or LibreTranslate endpoint in Settings".to_string(),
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
