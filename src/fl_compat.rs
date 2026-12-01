use crate::plugin::{Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult};
use crate::win_utils::CREATE_NO_WINDOW;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

#[derive(Debug, Clone, Deserialize)]
pub struct FlowManifest {
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(rename = "ActionKeyword", default)]
    pub action_keyword: String,
    #[serde(rename = "ActionKeywords", default)]
    pub action_keywords: Vec<String>,
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Description", default)]
    pub description: String,
    #[serde(rename = "Version", default)]
    pub version: String,
    #[serde(rename = "Language", default)]
    pub language: String,
    #[serde(rename = "ExecuteFileName", default)]
    pub execute_file_name: String,
    #[serde(rename = "IcoPath", default)]
    pub ico_path: String,
}

pub struct FlowCompatPlugin {
    pub manifest: FlowManifest,
    pub dir: PathBuf,
    pub keywords: Vec<String>,
}

fn resolve_runtime_exe(language: &str, plugin_dir: &Path, execute_file: &str) -> (String, Vec<String>) {
    let lang = language.to_lowercase();
    let script_path = plugin_dir.join(execute_file);
    let script_str = script_path.to_string_lossy().to_string();

    if lang.starts_with("python") {
        if let Some(base) = directories::BaseDirs::new() {
            let fl_py = base
                .data_dir()
                .join("FlowLauncher")
                .join("Environments")
                .join("Python")
                .join("PythonEmbeddable-v3.11.4")
                .join("python.exe");
            if fl_py.exists() {
                return (fl_py.to_string_lossy().to_string(), vec![script_str]);
            }
        }
        return ("python.exe".to_string(), vec![script_str]);
    }
    if lang == "javascript" || lang == "javascript_v2" || lang == "typescript" {
        if let Some(base) = directories::BaseDirs::new() {
            let fl_node = base
                .data_dir()
                .join("FlowLauncher")
                .join("Environments")
                .join("Node.js")
                .join("Node-v16.18.0")
                .join("node-v16.18.0-win-x64")
                .join("node.exe");
            if fl_node.exists() {
                return (fl_node.to_string_lossy().to_string(), vec![script_str]);
            }
        }
        return ("node.exe".to_string(), vec![script_str]);
    }
    (script_str, Vec::new())
}

fn load_plugin_settings(plugin_name: &str) -> Value {
    if let Some(base) = directories::BaseDirs::new() {
        for root_name in ["Neolauncher", "FlowLauncher"] {
            let p = base
                .data_dir()
                .join(root_name)
                .join("Settings")
                .join("Plugins")
                .join(plugin_name)
                .join("Settings.json");
            if let Ok(raw) = fs::read_to_string(&p) {
                if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                    return v;
                }
            }
        }
    }
    serde_json::json!({})
}

pub fn invoke_json_rpc(
    plugin_dir: &Path,
    execute_file: &str,
    language: &str,
    method: &str,
    parameters: &[Value],
) -> Option<Value> {
    let (exe, mut args) = resolve_runtime_exe(language, plugin_dir, execute_file);
    let plugin_name = plugin_dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let settings = load_plugin_settings(plugin_name);
    let payload = serde_json::json!({
        "method": method,
        "parameters": parameters,
        "settings": settings
    })
    .to_string();
    args.push(payload);

    let out = Command::new(&exe)
        .args(&args)
        .current_dir(plugin_dir)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str::<Value>(stdout.trim()).ok()
}

impl Plugin for FlowCompatPlugin {
    fn meta(&self) -> PluginMeta {
        let ex_kw = self.keywords.first().map(String::as_str).unwrap_or("*");
        let usage = if ex_kw == "*" {
            "Type directly to query".to_string()
        } else {
            format!("{} <query>", ex_kw)
        };
        PluginMeta {
            id: self.manifest.id.clone(),
            name: self.manifest.name.clone(),
            description: self.manifest.description.clone(),
            version: self.manifest.version.clone(),
            keywords: self.keywords.clone(),
            builtin: false,
            usage_example: usage,
            plugin_dir: Some(self.dir.to_string_lossy().to_string()),
        }
    }

