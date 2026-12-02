use crate::plugin::{Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult};
use crate::win_utils::CREATE_NO_WINDOW;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const PLUGIN_IDLE_TTL: Duration = Duration::from_secs(5 * 60);
const PLUGIN_RPC_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_PLUGIN_CRASHES: u32 = 2;

const PY_STDIO_BRIDGE: &str = r#"
import io, os, runpy, sys
script = sys.argv[1]
script_dir = os.path.dirname(os.path.abspath(script))
if script_dir not in sys.path:
    sys.path.insert(0, script_dir)
real_stdout = sys.stdout
for raw in sys.stdin:
    line = raw.strip()
    if not line:
        continue
    buf = io.StringIO()
    sys.argv = [script, line]
    sys.stdout = buf
    try:
        runpy.run_path(script, run_name="__main__")
    except SystemExit:
        pass
    except Exception:
        buf = io.StringIO('{"result":[]}')
    finally:
        sys.stdout = real_stdout
    out = buf.getvalue().strip().splitlines()
    resp = out[-1] if out else '{"result":[]}'
    real_stdout.write(resp + "\n")
    real_stdout.flush()
"#;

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

struct LiveChild {
    child: Child,
    stdin: ChildStdin,
    line_rx: Receiver<String>,
    last_used: Instant,
}

