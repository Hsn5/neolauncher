use crate::plugin::{
    fuzzy_score, ContextAction, Plugin, PluginContext, PluginMeta, Query, ResultAction,
    SearchResult,
};
use std::path::Path;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowLongW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    IsWindowVisible, GWL_EXSTYLE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

pub const PIN_PLUGIN_ID: &str = "9c7e4a2b-1f8d-4e3a-9b6c-2d5f8a1e7c3b";

pub struct PinWindowPlugin;

struct WindowEntry {
    hwnd: isize,
    title: String,
    exe_path: Option<String>,
    exe_name: String,
    pinned: bool,
}

fn get_process_exe_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok && len > 0 {
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        } else {
            None
        }
    }
}

unsafe extern "system" fn enum_windows_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }

    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    let is_tool = (ex_style & WS_EX_TOOLWINDOW.0) != 0;
    let is_app = (ex_style & WS_EX_APPWINDOW.0) != 0;
    if is_tool && !is_app {
        return BOOL(1);
    }

    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return BOOL(1);
    }

    let mut buf = vec![0u16; (len + 1) as usize];
    let copied = GetWindowTextW(hwnd, &mut buf);
    if copied <= 0 {
        return BOOL(1);
    }
    let title = String::from_utf16_lossy(&buf[..copied as usize])
        .trim()
        .to_string();
    if title.is_empty() || title == "Program Manager" || title == "Neolauncher" {
        return BOOL(1);
    }

    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == std::process::id() {
        return BOOL(1);
    }

    let exe_path = get_process_exe_path(pid);
    let exe_name = exe_path
        .as_deref()
        .and_then(|p| Path::new(p).file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("Window")
        .to_string();
    let pinned = (ex_style & WS_EX_TOPMOST.0) != 0;

    let list = &mut *(lparam.0 as *mut Vec<WindowEntry>);
    list.push(WindowEntry {
        hwnd: hwnd.0 as isize,
        title,
        exe_path,
        exe_name,
        pinned,
    });
    BOOL(1)
}

fn list_visible_windows() -> Vec<WindowEntry> {
    let mut list: Vec<WindowEntry> = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(enum_windows_cb),
            LPARAM(&mut list as *mut Vec<WindowEntry> as isize),
        );
    }
    list
}

impl Plugin for PinWindowPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: PIN_PLUGIN_ID.to_string(),
            name: "Pin to Top".to_string(),
            description: "Pin or unpin any window Always on Top (pin <window>)".to_string(),
            version: "0.3.0".to_string(),
            keywords: vec!["pin".to_string()],
            builtin: true,
            usage_example: "pin chrome | pin notepad | pin".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, _ctx: &PluginContext) -> Vec<SearchResult> {
        let matched = q
            .keyword
            .as_deref()
            .map(|k| k.eq_ignore_ascii_case("pin"))
            .unwrap_or(false);
        if !matched {
            return Vec::new();
        }

        let needle = q.search.trim();
        let windows = list_visible_windows();
        let mut results = Vec::new();

        for w in windows {
            let hay = format!("{} {}", w.title, w.exe_name);
            let Some(mut score) = fuzzy_score(needle, &hay) else {
                continue;
            };
            if w.pinned {
                score += 50;
            }
            let target_pin = !w.pinned;
            let title_display = if w.pinned {
                format!("[PINNED] {}", w.title)
            } else {
                w.title.clone()
            };
            let subtitle = if w.pinned {
                format!("{} — Enter to Unpin from Top", w.exe_name)
            } else {
                format!("{} — Enter to Pin to Top", w.exe_name)
            };

            results.push(SearchResult {
                id: format!("pin:{}", w.hwnd),
                title: title_display,
                subtitle,
                score,
                plugin_id: PIN_PLUGIN_ID.to_string(),
                icon_path: w.exe_path,
                is_folder: false,
                action: ResultAction::TogglePinWindow {
                    hwnd: w.hwnd,
                    title: w.title.clone(),
                    pin: target_pin,
                },
                context_actions: vec![ContextAction {
                    label: "Copy Window Title".to_string(),
                    action: ResultAction::CopyText(w.title),
                }],
            });
        }

        results.sort_by(|a, b| b.score.cmp(&a.score));
        results.truncate(12);
        results
    }
}
