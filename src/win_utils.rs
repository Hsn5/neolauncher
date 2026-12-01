use crate::plugin::MediaCommand;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::process::Command;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
    EXECUTION_STATE,
};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_MEDIA_NEXT_TRACK,
    VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_MEDIA_STOP, VK_VOLUME_DOWN, VK_VOLUME_MUTE,
    VK_VOLUME_UP,
};
use windows::Win32::UI::Shell::{
    SHEmptyRecycleBinW, ShellExecuteW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId,
    IsWindowVisible, SetForegroundWindow, SetWindowPos, ShowWindow, HWND_TOPMOST, SWP_NOSIZE,
    SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, SW_SHOWNORMAL,
};

pub const CREATE_NO_WINDOW: u32 = 0x08000000;

pub fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn apply_win11_acrylic_frame(hwnd: HWND, dark: bool) {
    unsafe {
        // Extend glass into entire client area so DWM Acrylic renders behind Direct2D premultiplied alpha
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);

        let dark_val: i32 = if dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const _ as *const _,
            std::mem::size_of::<i32>() as u32,
        );

        let corner = DWMWCP_ROUND.0;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            std::mem::size_of::<i32>() as u32,
        );

        // DWMWA_SYSTEMBACKDROP_TYPE (38): 3 = Acrylic (DWMSBT_TRANSIENTWINDOW)
        let backdrop: i32 = 3;
        let _ = DwmSetWindowAttribute(
            hwnd,
            windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(38),
            &backdrop as *const _ as *const _,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

pub fn get_cursor_monitor_center(width: i32, _height: i32) -> (i32, i32) {
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_ok() {
            let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            if !hmon.is_invalid() {
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    let rc = mi.rcWork;
                    let mw = rc.right - rc.left;
                    let mh = rc.bottom - rc.top;
                    let x = rc.left + (mw - width) / 2;
                    let y = rc.top + (mh as f32 * 0.30) as i32;
                    return (x, y);
                }
            }
        }
    }
    (400, 280)
}

pub fn is_window_visible_native(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd).as_bool() }
}

pub fn hide_window_native(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

pub fn show_and_focus_window_native(hwnd: HWND, width_px: i32) {
    let (x, y) = get_cursor_monitor_center(width_px, 360);
    unsafe {
        let fg = GetForegroundWindow();
        let fg_tid = if !fg.0.is_null() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let cur_tid = GetCurrentThreadId();
        let attached =
            fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool();

        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);

        if attached {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }
    }
}

pub fn shell_open(target: &str) -> Result<(), String> {
    let op = to_wide("open");
    let file = to_wide(target);
    let rc = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(op.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (rc.0 as isize) <= 32 {
        Err(format!("ShellExecuteW failed ({}) for {}", rc.0 as isize, target))
    } else {
        Ok(())
    }
}

pub fn shell_open_exe(
    path: &str,
    args: &[String],
    working_dir: Option<&str>,
    admin: bool,
) -> Result<(), String> {
    let op = to_wide(if admin { "runas" } else { "open" });
    let file = to_wide(path);
    let args_joined = args.join(" ");
    let params = to_wide(&args_joined);
    let dir = working_dir.map(to_wide);

    let rc = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(op.as_ptr()),
            PCWSTR(file.as_ptr()),
            if args.is_empty() {
                PCWSTR::null()
            } else {
                PCWSTR(params.as_ptr())
            },
            dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
            SW_SHOWNORMAL,
        )
    };
    if (rc.0 as isize) <= 32 {
        Err(format!("Failed to launch {} ({})", path, rc.0 as isize))
    } else {
        Ok(())
    }
}

pub fn open_folder_select(path: &str) -> Result<(), String> {
    let p = std::path::Path::new(path);
    if p.is_file() {
        Command::new("explorer.exe")
            .arg(format!("/select,{}", path))
            .spawn()
            .map_err(|e| e.to_string())?;
    } else {
        shell_open(path)?;
    }
    Ok(())
}

pub fn send_media_key(cmd: &MediaCommand) -> Result<(), String> {
    let vk = match cmd {
        MediaCommand::PlayPause => VK_MEDIA_PLAY_PAUSE,
        MediaCommand::Next => VK_MEDIA_NEXT_TRACK,
        MediaCommand::Previous => VK_MEDIA_PREV_TRACK,
        MediaCommand::Stop => VK_MEDIA_STOP,
        MediaCommand::Mute => VK_VOLUME_MUTE,
        MediaCommand::VolumeUp => VK_VOLUME_UP,
        MediaCommand::VolumeDown => VK_VOLUME_DOWN,
    };

    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                },
            },
        },
    ];

    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent == 2 {
        Ok(())
    } else {
        Err("SendInput failed".to_string())
    }
}

pub fn set_no_sleep(active: bool, keep_display: bool) -> bool {
    let flags = if active {
        if keep_display {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
        } else {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED
        }
    } else {
        ES_CONTINUOUS
    };
    unsafe { SetThreadExecutionState(flags) != EXECUTION_STATE(0) }
}

pub fn lock_workstation() -> Result<(), String> {
    unsafe { LockWorkStation().map_err(|e| e.to_string()) }
}

pub fn empty_recycle_bin() -> Result<(), String> {
    let _ = unsafe {
        SHEmptyRecycleBinW(
            None,
            PCWSTR::null(),
            SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
        )
    };
    Ok(())
}

pub fn get_clipboard_sequence_number() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