impl LiveChild {
    fn kill_and_wait(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct PluginSlot {
    live: Option<LiveChild>,
    crash_count: u32,
    disabled: bool,
}

impl PluginSlot {
    fn new() -> Self {
        Self {
            live: None,
            crash_count: 0,
            disabled: false,
        }
    }
}

struct PoolInner {
    slots: Mutex<HashMap<String, Arc<Mutex<PluginSlot>>>>,
    reaper_signal: (Mutex<bool>, Condvar),
    idle_ttl: Duration,
    next_id: AtomicU64,
}

impl PoolInner {
    fn wake_reaper(&self) {
        let (lock, cvar) = &self.reaper_signal;
        *lock.lock().unwrap() = true;
        cvar.notify_all();
    }
}

pub struct PersistentPluginPool {
    inner: Arc<PoolInner>,
}

impl PersistentPluginPool {
    pub fn with_idle_ttl(idle_ttl: Duration) -> Self {
        let inner = Arc::new(PoolInner {
            slots: Mutex::new(HashMap::new()),
            reaper_signal: (Mutex::new(false), Condvar::new()),
            idle_ttl,
            next_id: AtomicU64::new(1),
        });
        let bg = inner.clone();
        std::thread::spawn(move || reaper_loop(bg));
        Self { inner }
    }

    pub fn is_disabled(&self, key: &str) -> bool {
        let slot_arc = {
            let slots = self.inner.slots.lock().unwrap();
            slots.get(key).cloned()
        };
        slot_arc
            .map(|s| s.lock().unwrap().disabled)
            .unwrap_or(false)
    }

    pub fn has_live_process(&self, key: &str) -> bool {
        let slot_arc = {
            let slots = self.inner.slots.lock().unwrap();
            slots.get(key).cloned()
        };
        slot_arc
            .map(|s| s.lock().unwrap().live.is_some())
            .unwrap_or(false)
    }

    pub fn shutdown_all(&self) {
        let all_slots: Vec<Arc<Mutex<PluginSlot>>> = {
            let slots = self.inner.slots.lock().unwrap();
            slots.values().cloned().collect()
        };
        for slot_arc in all_slots {
            let mut slot = slot_arc.lock().unwrap();
            if let Some(mut live) = slot.live.take() {
                live.kill_and_wait();
            }
        }
        self.inner.wake_reaper();
    }

    fn get_or_create_slot(&self, key: &str) -> Arc<Mutex<PluginSlot>> {
        let mut slots = self.inner.slots.lock().unwrap();
        slots
            .entry(key.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(PluginSlot::new())))
            .clone()
    }

    pub fn invoke_command(
        &self,
        key: &str,
        exe: &str,
        args: &[String],
        working_dir: &Path,
        payload: Value,
    ) -> Option<Value> {
        let slot_arc = self.get_or_create_slot(key);
        let mut slot = slot_arc.lock().unwrap();
        if slot.disabled {
            return None;
        }

        let rpc_id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let mut req_obj = match payload {
            Value::Object(m) => m,
            _ => serde_json::Map::new(),
        };
        req_obj
            .entry("jsonrpc".to_string())
            .or_insert_with(|| Value::String("2.0".to_string()));
        req_obj
            .entry("id".to_string())
            .or_insert_with(|| Value::Number(rpc_id.into()));
        let req_line = Value::Object(req_obj).to_string();

        // Try at most twice: initial attempt (reuse or cold-start), plus 1 restart on crash.
        for _attempt in 0..2 {
            if slot.disabled {
                return None;
            }
            if slot.live.is_none() {
                match spawn_persistent_child(exe, args, working_dir) {
                    Some(live) => {
                        slot.live = Some(live);
                        self.inner.wake_reaper();
                    }
                    None => {
                        slot.crash_count += 1;
                        if slot.crash_count >= MAX_PLUGIN_CRASHES {
                            slot.disabled = true;
                            return None;
                        }
                        continue;
                    }
                }
            }

            let resp_opt = if let Some(live) = slot.live.as_mut() {
                live.last_used = Instant::now();
                send_and_recv_line(live, &req_line)
            } else {
                None
            };

            match resp_opt {
                Some(line) => {
                    if let Some(live) = slot.live.as_mut() {
                        live.last_used = Instant::now();
                    }
                    self.inner.wake_reaper();
                    if let Ok(val) = serde_json::from_str::<Value>(line.trim()) {
                        return Some(val);
                    }
                    return None;
                }
                None => {
                    if let Some(mut dead) = slot.live.take() {
                        dead.kill_and_wait();
                    }
                    slot.crash_count += 1;
                    if slot.crash_count >= MAX_PLUGIN_CRASHES {
                        slot.disabled = true;
                        return None;
                    }
                }
            }
        }
        None
    }
}

fn spawn_persistent_child(exe: &str, args: &[String], working_dir: &Path) -> Option<LiveChild> {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .current_dir(working_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd.spawn().ok()?;
    let stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;

    let (line_tx, line_rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut buf = String::new();
        loop {
            buf.clear();
            match reader.read_line(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if line_tx.send(buf.clone()).is_err() {
                        break;
                    }
                }
            }
        }
    });

    Some(LiveChild {
        child,
        stdin,
        line_rx,
        last_used: Instant::now(),
    })
}

fn send_and_recv_line(live: &mut LiveChild, line: &str) -> Option<String> {
    if let Ok(Some(_)) = live.child.try_wait() {
        return None;
    }
    if writeln!(live.stdin, "{}", line).is_err() || live.stdin.flush().is_err() {
        return None;
    }
    let deadline = Instant::now() + PLUGIN_RPC_TIMEOUT;
    loop {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return None;
        }
        match live.line_rx.recv_timeout(rem) {
            Ok(resp) => {
                if !resp.trim().is_empty() {
                    return Some(resp);
                }
            }
            Err(_) => return None,
        }
    }
}