    fn query(&self, q: &Query, _ctx: &PluginContext) -> Vec<SearchResult> {
        let param = Value::String(q.search.clone());
        let Some(resp) = invoke_json_rpc(
            &self.dir,
            &self.manifest.execute_file_name,
            &self.manifest.language,
            "query",
            &[param],
        ) else {
            return Vec::new();
        };

        let Some(arr) = resp.get("result").and_then(|r| r.as_array()) else {
            return Vec::new();
        };

        arr.iter()
            .enumerate()
            .filter_map(|(i, item)| {
                let title = item.get("Title").and_then(|x| x.as_str())?.to_string();
                let subtitle = item
                    .get("SubTitle")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                let icon_rel = item
                    .get("IcoPath")
                    .and_then(|x| x.as_str())
                    .unwrap_or(&self.manifest.ico_path);
                let icon_path = if icon_rel.is_empty() {
                    None
                } else {
                    let p = self.dir.join(icon_rel);
                    if p.exists() {
                        Some(p.to_string_lossy().to_string())
                    } else {
                        None
                    }
                };
                let score = item.get("Score").and_then(|x| x.as_i64()).unwrap_or(500 - i as i64);

                let action = if let Some(jra) = item.get("JsonRPCAction") {
                    let method = jra
                        .get("method")
                        .and_then(|m| m.as_str())
                        .unwrap_or("")
                        .to_string();
                    let params = jra
                        .get("parameters")
                        .and_then(|p| p.as_array())
                        .cloned()
                        .unwrap_or_default();
                    if method.is_empty() {
                        ResultAction::None
                    } else {
                        ResultAction::JsonRpcAction {
                            plugin_dir: self.dir.to_string_lossy().to_string(),
                            execute_file: self.manifest.execute_file_name.clone(),
                            language: self.manifest.language.clone(),
                            method,
                            parameters: params,
                        }
                    }
                } else {
                    ResultAction::None
                };

                Some(SearchResult {
                    id: format!("fl:{}:{}", self.manifest.id, i),
                    title,
                    subtitle,
                    score,
                    plugin_id: self.manifest.id.clone(),
                    icon_path,
                    is_folder: false,
                    action,
                    context_actions: Vec::new(),
                })
            })
            .collect()
    }
}

/// Discovers any extra Flow Launcher JSON-RPC (Python/Node/Executable) plugins not already handled natively.
pub fn discover_external_flow_plugins(native_ids: &HashSet<String>) -> Vec<Arc<dyn Plugin>> {
    let mut plugins: Vec<Arc<dyn Plugin>> = Vec::new();
    let mut seen = native_ids.clone();

    let mut search_dirs = Vec::new();
    if let Some(base) = directories::BaseDirs::new() {
        search_dirs.push(base.data_dir().join("Neolauncher").join("Plugins"));
        search_dirs.push(base.data_dir().join("FlowLauncher").join("Plugins"));
    }

    for root in search_dirs {
        if !root.is_dir() {
            continue;
        }
        let Ok(rd) = fs::read_dir(&root) else {
            continue;
        };
        for entry in rd.filter_map(|e| e.ok()) {
            let dir = entry.path();
            let manifest_path = dir.join("plugin.json");
            if !manifest_path.is_file() {
                continue;
            }
            let Ok(raw) = fs::read_to_string(&manifest_path) else {
                continue;
            };
            let Ok(manifest) = serde_json::from_str::<FlowManifest>(&raw) else {
                continue;
            };
            if seen.contains(&manifest.id) {
                continue;
            }
            let lang = manifest.language.to_lowercase();
            // Only load JSON-RPC script/executable plugins (Python, Node, Executable); C# DLLs are natively ported
            if !matches!(
                lang.as_str(),
                "python" | "python_v2" | "javascript" | "javascript_v2" | "typescript" | "executable"
            ) {
                continue;
            }
            let mut keywords = manifest.action_keywords.clone();
            if keywords.is_empty() && !manifest.action_keyword.is_empty() {
                keywords.push(manifest.action_keyword.clone());
            }
            if keywords.is_empty() {
                keywords.push("*".to_string());
            }
            seen.insert(manifest.id.clone());
            plugins.push(Arc::new(FlowCompatPlugin {
                manifest,
                dir,
                keywords,
            }));
        }
    }
    plugins
}
