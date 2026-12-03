use crate::plugin::{
    ContextAction, Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult,
};

pub struct CalculatorPlugin;

pub fn eval_expression(input: &str) -> Option<(String, String)> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }

    if let Some(hex_part) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        if !hex_part.is_empty() && hex_part.chars().all(|c| c.is_ascii_hexdigit()) {
            if let Ok(val) = i64::from_str_radix(hex_part, 16) {
                return Some((
                    val.to_string(),
                    format!("0x{} = {} (bin: 0b{:b})", hex_part.to_uppercase(), val, val),
                ));
            }
        }
    }

    if let Some(bin_part) = s.strip_prefix("0b").or_else(|| s.strip_prefix("0B")) {
        if !bin_part.is_empty() && bin_part.chars().all(|c| c == '0' || c == '1') {
            if let Ok(val) = i64::from_str_radix(bin_part, 2) {
                return Some((
                    val.to_string(),
                    format!("0b{} = {} (hex: 0x{:X})", bin_part, val, val),
                ));
            }
        }
    }

    let has_op = s.contains('+')
        || s.contains('-')
        || s.contains('*')
        || s.contains('/')
        || s.contains('^')
        || s.contains('%')
        || s.contains('(');
    if !has_op {
        return None;
    }

    let val = meval::eval_str(s).ok()?;
    if !val.is_finite() {
        return None;
    }

    let formatted = if (val - val.round()).abs() < 1e-10 && val.abs() < 1e15 {
        format!("{}", val.round() as i64)
    } else {
        let raw = format!("{:.10}", val);
        raw.trim_end_matches('0').trim_end_matches('.').to_string()
    };

    Some((formatted.clone(), format!("= {}  (Enter to copy)", formatted)))
}

impl Plugin for CalculatorPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "CEA0FDFC6D3B4085823D60DC76F28855".to_string(),
            name: "Calculator".to_string(),
            description: "Math expressions, functions (sqrt, sin, cos, log), hex (0x) and binary (0b)".to_string(),
            version: "0.2.0".to_string(),
            keywords: vec!["*".to_string()],
            builtin: true,
            usage_example: "2+2*10 | sqrt(144) | 0xFF | 0b1010".to_string(),
            plugin_dir: None,
        }
    }

    fn is_instant(&self) -> bool {
        true
    }

    fn query(&self, q: &Query, _ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.is_some() {
            return Vec::new();
        }
        let Some((formatted, subtitle)) = eval_expression(&q.search) else {
            return Vec::new();
        };

        vec![SearchResult {
            id: format!("calc:{}", formatted),
            title: formatted.clone(),
            subtitle,
            score: 1200,
            plugin_id: self.meta().id,
            icon_path: None,
            is_folder: false,
            action: ResultAction::CopyText(formatted.clone()),
            context_actions: vec![ContextAction {
                label: "Copy Result".to_string(),
                action: ResultAction::CopyText(formatted),
            }],
        }]
    }
}