fn reaper_loop(inner: Arc<PoolInner>) {
    loop {
        let now = Instant::now();
        let mut next_wait: Option<Duration> = None;

        let all_slots: Vec<Arc<Mutex<PluginSlot>>> = {
            let slots = inner.slots.lock().unwrap();
            slots.values().cloned().collect()
        };

        for slot_arc in all_slots {
            let mut slot = slot_arc.lock().unwrap();
            let expired = slot
                .live
                .as_ref()
                .map(|l| now.saturating_duration_since(l.last_used) >= inner.idle_ttl)
                .unwrap_or(false);
            if expired {
                if let Some(mut live) = slot.live.take() {
                    live.kill_and_wait();
                }
            } else if let Some(live) = slot.live.as_ref() {
                let rem = inner
                    .idle_ttl
                    .saturating_sub(now.saturating_duration_since(live.last_used));
                next_wait = Some(match next_wait {
                    Some(cur) => cur.min(rem),
                    None => rem,
                });
            }
        }

        let (lock, cvar) = &inner.reaper_signal;
        let mut signaled = lock.lock().unwrap();
        if *signaled {
            *signaled = false;
            continue;
        }
        match next_wait {
            None => {
                // Zero live children -> sleep indefinitely with zero CPU wakeups.
                signaled = cvar.wait(signaled).unwrap();
            }
            Some(wait_dur) => {
                let (guard, _) = cvar.wait_timeout(signaled, wait_dur).unwrap();
                signaled = guard;
            }
        }
        *signaled = false;
    }
}

static GLOBAL_POOL: OnceLock<PersistentPluginPool> = OnceLock::new();

pub fn plugin_pool() -> &'static PersistentPluginPool {
    GLOBAL_POOL.get_or_init(|| PersistentPluginPool::with_idle_ttl(PLUGIN_IDLE_TTL))
}

pub fn shutdown_all_plugin_processes() {
    if let Some(pool) = GLOBAL_POOL.get() {
        pool.shutdown_all();
    }
}

fn resolve_runtime_exe(
    language: &str,
    plugin_dir: &Path,
    execute_file: &str,
) -> (String, Vec<String>) {
    let lang = language.to_lowercase();
    let script_path = plugin_dir.join(execute_file);
    let script_str = script_path.to_string_lossy().to_string();

    if lang.starts_with("python") {
        let mut py_exe = "python.exe".to_string();
        if let Some(base) = directories::BaseDirs::new() {
            let fl_py = base
                .data_dir()
                .join("FlowLauncher")
                .join("Environments")
                .join("Python")
                .join("PythonEmbeddable-v3.11.4")
                .join("python.exe");
            if fl_py.exists() {
                py_exe = fl_py.to_string_lossy().to_string();
            }
        }
        let args = if lang == "python" {
            vec![
                "-u".to_string(),
                "-c".to_string(),
                PY_STDIO_BRIDGE.to_string(),
                script_str,
            ]
        } else {
            vec!["-u".to_string(), script_str]
        };
        return (py_exe, args);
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
    let (exe, args) = resolve_runtime_exe(language, plugin_dir, execute_file);
    let plugin_name = plugin_dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let settings = load_plugin_settings(plugin_name);
    let payload = serde_json::json!({
        "method": method,
        "parameters": parameters,
        "params": parameters,
        "settings": settings
    });
    let key = format!("{}|{}|{}", plugin_dir.display(), execute_file, language);
    plugin_pool().invoke_command(&key, &exe, &args, plugin_dir, payload)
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

    fn query(&self, q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
        let key = format!(
            "{}|{}|{}",
            self.dir.display(),
            self.manifest.execute_file_name,
            self.manifest.language
        );
        if plugin_pool().is_disabled(&key) {
            ctx.config
                .write()
                .unwrap()
                .disabled_plugins
                .insert(self.manifest.id.clone());
            return Vec::new();
        }

        let param = Value::String(q.search.clone());
        let resp_opt = invoke_json_rpc(
            &self.dir,
            &self.manifest.execute_file_name,
            &self.manifest.language,
            "query",
            &[param],
        );

        if plugin_pool().is_disabled(&key) {
            ctx.config
                .write()
                .unwrap()
                .disabled_plugins
                .insert(self.manifest.id.clone());
        }

        let Some(resp) = resp_opt else {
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
                let score = item
                    .get("Score")
                    .and_then(|x| x.as_i64())
                    .unwrap_or(500 - i as i64);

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
