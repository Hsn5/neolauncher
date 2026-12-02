use crate::plugin::QueryGeneration;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GetMessageW,
    GetWindowLongPtrW, PostMessageW, RegisterClassW, SendMessageTimeoutW, SetWindowLongPtrW,
    TranslateMessage, GWLP_USERDATA, HWND_MESSAGE, MSG, SMTO_ABORTIFHUNG, WM_COPYDATA, WM_USER,
    WNDCLASSW,
};

pub const EVERYTHING_IPC_COPYDATA_QUERY2W: usize = 18;
pub const EVERYTHING_IPC_QUERY2_REQUEST_NAME: u32 = 0x00000001;
pub const EVERYTHING_IPC_QUERY2_REQUEST_PATH: u32 = 0x00000002;
pub const EVERYTHING_IPC_QUERY2_REQUEST_SIZE: u32 = 0x00000010;
#[allow(dead_code)]
pub const EVERYTHING_IPC_SORT_NAME_ASCENDING: u32 = 1;
pub const EVERYTHING_IPC_SORT_RUN_COUNT_DESCENDING: u32 = 17;
pub const EVERYTHING_IPC_FOLDER: u32 = 0x00000001;
pub const EVERYTHING_IPC_DRIVE: u32 = 0x00000004;

const EVERYTHING_IPC_GET_MAJOR_VERSION: usize = 0;
const EVERYTHING_IPC_GET_MINOR_VERSION: usize = 1;
const EVERYTHING_IPC_GET_REVISION: usize = 2;
const EVERYTHING_IPC_GET_BUILD_NUMBER: usize = 3;
const REPLY_MSG_ID: u32 = 0x4E45; // 'NE'

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EverythingStatus {
    Connected { version: String, instance: String },
    NotRunning { exe_path: String },
    NotInstalled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EverythingItem {
    pub name: String,
    pub path: String,
    pub full_path: String,
    pub is_folder: bool,
    pub size: Option<u64>,
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn find_everything_exe() -> Option<String> {
    let candidates = [
        r"C:\Program Files\Everything\Everything.exe",
        r"C:\Program Files\Everything 1.5a\Everything.exe",
        r"C:\Program Files (x86)\Everything\Everything.exe",
    ];
    for c in candidates {
        if std::path::Path::new(c).exists() {
            return Some(c.to_string());
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let p = PathBuf::from(local).join("Everything").join("Everything.exe");
        if p.exists() {
            return Some(p.to_string_lossy().to_string());
        }
    }
    None
}

fn find_everything_ipc_hwnd() -> Option<(HWND, &'static str)> {
    unsafe {
        for (cls, label) in [
            ("EVERYTHING_TASKBAR_NOTIFICATION", "Everything 1.4"),
            ("EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)", "Everything 1.5a"),
        ] {
            let w = to_wide(cls);
            if let Ok(hwnd) = FindWindowW(PCWSTR(w.as_ptr()), PCWSTR::null()) {
                if !hwnd.0.is_null() {
                    return Some((hwnd, label));
                }
            }
        }
    }
    None
}

fn query_ipc_version(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut major = 0usize;
        let mut minor = 0usize;
        let mut rev = 0usize;
        let mut build = 0usize;
        let r1 = SendMessageTimeoutW(
            hwnd,
            WM_USER,
            WPARAM(EVERYTHING_IPC_GET_MAJOR_VERSION),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            250,
            Some(&mut major),
        );
        if r1.0 == 0 {
            return None;
        }
        let _ = SendMessageTimeoutW(
            hwnd,
            WM_USER,
            WPARAM(EVERYTHING_IPC_GET_MINOR_VERSION),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            250,
            Some(&mut minor),
        );
        let _ = SendMessageTimeoutW(
            hwnd,
            WM_USER,
            WPARAM(EVERYTHING_IPC_GET_REVISION),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            250,
            Some(&mut rev),
        );
        let _ = SendMessageTimeoutW(
            hwnd,
            WM_USER,
            WPARAM(EVERYTHING_IPC_GET_BUILD_NUMBER),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            250,
            Some(&mut build),
        );
        Some(format!("{}.{}.{}.{}", major, minor, rev, build))
    }
}

pub fn get_everything_status() -> EverythingStatus {
    if let Some((hwnd, instance)) = find_everything_ipc_hwnd() {
        let version = query_ipc_version(hwnd).unwrap_or_else(|| "1.x".to_string());
        EverythingStatus::Connected {
            version,
            instance: instance.to_string(),
        }
    } else if let Some(exe_path) = find_everything_exe() {
        EverythingStatus::NotRunning { exe_path }
    } else {
        EverythingStatus::NotInstalled
    }
}

/// Encode an `EVERYTHING_IPC_QUERY2W` payload buffer.
pub fn encode_query2(reply_hwnd: u32, search: &str, max_results: u32, sort_type: u32) -> Vec<u8> {
    let request_flags = EVERYTHING_IPC_QUERY2_REQUEST_NAME
        | EVERYTHING_IPC_QUERY2_REQUEST_PATH
        | EVERYTHING_IPC_QUERY2_REQUEST_SIZE;
    let wide = to_wide(search);
    let mut buf = Vec::with_capacity(28 + wide.len() * 2);
    buf.extend_from_slice(&reply_hwnd.to_le_bytes());
    buf.extend_from_slice(&REPLY_MSG_ID.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // search_flags
    buf.extend_from_slice(&0u32.to_le_bytes()); // offset
    buf.extend_from_slice(&max_results.to_le_bytes());
    buf.extend_from_slice(&request_flags.to_le_bytes());
    buf.extend_from_slice(&sort_type.to_le_bytes());
    for u in wide {
        buf.extend_from_slice(&u.to_le_bytes());
    }
    buf
}

fn read_u32_le(data: &[u8], off: usize) -> Option<u32> {
    let bytes: [u8; 4] = data.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn read_u64_le(data: &[u8], off: usize) -> Option<u64> {
    let bytes: [u8; 8] = data.get(off..off + 8)?.try_into().ok()?;
    Some(u64::from_le_bytes(bytes))
}

fn read_ipc_wstring(data: &[u8], off: usize) -> Option<(String, usize)> {
    let len_chars = read_u32_le(data, off)? as usize;
    let str_start = off + 4;
    let byte_len = len_chars.checked_mul(2)?;
    let slice = data.get(str_start..str_start + byte_len)?;
    let u16s: Vec<u16> = slice
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let s = String::from_utf16_lossy(&u16s);
    // Advance past len (4) + chars (len*2) + null terminator (2)
    let next_off = str_start + byte_len + 2;
    Some((s, next_off))
}

/// Parse an `EVERYTHING_IPC_LIST2` buffer returned via `WM_COPYDATA`.
pub fn parse_list2(data: &[u8]) -> Vec<EverythingItem> {
    if data.len() < 12 {
        return Vec::new();
    }
    let _totitems = read_u32_le(data, 0).unwrap_or(0);
    let numitems = read_u32_le(data, 4).unwrap_or(0) as usize;
    let mut items = Vec::with_capacity(numitems.min(200));

    for i in 0..numitems {
        let item_off = 12 + i * 8;
        let Some(flags) = read_u32_le(data, item_off) else {
            break;
        };
        let Some(data_off) = read_u32_le(data, item_off + 4) else {
            break;
        };
        let mut cursor = data_off as usize;
        let Some((name, next1)) = read_ipc_wstring(data, cursor) else {
            continue;
        };
        cursor = next1;
        let Some((path, next2)) = read_ipc_wstring(data, cursor) else {
            continue;
        };
        cursor = next2;
        let size = read_u64_le(data, cursor).and_then(|v| if v == u64::MAX { None } else { Some(v) });

        let is_folder = (flags & (EVERYTHING_IPC_FOLDER | EVERYTHING_IPC_DRIVE)) != 0;
        let full_path = if path.is_empty() {
            name.clone()
        } else if path.ends_with('\\') {
            format!("{}{}", path, name)
        } else {
            format!("{}\\{}", path, name)
        };

        items.push(EverythingItem {
            name,
            path,
            full_path,
            is_folder,
            size,
        });
    }
    items
}

struct IpcRequest {
    query: String,
    max_results: u32,
    cancel: Option<(QueryGeneration, u64)>,
    reply_tx: Sender<Result<Vec<EverythingItem>, EverythingStatus>>,
}

#[derive(Clone)]
pub struct EverythingClient {
    tx: Sender<IpcRequest>,
}

struct ReplyBox {
    items: Option<Vec<EverythingItem>>,
}

unsafe extern "system" fn reply_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_COPYDATA {
        let cds = &*(lparam.0 as *const COPYDATASTRUCT);
        if cds.dwData == REPLY_MSG_ID as usize && !cds.lpData.is_null() && cds.cbData > 0 {
            let slice = std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
            let parsed = parse_list2(slice);
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ReplyBox;
            if !ptr.is_null() {
                (*ptr).items = Some(parsed);
            }
            return LRESULT(1);
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

impl EverythingClient {
    pub fn start() -> Self {
        let (tx, rx) = mpsc::channel::<IpcRequest>();
        std::thread::spawn(move || unsafe {
            let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
            let cls_name = to_wide("NeolauncherEverythingReply");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(reply_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(cls_name.as_ptr()),
                ..Default::default()
            };
            RegisterClassW(&wc);

            let Ok(reply_hwnd) = CreateWindowExW(
                Default::default(),
                PCWSTR(cls_name.as_ptr()),
                PCWSTR::null(),
                Default::default(),
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                None,
                hinst,
                None,
            ) else {
                return;
            };

            let mut reply_box = Box::new(ReplyBox { items: None });
            SetWindowLongPtrW(
                reply_hwnd,
                GWLP_USERDATA,
                &mut *reply_box as *mut ReplyBox as isize,
            );

            while let Ok(mut req) = rx.recv() {
                // Coalesce rapid typing bursts
                while let Ok(newer) = rx.try_recv() {
                    req = newer;
                }
                let Some((ev_hwnd, _)) = find_everything_ipc_hwnd() else {
                    let _ = req.reply_tx.send(Err(get_everything_status()));
                    continue;
                };

                reply_box.items = None;
                let mut payload = encode_query2(
                    reply_hwnd.0 as u32,
                    &req.query,
                    req.max_results,
                    EVERYTHING_IPC_SORT_RUN_COUNT_DESCENDING,
                );
                let cds = COPYDATASTRUCT {
                    dwData: EVERYTHING_IPC_COPYDATA_QUERY2W,
                    cbData: payload.len() as u32,
                    lpData: payload.as_mut_ptr() as *mut _,
                };
                let mut send_res = 0usize;
                let sent = SendMessageTimeoutW(
                    ev_hwnd,
                    WM_COPYDATA,
                    WPARAM(reply_hwnd.0 as usize),
                    LPARAM(&cds as *const COPYDATASTRUCT as isize),
                    SMTO_ABORTIFHUNG,
                    1200,
                    Some(&mut send_res),
                );
                if sent.0 == 0 {
                    let _ = req.reply_tx.send(Err(get_everything_status()));
                    continue;
                }

                // Pump message queue briefly if Everything replied asynchronously
                let mut msg = MSG::default();
                let deadline = std::time::Instant::now() + Duration::from_millis(800);
                while reply_box.items.is_none() && std::time::Instant::now() < deadline {
                    if let Some((ref gen_ctl, gen_id)) = req.cancel {
                        if gen_ctl.is_stale(gen_id) {
                            break;
                        }
                    }
                    let _ = PostMessageW(reply_hwnd, WM_USER + 99, WPARAM(0), LPARAM(0));
                    if GetMessageW(&mut msg, reply_hwnd, 0, 0).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    if msg.message == WM_USER + 99 && reply_box.items.is_none() {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }

                let out = reply_box.items.take().unwrap_or_default();
                let _ = req.reply_tx.send(Ok(out));
            }
        });

        Self { tx }
    }

    pub fn search(
        &self,
        query: &str,
        max_results: u32,
        timeout: Duration,
    ) -> Result<Vec<EverythingItem>, EverythingStatus> {
        self.search_cancellable(query, max_results, timeout, None)
    }

    pub fn search_cancellable(
        &self,
        query: &str,
        max_results: u32,
        timeout: Duration,
        cancel: Option<(QueryGeneration, u64)>,
    ) -> Result<Vec<EverythingItem>, EverythingStatus> {
        if let Some((ref gen_ctl, gen_id)) = cancel {
            if gen_ctl.is_stale(gen_id) {
                return Ok(Vec::new());
            }
        }
        let (reply_tx, reply_rx) = mpsc::channel();
        if self
            .tx
            .send(IpcRequest {
                query: query.to_string(),
                max_results,
                cancel,
                reply_tx,
            })
            .is_err()
        {
            return Err(get_everything_status());
        }
        reply_rx
            .recv_timeout(timeout)
            .unwrap_or_else(|_| Err(get_everything_status()))
    }
}
