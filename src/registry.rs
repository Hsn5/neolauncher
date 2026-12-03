use crate::config::Config;
use crate::fl_compat::invoke_json_rpc;
use crate::plugin::{
    NoSleepCommand, Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult, SysCmd,
};
use crate::plugins::build_all_plugins;
use crate::win_utils::{
    empty_recycle_bin, lock_workstation, open_folder_select, send_media_key, set_brightness,
    set_default_audio_device, set_no_sleep, shell_open, shell_open_exe, CREATE_NO_WINDOW,
};
use base64::Engine;
use std::collections::HashSet;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sysinfo::System;

pub const DEBOUNCE_DELAY: Duration = Duration::from_millis(180);

/// Coalesces rapid input updates and releases only the latest item after `delay` of quiet.
pub struct DebounceCoalescer<T> {
    delay: Duration,
    pending: Option<(T, Instant)>,
}

impl<T> DebounceCoalescer<T> {
    pub fn new(delay: Duration) -> Self {
        Self {
            delay,
            pending: None,
        }
    }

    pub fn push(&mut self, item: T, now: Instant) {
        self.pending = Some((item, now));
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }

    pub fn time_until_ready(&self, now: Instant) -> Option<Duration> {
        let (_, queued_at) = self.pending.as_ref()?;
        let elapsed = now.saturating_duration_since(*queued_at);
        Some(self.delay.saturating_sub(elapsed))
    }

    pub fn take_ready(&mut self, now: Instant) -> Option<T> {
        let ready = self
            .pending
            .as_ref()
            .map(|(_, queued_at)| now.saturating_duration_since(*queued_at) >= self.delay)
            .unwrap_or(false);
        if ready {
            self.pending.take().map(|(item, _)| item)
        } else {
            None
        }
    }
}

pub struct PluginRegistry {
    pub plugins: RwLock<Vec<Arc<dyn Plugin>>>,
    pub all_keywords: RwLock<Vec<String>>,
}

impl PluginRegistry {
    pub fn new(cfg: &Config) -> Self {
        let plugins = build_all_plugins();
        let kws = Self::collect_keywords(&plugins, cfg);
        Self {
            plugins: RwLock::new(plugins),
            all_keywords: RwLock::new(kws),
        }
    }

    fn collect_keywords(plugins: &[Arc<dyn Plugin>], cfg: &Config) -> Vec<String> {
        let mut kw_set = HashSet::new();
        for p in plugins {
            let meta = p.meta();
            for kw in cfg.effective_keywords(&meta.id, &meta.keywords) {
                if kw != "*" {
                    kw_set.insert(kw);
                }
            }
        }
        kw_set.into_iter().collect()
    }

    pub fn reload(&self, cfg: &Config) {
        crate::fl_compat::shutdown_all_plugin_processes();
        let new_plugins = build_all_plugins();
        let new_kws = Self::collect_keywords(&new_plugins, cfg);
        *self.plugins.write().unwrap() = new_plugins;
        *self.all_keywords.write().unwrap() = new_kws;
    }

    pub fn snapshot_keywords(&self) -> Vec<String> {
        self.all_keywords.read().unwrap().clone()
    }

    pub fn snapshot_metas(&self) -> Vec<PluginMeta> {
        self.plugins
            .read()
            .unwrap()
            .iter()
            .map(|p| p.meta())
            .collect()
    }

    fn query_matching_cancellable(
        &self,
        raw: &str,
        ctx: &PluginContext,
        instant_only: bool,
        gen: Option<u64>,
    ) -> Option<Vec<SearchResult>> {
        if let Some(g) = gen {
            if ctx.query_gen.is_stale(g) {
                return None;
            }
        }
        let kws = self.all_keywords.read().unwrap().clone();
        let q = Query::parse(raw, &kws);
        let cfg_snapshot = ctx.config.read().unwrap().clone();
        let plugins = self.plugins.read().unwrap().clone();

        let mut results = Vec::new();
        for plugin in &plugins {
            if let Some(g) = gen {
                if ctx.query_gen.is_stale(g) {
                    return None;
                }
            }
            if instant_only && !plugin.is_instant() {
                continue;
            }
            let meta = plugin.meta();
            if cfg_snapshot.disabled_plugins.contains(&meta.id) {
                continue;
            }
            let effective = cfg_snapshot.effective_keywords(&meta.id, &meta.keywords);
            let matches_kw = match &q.keyword {
                Some(kw) => effective.iter().any(|k| k.eq_ignore_ascii_case(kw)),
                None => effective.iter().any(|k| k == "*"),
            };
            if matches_kw {
                results.extend(plugin.query(&q, ctx));
                if let Some(g) = gen {
                    if ctx.query_gen.is_stale(g) {
                        return None;
                    }
                }
            }
        }
        results.sort_by(|a, b| b.score.cmp(&a.score));
        Some(results)
    }

