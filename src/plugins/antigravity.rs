use crate::plugin::{
    ContextAction, Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult,
};
use std::path::PathBuf;
use std::thread;
use std::time::Duration;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
    PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    VK_CONTROL, VK_RETURN, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GetForegroundWindow, GetWindowLongW, GetWindowTextLengthW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindow,
    GWL_EXSTYLE, SW_RESTORE, SW_SHOW, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

pub const ANTIGRAVITY_PLUGIN_ID: &str = "a4d9f12c-8b3e-4c7a-9e12-5f6a7b8c9d0e";

pub struct AntigravityPlugin;

pub fn find_antigravity_exe() -> Option<PathBuf> {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let p = PathBuf::from(local)
            .join("Programs")
            .join("antigravity")
            .join("Antigravity.exe");
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn is_antigravity_pid(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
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
            let path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
            return path.ends_with(r"\antigravity.exe");
        }
    }
    false
}

unsafe extern "system" fn find_agy_hwnd_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }
    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    let is_tool = (ex_style & WS_EX_TOOLWINDOW.0) != 0;
    let is_app = (ex_style & WS_EX_APPWINDOW.0) != 0;
    if is_tool && !is_app {
        return BOOL(1);
    }
    if GetWindowTextLengthW(hwnd) <= 0 {
        return BOOL(1);
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if is_antigravity_pid(pid) {
        let slot = &mut *(lparam.0 as *mut Option<HWND>);
        *slot = Some(hwnd);
        return BOOL(0);
    }
    BOOL(1)
}

fn find_antigravity_hwnd() -> Option<HWND> {
    let mut found: Option<HWND> = None;
    unsafe {
        let _ = EnumWindows(
            Some(find_agy_hwnd_cb),
            LPARAM(&mut found as *mut Option<HWND> as isize),
        );
    }
    found
}

fn focus_window_force(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let fg = GetForegroundWindow();
        let fg_tid = if !fg.0.is_null() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let cur_tid = GetCurrentThreadId();
        let attached =
            fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }
    }
}

fn key_input(vk: VIRTUAL_KEY, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: if key_up {
                    KEYEVENTF_KEYUP
                } else {
                    Default::default()
                },
                ..Default::default()
            },
        },
    }
}

pub fn send_prompt_to_antigravity(prompt: &str, submit: bool) -> Result<(), String> {
    // Allow Neolauncher to finish hiding before focusing Antigravity.
    thread::sleep(Duration::from_millis(80));

    let hwnd = if let Some(h) = find_antigravity_hwnd() {
        h
    } else if let Some(exe) = find_antigravity_exe() {
        crate::win_utils::shell_open(&exe.to_string_lossy())?;
        let mut waited = None;
        for _ in 0..30 {
            thread::sleep(Duration::from_millis(200));
            if let Some(h) = find_antigravity_hwnd() {
                waited = Some(h);
                break;
            }
        }
        waited.ok_or_else(|| "Antigravity window did not open in time".to_string())?
    } else {
        return Err("Antigravity window not found".to_string());
    };

    focus_window_force(hwnd);
    thread::sleep(Duration::from_millis(120));

    let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    cb.set_text(prompt.to_string()).map_err(|e| e.to_string())?;
    thread::sleep(Duration::from_millis(40));

    let paste_inputs = [
        key_input(VK_CONTROL, false),
        key_input(VK_V, false),
        key_input(VK_V, true),
        key_input(VK_CONTROL, true),
    ];
    let sent = unsafe {
        SendInput(
            &paste_inputs,
            std::mem::size_of::<INPUT>() as i32,
        )
    };
    if sent != paste_inputs.len() as u32 {
        return Err("SendInput Ctrl+V failed".to_string());
    }

    if submit {
        thread::sleep(Duration::from_millis(70));
        let enter_inputs = [key_input(VK_RETURN, false), key_input(VK_RETURN, true)];
        let sent_enter = unsafe {
            SendInput(
                &enter_inputs,
                std::mem::size_of::<INPUT>() as i32,
            )
        };
        if sent_enter != enter_inputs.len() as u32 {
            return Err("SendInput Enter failed".to_string());
        }
    }

    Ok(())
}

impl Plugin for AntigravityPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: ANTIGRAVITY_PLUGIN_ID.to_string(),
            name: "Antigravity Prompt".to_string(),
            description: "Type or send a prompt directly to Antigravity (agy <prompt> / ag <prompt>)".to_string(),
            version: "0.3.0".to_string(),
            keywords: vec!["agy".to_string(), "ag".to_string()],
            builtin: true,
            usage_example: "agy explain this error | ag refactor main.rs".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, _ctx: &PluginContext) -> Vec<SearchResult> {
        let matched = q
            .keyword
            .as_deref()
            .map(|k| k.eq_ignore_ascii_case("agy") || k.eq_ignore_ascii_case("ag"))
            .unwrap_or(false);
        if !matched {
            return Vec::new();
        }

        let icon_path = find_antigravity_exe().map(|p| p.to_string_lossy().to_string());
        let prompt = q.search.trim();
        if prompt.is_empty() {
            return vec![SearchResult {
                id: "agy:hint".to_string(),
                title: "Send prompt to Antigravity".to_string(),
                subtitle: "Type your prompt after 'agy ' or 'ag ' — Enter to paste & submit".to_string(),
                score: 100,
                plugin_id: ANTIGRAVITY_PLUGIN_ID.to_string(),
                icon_path,
                is_folder: false,
                action: ResultAction::None,
                context_actions: Vec::new(),
            }];
        }

        let prompt_str = prompt.to_string();
        vec![
            SearchResult {
                id: format!("agy:send:{}", prompt_str),
                title: format!("Send to Antigravity: {}", prompt_str),
                subtitle: "Focus Antigravity, paste prompt, and press Enter".to_string(),
                score: 1000,
                plugin_id: ANTIGRAVITY_PLUGIN_ID.to_string(),
                icon_path: icon_path.clone(),
                is_folder: false,
                action: ResultAction::SendToAntigravity {
                    prompt: prompt_str.clone(),
                    submit: true,
                },
                context_actions: vec![
                    ContextAction {
                        label: "Paste Without Submitting".to_string(),
                        action: ResultAction::SendToAntigravity {
                            prompt: prompt_str.clone(),
                            submit: false,
                        },
                    },
                    ContextAction {
                        label: "Copy Prompt".to_string(),
                        action: ResultAction::CopyText(prompt_str.clone()),
                    },
                ],
            },
            SearchResult {
                id: format!("agy:paste:{}", prompt_str),
                title: format!("Paste to Antigravity (no submit): {}", prompt_str),
                subtitle: "Focus Antigravity and paste prompt so you can edit before sending".to_string(),
                score: 900,
                plugin_id: ANTIGRAVITY_PLUGIN_ID.to_string(),
                icon_path,
                is_folder: false,
                action: ResultAction::SendToAntigravity {
                    prompt: prompt_str,
                    submit: false,
                },
                context_actions: Vec::new(),
            },
        ]
    }
}