pub fn run_hidden_powershell(script: &str) -> Result<String, String> {
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn get_brightness() -> Option<u32> {
    let out = run_hidden_powershell(
        "(Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightness -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty CurrentBrightness)",
    )
    .ok()?;
    out.trim().parse::<u32>().ok()
}

pub fn set_brightness(percent: u32) -> Result<String, String> {
    let pct = percent.min(100);
    let script = format!(
        "$m = Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods -ErrorAction SilentlyContinue; if ($m) {{ $m | Invoke-CimMethod -MethodName WmiSetBrightness -Arguments @{{ Timeout = 1; Brightness = {} }} | Out-Null; 'OK' }} else {{ throw 'No WMI brightness monitor found' }}",
        pct
    );
    run_hidden_powershell(&script).map(|_| format!("Brightness set to {}%", pct))
}

pub fn list_audio_playback_devices() -> Vec<(String, bool)> {
    let script = r#"
$code = @'
using System;
using System.Runtime.InteropServices;
using System.Collections.Generic;
public class AudioEnum {
    [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class MMDeviceEnumerator {}
    [Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDeviceEnumerator {
        int EnumAudioEndpoints(int dataFlow, int stateMask, out IMMDeviceCollection devices);
        int GetDefaultAudioEndpoint(int dataFlow, int role, out IMMDevice device);
    }
    [Guid("0BD7A1BE-7A1A-44DB-8397-CC5392387B5E"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDeviceCollection {
        int GetCount(out uint count);
        int Item(uint index, out IMMDevice device);
    }
    [Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDevice {
        int Activate(ref Guid iid, int clsCtx, IntPtr activationParams, [MarshalAs(UnmanagedType.IUnknown)] out object iface);
        int OpenPropertyStore(int stgmAccess, out IPropertyStore properties);
        int GetId([MarshalAs(UnmanagedType.LPWStr)] out string id);
    }
    [Guid("886d8eeb-8cf2-4446-8d02-cdba1dbdcf99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPropertyStore {
        int GetCount(out uint count);
        int GetAt(uint prop, out PropertyKey key);
        int GetValue(ref PropertyKey key, out PropVariant value);
    }
    [StructLayout(LayoutKind.Sequential)] struct PropertyKey { public Guid fmtid; public uint pid; }
    [StructLayout(LayoutKind.Sequential)] struct PropVariant { public ushort vt; public ushort r1, r2, r3; public IntPtr p; public IntPtr p2; }
    public static string[] List() {
        var en = (IMMDeviceEnumerator)new MMDeviceEnumerator();
        IMMDevice defDev; en.GetDefaultAudioEndpoint(0, 0, out defDev);
        string defId = ""; if (defDev != null) defDev.GetId(out defId);
        IMMDeviceCollection col; en.EnumAudioEndpoints(0, 1, out col);
        uint count; col.GetCount(out count);
        var res = new List<string>();
        var pk = new PropertyKey { fmtid = new Guid("a45c254e-df1c-4efd-8020-67d146a850e0"), pid = 14 };
        for (uint i = 0; i < count; i++) {
            IMMDevice d; col.Item(i, out d);
            string id; d.GetId(out id);
            IPropertyStore ps; d.OpenPropertyStore(0, out ps);
            PropVariant pv; ps.GetValue(ref pk, out pv);
            string name = Marshal.PtrToStringUni(pv.p) ?? id;
            res.Add((id == defId ? "1|" : "0|") + id + "|" + name);
        }
        return res.ToArray();
    }
}
'@
Add-Type -TypeDefinition $code -ErrorAction SilentlyContinue
[AudioEnum]::List()
"#;
    let Ok(out) = run_hidden_powershell(script) else {
        return Vec::new();
    };
    out.lines()
        .filter_map(|line| {
            let parts: Vec<&str> = line.splitn(3, '|').collect();
            if parts.len() == 3 {
                let is_def = parts[0] == "1";
                Some((format!("{}||{}", parts[2], parts[1]), is_def))
            } else {
                None
            }
        })
        .collect()
}

pub fn set_default_audio_device(device_id: &str) -> Result<String, String> {
    let script = format!(
        r#"
$code = @'
using System;
using System.Runtime.InteropServices;
public class PolicyCfg {{
    [ComImport, Guid("870AF99C-171D-4F9E-AF0D-E63DF40C2BC9")] class CPolicyConfigClient {{}}
    [Guid("F8679F50-850A-41CF-9C72-430F290290C8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPolicyConfig {{
        int GetMixFormat(string a, IntPtr b);
        int GetDeviceFormat(string a, int b, IntPtr c);
        int ResetDeviceFormat(string a);
        int SetDeviceFormat(string a, IntPtr b, IntPtr c);
        int GetProcessingPeriod(string a, int b, IntPtr c, IntPtr d);
        int SetProcessingPeriod(string a, IntPtr b);
        int GetShareMode(string a, IntPtr b);
        int SetShareMode(string a, IntPtr b);
        int GetPropertyValue(string a, int b, IntPtr c, IntPtr d);
        int SetPropertyValue(string a, int b, IntPtr c, IntPtr d);
        int SetDefaultEndpoint([MarshalAs(UnmanagedType.LPWStr)] string wszDeviceId, int eRole);
    }}
    public static void Set(string id) {{
        var p = (IPolicyConfig)new CPolicyConfigClient();
        p.SetDefaultEndpoint(id, 0);
        p.SetDefaultEndpoint(id, 1);
        p.SetDefaultEndpoint(id, 2);
    }}
}}
'@
Add-Type -TypeDefinition $code
[PolicyCfg]::Set("{}")
"#,
        device_id.replace('"', "")
    );
    run_hidden_powershell(&script).map(|_| "Default audio device switched".to_string())
}
