use crate::plugin::{
    Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult,
};

pub struct FlowOcrPlugin;

impl Plugin for FlowOcrPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "e840a588-fc41-4d80-94a0-88739e529172".to_string(),
            name: "FlowOCR".to_string(),
            description: "Capture screen region via Snipping Tool and OCR via Ollama or HuggingFace (ocr)".to_string(),
            version: "1.0.3".to_string(),
            keywords: vec!["ocr".to_string()],
            builtin: false,
            usage_example: "ocr (opens Snipping Tool -> clipboard)".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.as_deref() != Some("ocr") {
            return Vec::new();
        }
        let cfg = ctx.config.read().unwrap();
        vec![SearchResult {
            id: "ocr:capture".to_string(),
            title: "Capture Screen Region & OCR".to_string(),
            subtitle: format!(
                "Backend: {} ({}) — Opens Windows Snip, copies Markdown to clipboard",
                cfg.ocr_backend, cfg.ocr_ollama_url
            ),
            score: 1000,
            plugin_id: self.meta().id,
            icon_path: None,
            is_folder: false,
            action: ResultAction::TriggerOcr,
            context_actions: Vec::new(),
        }]
    }
}