    pub fn query_instant_cancellable(
        &self,
        raw: &str,
        ctx: &PluginContext,
        gen: u64,
    ) -> Option<Vec<SearchResult>> {
        self.query_matching_cancellable(raw, ctx, true, Some(gen))
    }

    pub fn query_cancellable(
        &self,
        raw: &str,
        ctx: &PluginContext,
        gen: u64,
    ) -> Option<Vec<SearchResult>> {
        self.query_matching_cancellable(raw, ctx, false, Some(gen))
    }

    pub fn query_instant(&self, raw: &str, ctx: &PluginContext) -> Vec<SearchResult> {
        self.query_matching_cancellable(raw, ctx, true, None)
            .unwrap_or_default()
    }

    pub fn query(&self, raw: &str, ctx: &PluginContext) -> Vec<SearchResult> {
        self.query_matching_cancellable(raw, ctx, false, None)
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionOutcome {
    HideWindow(String),
    KeepOpen(String),
    SetQuery(String),
    OpenSettings,
    OpenGuide,
    OpenStore,
    InstallStorePlugin {
        id: String,
        name: String,
        version: String,
        language: String,
        url_download: String,
        website: String,
    },
    UninstallStorePlugin {
        id: String,
        name: String,
        plugin_dir: String,
    },
    ReloadCaches,
    ExitApp,
}

pub fn execute_action(
    action: &ResultAction,
    ctx: &PluginContext,
) -> Result<ExecutionOutcome, String> {
    match action {
        ResultAction::None => Ok(ExecutionOutcome::KeepOpen(String::new())),
        ResultAction::OpenUrl(url) => {
            shell_open(url)?;
            Ok(ExecutionOutcome::HideWindow(format!("Opened {}", url)))
        }
        ResultAction::RunExe {
            path,
            args,
            working_dir,
            admin,
        } => {
            shell_open_exe(path, args, working_dir.as_deref(), *admin)?;
            Ok(ExecutionOutcome::HideWindow(format!("Launched {}", path)))
        }
        ResultAction::RunShell {
            command,
            powershell,
            admin,
            keep_open,
        } => {
            let (exe, args) = if *powershell {
                let full_args = if *keep_open {
                    vec![
                        "-NoExit".to_string(),
                        "-Command".to_string(),
                        command.clone(),
                    ]
                } else {
                    vec!["-Command".to_string(), command.clone()]
                };
                ("powershell.exe".to_string(), full_args)
            } else {
                let flag = if *keep_open { "/K" } else { "/C" };
                ("cmd.exe".to_string(), vec![flag.to_string(), command.clone()])
            };
            shell_open_exe(&exe, &args, None, *admin)?;
            Ok(ExecutionOutcome::HideWindow(format!("Executed: {}", command)))
        }
        ResultAction::OpenFolder(path) => {
            open_folder_select(path)?;
            Ok(ExecutionOutcome::HideWindow(format!("Opened {}", path)))
        }
        ResultAction::CopyText(text) => {
            let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
            cb.set_text(text.clone()).map_err(|e| e.to_string())?;
            Ok(ExecutionOutcome::HideWindow("Copied to clipboard".to_string()))
        }
        ResultAction::KillProcess {
            pid,
            name,
            kill_all,
        } => {
            let mut sys = System::new();
            sys.refresh_processes(sysinfo::ProcessesToUpdate::All);
            let mut count = 0usize;
            for (p_pid, proc_) in sys.processes() {
                let match_proc = if *kill_all {
                    proc_.name().to_string_lossy().eq_ignore_ascii_case(name)
                } else {
                    p_pid.as_u32() == *pid
                };
                if match_proc && proc_.kill() {
                    count += 1;
                }
            }
            Ok(ExecutionOutcome::KeepOpen(format!(
                "Terminated {} instance(s) of {}",
                count, name
            )))
        }
        ResultAction::SetBrightness(pct) => {
            let pct = *pct;
            *ctx.caches.current_brightness.write().unwrap() = Some(pct);
            std::thread::spawn(move || {
                let _ = set_brightness(pct);
            });
            Ok(ExecutionOutcome::HideWindow(format!(
                "Brightness set to {}%",
                pct
            )))
        }
        ResultAction::SwitchAudio(device_id) => {
            let id = device_id.clone();
            let caches = ctx.caches.clone();
            std::thread::spawn(move || {
                let _ = set_default_audio_device(&id);
                let refreshed = crate::win_utils::list_audio_playback_devices();
                *caches.audio_devices.write().unwrap() = refreshed;
            });
            Ok(ExecutionOutcome::HideWindow(
                "Switched default audio device".to_string(),
            ))
        }
        ResultAction::MediaKey(cmd) => {
            send_media_key(cmd)?;
            Ok(ExecutionOutcome::KeepOpen("Media command sent".to_string()))
        }
        ResultAction::NoSleep(cmd) => {
            let keep_disp = ctx.config.read().unwrap().no_sleep_keep_display;
            match cmd {
                NoSleepCommand::EnableIndefinite => {
                    set_no_sleep(true, keep_disp);
                    let mut st = ctx.caches.no_sleep.write().unwrap();
                    st.active = true;
                    st.until_epoch_secs = None;
                    Ok(ExecutionOutcome::HideWindow(
                        "NoSleep enabled (indefinite)".to_string(),
                    ))
                }
                NoSleepCommand::EnableMinutes(mins) => {
                    set_no_sleep(true, keep_disp);
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();
                    let until = now + mins * 60;
                    {
                        let mut st = ctx.caches.no_sleep.write().unwrap();
                        st.active = true;
                        st.until_epoch_secs = Some(until);
                    }
                    let caches = ctx.caches.clone();
                    let mins_val = *mins;
                    ctx.rt.spawn(async move {
                        tokio::time::sleep(Duration::from_secs(mins_val * 60)).await;
                        let should_disable = {
                            let st = caches.no_sleep.read().unwrap();
                            st.active && st.until_epoch_secs == Some(until)
                        };
                        if should_disable {
                            set_no_sleep(false, false);
                            let mut st = caches.no_sleep.write().unwrap();
                            st.active = false;
                            st.until_epoch_secs = None;
                        }
                    });
                    Ok(ExecutionOutcome::HideWindow(format!(
                        "NoSleep enabled for {}m",
                        mins
                    )))
                }
                NoSleepCommand::Disable => {
                    set_no_sleep(false, false);
                    let mut st = ctx.caches.no_sleep.write().unwrap();
                    st.active = false;
                    st.until_epoch_secs = None;
                    Ok(ExecutionOutcome::HideWindow("NoSleep disabled".to_string()))
                }
            }
        }
        ResultAction::TriggerOcr => {
            let cfg = ctx.config.read().unwrap().clone();
            let client = ctx.http.clone();
            let rt = ctx.rt.clone();
            std::thread::spawn(move || {
                let _ = run_ocr_worker(cfg, client, rt);
            });
            Ok(ExecutionOutcome::HideWindow(
                "Snipping Tool opened — capture region to OCR to clipboard".to_string(),
            ))
        }
        ResultAction::TogglePinWindow { hwnd, title, pin } => {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::{
                SetWindowPos, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
            };
            let z = if *pin { HWND_TOPMOST } else { HWND_NOTOPMOST };
            unsafe {
                let _ = SetWindowPos(
                    HWND(*hwnd as *mut _),
                    z,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
            }
            Ok(ExecutionOutcome::HideWindow(if *pin {
                format!("Pinned to top: {}", title)
            } else {
                format!("Unpinned: {}", title)
            }))
        }
        ResultAction::SendToAntigravity { prompt, submit } => {
            crate::plugins::antigravity::send_prompt_to_antigravity(prompt, *submit)?;
            Ok(ExecutionOutcome::HideWindow(if *submit {
                "Sent prompt to Antigravity".to_string()
            } else {
                "Pasted prompt to Antigravity".to_string()
            }))
        }
        ResultAction::PickScreenColor => {
            if let Some((r, g, b)) = crate::plugins::color_picker::pick_screen_color_blocking() {
                let hex = format!("#{:02X}{:02X}{:02X}", r, g, b);
                if let Ok(mut cb) = arboard::Clipboard::new() {
                    let _ = cb.set_text(hex.clone());
                }
                Ok(ExecutionOutcome::HideWindow(format!("Picked {}", hex)))
            } else {
                Ok(ExecutionOutcome::HideWindow("Color pick cancelled".to_string()))
            }
        }
        ResultAction::Uninstall(cmd) => {
            let (exe, args) = parse_uninstall_command(cmd);
            let args_vec = if args.is_empty() {
                Vec::new()
            } else {
                vec![args]
            };
            crate::win_utils::shell_open_exe(&exe, &args_vec, None, false)?;
            Ok(ExecutionOutcome::HideWindow(
                "Launched uninstaller".to_string(),
            ))
        }
        ResultAction::SystemCommand(cmd) => match cmd {
            SysCmd::Shutdown => {
                Command::new("shutdown.exe")
                    .args(["/s", "/t", "0"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
                    .map_err(|e| e.to_string())?;
                Ok(ExecutionOutcome::HideWindow("Shutting down...".to_string()))
            }
            SysCmd::Restart => {
                Command::new("shutdown.exe")
                    .args(["/r", "/t", "0"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
                    .map_err(|e| e.to_string())?;
                Ok(ExecutionOutcome::HideWindow("Restarting...".to_string()))
            }
            SysCmd::Logoff => {
                Command::new("shutdown.exe")
                    .args(["/l"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
                    .map_err(|e| e.to_string())?;
                Ok(ExecutionOutcome::HideWindow("Signing out...".to_string()))
            }
            SysCmd::Lock => {
                lock_workstation()?;
                Ok(ExecutionOutcome::HideWindow("Locked".to_string()))
            }
            SysCmd::Sleep => {
                Command::new("rundll32.exe")
                    .args(["powrprof.dll,SetSuspendState", "0,1,0"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
                    .map_err(|e| e.to_string())?;
                Ok(ExecutionOutcome::HideWindow("Sleeping...".to_string()))
            }
            SysCmd::Hibernate => {
                Command::new("shutdown.exe")
                    .args(["/h"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
                    .map_err(|e| e.to_string())?;
                Ok(ExecutionOutcome::HideWindow("Hibernating...".to_string()))
            }
            SysCmd::EmptyRecycleBin => {
                empty_recycle_bin()?;
                Ok(ExecutionOutcome::HideWindow(
                    "Recycle Bin emptied".to_string(),
                ))
            }
            SysCmd::OpenSettings => Ok(ExecutionOutcome::OpenSettings),
            SysCmd::Reload => Ok(ExecutionOutcome::ReloadCaches),
            SysCmd::Exit => Ok(ExecutionOutcome::ExitApp),
        },
        ResultAction::Autocomplete(text) => Ok(ExecutionOutcome::SetQuery(text.clone())),
        ResultAction::TogglePlugin(id) => {
            let enabled = {
                let mut cfg = ctx.config.write().unwrap();
                let res = cfg.toggle_plugin(id);
                let _ = cfg.save();
                res
            };
            Ok(ExecutionOutcome::KeepOpen(if enabled {
                "Plugin enabled".to_string()
            } else {
                "Plugin disabled".to_string()
            }))
        }
        ResultAction::OpenSettings => Ok(ExecutionOutcome::OpenSettings),
        ResultAction::OpenGuide => Ok(ExecutionOutcome::OpenGuide),
        ResultAction::OpenStore => Ok(ExecutionOutcome::OpenStore),
        ResultAction::InstallStorePlugin {
            id,
            name,
            version,
            language,
            url_download,
            website,
        } => Ok(ExecutionOutcome::InstallStorePlugin {
            id: id.clone(),
            name: name.clone(),
            version: version.clone(),
            language: language.clone(),
            url_download: url_download.clone(),
            website: website.clone(),
        }),
        ResultAction::UninstallStorePlugin {
            id,
            name,
            plugin_dir,
        } => Ok(ExecutionOutcome::UninstallStorePlugin {
            id: id.clone(),
            name: name.clone(),
            plugin_dir: plugin_dir.clone(),
        }),
        ResultAction::JsonRpcAction {
            plugin_dir,
            execute_file,
            language,
            method,
            parameters,
        } => {
            let _ = invoke_json_rpc(
                Path::new(plugin_dir),
                execute_file,
                language,
                method,
                parameters,
            );
            Ok(ExecutionOutcome::HideWindow(
                "Executed plugin action".to_string(),
            ))
        }
    }
}

fn run_ocr_worker(
    cfg: crate::config::Config,
    client: reqwest::Client,
    rt: tokio::runtime::Handle,
) -> Result<(), String> {
    let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    let prev_bytes = cb.get_image().ok().map(|img| img.bytes.into_owned());

    shell_open("ms-screenclip:")?;

    let mut captured: Option<arboard::ImageData<'static>> = None;
    for _ in 0..90 {
        std::thread::sleep(Duration::from_millis(500));
        if let Ok(img) = cb.get_image() {
            let same = prev_bytes
                .as_ref()
                .map(|b| b.as_slice() == img.bytes.as_ref())
                .unwrap_or(false);
            if !same && !img.bytes.is_empty() {
                captured = Some(arboard::ImageData {
                    width: img.width,
                    height: img.height,
                    bytes: std::borrow::Cow::Owned(img.bytes.into_owned()),
                });
                break;
            }
        }
    }

    let img = captured.ok_or_else(|| "No snip captured".to_string())?;
    let rgba =
        image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())
            .ok_or_else(|| "Invalid image buffer".to_string())?;
    let mut png_bytes = Vec::new();
    rgba.write_to(
        &mut std::io::Cursor::new(&mut png_bytes),
        image::ImageFormat::Png,
    )
    .map_err(|e| e.to_string())?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);

    let text = rt.block_on(async move {
        if cfg.ocr_backend == "huggingface" && !cfg.ocr_hf_api_key.is_empty() {
            let body = serde_json::json!({
                "model": "glm-ocr",
                "file": format!("data:image/png;base64,{}", b64)
            });
            let resp = client
                .post("https://router.huggingface.co/zai-org/api/paas/v4/layout_parsing")
                .bearer_auth(&cfg.ocr_hf_api_key)
                .json(&body)
                .timeout(Duration::from_secs(30))
                .send()
                .await
                .map_err(|e| e.to_string())?;
            let v: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
            Ok::<String, String>(
                v.get("md_results")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
            )
        } else {
            let url = format!("{}/api/chat", cfg.ocr_ollama_url.trim_end_matches('/'));
            let body = serde_json::json!({
                "model": "glm-ocr",
                "stream": false,
                "messages": [{
                    "role": "user",
                    "content": "Text Recognition:",
                    "images": [b64]
                }]
            });
            let resp = client
                .post(&url)
                .json(&body)
                .timeout(Duration::from_secs(45))
                .send()
                .await
                .map_err(|e| e.to_string())?;
            let v: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
            Ok::<String, String>(
                v.get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(|c| c.as_str())
                    .unwrap_or("")
                    .to_string(),
            )
        }
    })?;

    if !text.trim().is_empty() {
        let mut cb2 = arboard::Clipboard::new().map_err(|e| e.to_string())?;
        cb2.set_text(text).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn parse_uninstall_command(raw: &str) -> (String, String) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (String::new(), String::new());
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        if let Some(end_quote) = rest.find('"') {
            let exe = rest[..end_quote].trim().to_string();
            let args = rest[end_quote + 1..].trim().to_string();
            return (exe, args);
        }
    }
    if std::path::Path::new(trimmed).is_file() {
        return (trimmed.to_string(), String::new());
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(pos) = lower.find(".exe") {
        let end = pos + 4;
        if end == trimmed.len() || trimmed.as_bytes()[end].is_ascii_whitespace() {
            let exe = trimmed[..end].trim().to_string();
            let args = trimmed[end..].trim().to_string();
            return (exe, args);
        }
    }
    match trimmed.split_once(char::is_whitespace) {
        Some((exe, args)) => (exe.trim().to_string(), args.trim().to_string()),
        None => (trimmed.to_string(), String::new()),
    }
}
