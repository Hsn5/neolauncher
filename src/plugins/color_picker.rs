use crate::plugin::{
    ContextAction, Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult,
};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    GetSystemMetrics, LoadCursorW, PostQuitMessage, RegisterClassW, SetLayeredWindowAttributes,
    TranslateMessage, IDC_CROSS, LWA_ALPHA, MSG, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WM_KEYDOWN, WM_LBUTTONDOWN, WM_RBUTTONDOWN,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

pub const COLOR_PICKER_PLUGIN_ID: &str = "7f3c91a2-4e8b-4d1a-a6c5-9e2f1b8d3c4a";

pub struct ColorPickerPlugin;

pub fn parse_color(input: &str) -> Option<(u8, u8, u8)> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }

    // #RRGGBB, #RGB, or RRGGBB
    let hex_str = s.strip_prefix('#').unwrap_or(s);
    if hex_str.len() == 6 && hex_str.chars().all(|c| c.is_ascii_hexdigit()) {
        let r = u8::from_str_radix(&hex_str[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex_str[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex_str[4..6], 16).ok()?;
        return Some((r, g, b));
    }
    if s.starts_with('#') && hex_str.len() == 3 && hex_str.chars().all(|c| c.is_ascii_hexdigit()) {
        let r = u8::from_str_radix(&hex_str[0..1], 16).ok()? * 17;
        let g = u8::from_str_radix(&hex_str[1..2], 16).ok()? * 17;
        let b = u8::from_str_radix(&hex_str[2..3], 16).ok()? * 17;
        return Some((r, g, b));
    }

    let lower = s.to_lowercase();
    // rgb(r, g, b) or r, g, b
    if let Some(inner) = lower
        .strip_prefix("rgb(")
        .and_then(|x| x.strip_suffix(')'))
        .or(if s.contains(',') && !lower.starts_with("hsl") {
            Some(lower.as_str())
        } else {
            None
        })
    {
        let parts: Vec<&str> = inner.split(',').map(|p| p.trim()).collect();
        if parts.len() == 3 {
            let r = parts[0].parse::<u8>().ok()?;
            let g = parts[1].parse::<u8>().ok()?;
            let b = parts[2].parse::<u8>().ok()?;
            return Some((r, g, b));
        }
    }

    // hsl(h, s%, l%)
    if let Some(inner) = lower.strip_prefix("hsl(").and_then(|x| x.strip_suffix(')')) {
        let parts: Vec<&str> = inner.split(',').map(|p| p.trim()).collect();
        if parts.len() == 3 {
            let h = parts[0].trim_end_matches("deg").parse::<f32>().ok()?;
            let s_pct = parts[1].trim_end_matches('%').parse::<f32>().ok()? / 100.0;
            let l_pct = parts[2].trim_end_matches('%').parse::<f32>().ok()? / 100.0;
            return Some(hsl_to_rgb(h, s_pct.clamp(0.0, 1.0), l_pct.clamp(0.0, 1.0)));
        }
    }

    None
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (u8, u8, u8) {
    let h = ((h % 360.0) + 360.0) % 360.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r1, g1, b1) = match h as u32 {
        0..=59 => (c, x, 0.0),
        60..=119 => (x, c, 0.0),
        120..=179 => (0.0, c, x),
        180..=239 => (0.0, x, c),
        240..=299 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

pub fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (u16, u8, u8) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let d = max - min;
    let l = (max + min) / 2.0;
    let s = if d == 0.0 {
        0.0
    } else {
        d / (1.0 - (2.0 * l - 1.0).abs())
    };
    let h = if d == 0.0 {
        0.0
    } else if max == rf {
        60.0 * (((gf - bf) / d) % 6.0)
    } else if max == gf {
        60.0 * (((bf - rf) / d) + 2.0)
    } else {
        60.0 * (((rf - gf) / d) + 4.0)
    };
    let h_deg = ((h + 360.0) % 360.0).round() as u16 % 360;
    (
        h_deg,
        (s * 100.0).round().clamp(0.0, 100.0) as u8,
        (l * 100.0).round().clamp(0.0, 100.0) as u8,
    )
}

pub fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (u16, u8, u8) {
    let (h, _, _) = rgb_to_hsl(r, g, b);
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let d = max - min;
    let s = if max == 0.0 { 0.0 } else { d / max };
    (
        h,
        (s * 100.0).round().clamp(0.0, 100.0) as u8,
        (max * 100.0).round().clamp(0.0, 100.0) as u8,
    )
}

static PICK_DONE: AtomicBool = AtomicBool::new(false);
static PICKED_COLORREF: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn picker_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_LBUTTONDOWN => {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = DestroyWindow(hwnd);
            let hdc = GetDC(None);
            let cref = GetPixel(hdc, pt.x, pt.y);
            let _ = ReleaseDC(None, hdc);
            PICKED_COLORREF.store(cref.0, Ordering::SeqCst);
            PICK_DONE.store(true, Ordering::SeqCst);
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            let _ = DestroyWindow(hwnd);
            PICK_DONE.store(false, Ordering::SeqCst);
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 == 0x1B {
                let _ = DestroyWindow(hwnd);
                PICK_DONE.store(false, Ordering::SeqCst);
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub fn pick_screen_color_blocking() -> Option<(u8, u8, u8)> {
    std::thread::sleep(std::time::Duration::from_millis(90));
    PICK_DONE.store(false, Ordering::SeqCst);
    PICKED_COLORREF.store(0, Ordering::SeqCst);

    unsafe {
        let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        let cls_name: Vec<u16> = "NeolauncherColorPickerOverlay\0".encode_utf16().collect();
        let cursor = LoadCursorW(None, IDC_CROSS).ok();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(picker_wnd_proc),
            hInstance: hinst.into(),
            hCursor: cursor.unwrap_or_default(),
            lpszClassName: PCWSTR(cls_name.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1920);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1080);

        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            PCWSTR(cls_name.as_ptr()),
            PCWSTR::null(),
            WS_POPUP | WS_VISIBLE,
            vx,
            vy,
            vw,
            vh,
            None,
            None,
            hinst,
            None,
        ) else {
            return None;
        };

        // Nearly invisible overlay (alpha=1) that still captures clicks & shows crosshair cursor
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if PICK_DONE.load(Ordering::SeqCst) {
            let cref = PICKED_COLORREF.load(Ordering::SeqCst);
            let r = (cref & 0xFF) as u8;
            let g = ((cref >> 8) & 0xFF) as u8;
            let b = ((cref >> 16) & 0xFF) as u8;
            Some((r, g, b))
        } else {
            None
        }
    }
}

impl Plugin for ColorPickerPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: COLOR_PICKER_PLUGIN_ID.to_string(),
            name: "Colour Picker".to_string(),
            description: "Pick screen pixel color & convert HEX / RGB / HSL / HSV (color / cp)".to_string(),
            version: "0.3.0".to_string(),
            keywords: vec!["color".to_string(), "cp".to_string()],
            builtin: true,
            usage_example: "color | cp | color #3b82f6 | cp rgb(59,130,246)".to_string(),
            plugin_dir: None,
        }
    }

    fn is_instant(&self) -> bool {
        true
    }

    fn query(&self, q: &Query, _ctx: &PluginContext) -> Vec<SearchResult> {
        let matched = q
            .keyword
            .as_deref()
            .map(|k| k.eq_ignore_ascii_case("color") || k.eq_ignore_ascii_case("cp"))
            .unwrap_or(false);
        if !matched {
            return Vec::new();
        }

        let needle = q.search.trim();
        if let Some((r, g, b)) = parse_color(needle) {
            let hex = format!("#{:02X}{:02X}{:02X}", r, g, b);
            let rgb = format!("rgb({}, {}, {})", r, g, b);
            let (hh, hs, hl) = rgb_to_hsl(r, g, b);
            let hsl = format!("hsl({}, {}%, {}%)", hh, hs, hl);
            let (vh, vs, vv) = rgb_to_hsv(r, g, b);
            let hsv = format!("hsv({}, {}%, {}%)", vh, vs, vv);
            let swatch = Some(format!("swatch:{}", hex));

            return vec![
                SearchResult {
                    id: format!("color:hex:{}", hex),
                    title: hex.clone(),
                    subtitle: "HEX — Enter to copy".to_string(),
                    score: 1200,
                    plugin_id: COLOR_PICKER_PLUGIN_ID.to_string(),
                    icon_path: swatch.clone(),
                    is_folder: false,
                    action: ResultAction::CopyText(hex.clone()),
                    context_actions: vec![ContextAction {
                        label: "Copy Lowercase HEX".to_string(),
                        action: ResultAction::CopyText(hex.to_lowercase()),
                    }],
                },
                SearchResult {
                    id: format!("color:rgb:{}", hex),
                    title: rgb.clone(),
                    subtitle: "RGB — Enter to copy".to_string(),
                    score: 1100,
                    plugin_id: COLOR_PICKER_PLUGIN_ID.to_string(),
                    icon_path: swatch.clone(),
                    is_folder: false,
                    action: ResultAction::CopyText(rgb),
                    context_actions: Vec::new(),
                },
                SearchResult {
                    id: format!("color:hsl:{}", hex),
                    title: hsl.clone(),
                    subtitle: "HSL — Enter to copy".to_string(),
                    score: 1000,
                    plugin_id: COLOR_PICKER_PLUGIN_ID.to_string(),
                    icon_path: swatch.clone(),
                    is_folder: false,
                    action: ResultAction::CopyText(hsl),
                    context_actions: Vec::new(),
                },
                SearchResult {
                    id: format!("color:hsv:{}", hex),
                    title: hsv.clone(),
                    subtitle: "HSV — Enter to copy".to_string(),
                    score: 900,
                    plugin_id: COLOR_PICKER_PLUGIN_ID.to_string(),
                    icon_path: swatch,
                    is_folder: false,
                    action: ResultAction::CopyText(hsv),
                    context_actions: Vec::new(),
                },
                SearchResult {
                    id: "color:pick:screen".to_string(),
                    title: "Pick Another Color from Screen".to_string(),
                    subtitle: "Click anywhere to sample pixel color (Right-click or Esc to cancel)".to_string(),
                    score: 800,
                    plugin_id: COLOR_PICKER_PLUGIN_ID.to_string(),
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::PickScreenColor,
                    context_actions: Vec::new(),
                },
            ];
        }

        vec![SearchResult {
            id: "color:pick:screen".to_string(),
            title: "Pick Color from Screen".to_string(),
            subtitle: "Click anywhere to sample pixel HEX & copy (or type #RRGGBB / rgb(r,g,b))".to_string(),
            score: 1200,
            plugin_id: COLOR_PICKER_PLUGIN_ID.to_string(),
            icon_path: None,
            is_folder: false,
            action: ResultAction::PickScreenColor,
            context_actions: Vec::new(),
        }]
    }
}
