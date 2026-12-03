use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::RwLock;
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::UI::Controls::IImageList;
use windows::Win32::UI::Shell::{
    IShellLinkW, SHGetFileInfoW, SHGetImageList, ShellLink, SHFILEINFOW, SHGFI_ICON,
    SHGFI_LARGEICON, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES, SHIL_EXTRALARGE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetIconInfo, PrivateExtractIconsW, HICON, ICONINFO,
};

#[derive(Clone)]
pub struct IconBgra {
    pub width: u32,
    pub height: u32,
    /// Premultiplied BGRA bytes ready for Direct2D `ID2D1Bitmap`
    pub bgra: Vec<u8>,
}

pub struct IconCache {
    map: RwLock<HashMap<String, Option<IconBgra>>>,
}

impl IconCache {
    pub fn new() -> Self {
        Self {
            map: RwLock::new(HashMap::new()),
        }
    }

    pub fn get_or_extract(&self, path: &str, is_folder: bool) -> Option<IconBgra> {
        let key = if is_folder && !Path::new(path).exists() {
            "__folder__".to_string()
        } else {
            path.to_lowercase()
        };

        if let Some(cached) = self.map.read().unwrap().get(&key) {
            return cached.clone();
        }

        let extracted = extract_icon_for_path(path, is_folder);
        self.map.write().unwrap().insert(key, extracted.clone());
        extracted
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn from_wide_buf(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

fn expand_env(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let wide = to_wide(s);
    let mut out = vec![0u16; 520];
    unsafe {
        let len = ExpandEnvironmentStringsW(PCWSTR(wide.as_ptr()), Some(&mut out));
        if len > 0 && (len as usize) <= out.len() {
            return from_wide_buf(&out);
        }
    }
    s.to_string()
}

fn hicon_to_premultiplied_bgra(hicon: HICON) -> Option<IconBgra> {
    if hicon.0.is_null() {
        return None;
    }
    unsafe {
        let mut ii = ICONINFO::default();
        if GetIconInfo(hicon, &mut ii).is_err() {
            return None;
        }

        let hbm = if !ii.hbmColor.is_invalid() {
            ii.hbmColor
        } else {
            ii.hbmMask
        };

        let mut bmp = BITMAP::default();
        if hbm.is_invalid()
            || GetObjectW(
                hbm,
                std::mem::size_of::<BITMAP>() as i32,
                Some(&mut bmp as *mut _ as *mut _),
            ) == 0
        {
            if !ii.hbmColor.is_invalid() {
                let _ = DeleteObject(ii.hbmColor);
            }
            if !ii.hbmMask.is_invalid() {
                let _ = DeleteObject(ii.hbmMask);
            }
            return None;
        }

        let w = bmp.bmWidth.max(1) as usize;
        let h = bmp.bmHeight.abs().max(1) as usize;
        let mut pixels = vec![0u8; w * h * 4];

        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w as i32;
        bmi.bmiHeader.biHeight = -(h as i32); // top-down
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB.0;

        let hdc = CreateCompatibleDC(None);
        let ok = if !hdc.is_invalid() {
            let lines = GetDIBits(
                hdc,
                hbm,
                0,
                h as u32,
                Some(pixels.as_mut_ptr() as *mut _),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            let _ = DeleteDC(hdc);
            lines != 0
        } else {
            false
        };

        if !ii.hbmColor.is_invalid() {
            let _ = DeleteObject(ii.hbmColor);
        }
        if !ii.hbmMask.is_invalid() {
            let _ = DeleteObject(ii.hbmMask);
        }

        if !ok {
            return None;
        }

        // Handle legacy 24-bit icons where alpha is all 0, and premultiply alpha for Direct2D
        let mut any_alpha = false;
        for px in pixels.chunks_exact(4) {
            if px[3] != 0 {
                any_alpha = true;
                break;
            }
        }
        if !any_alpha {
            for px in pixels.chunks_exact_mut(4) {
                if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                    px[3] = 255;
                }
            }
        } else {
            for px in pixels.chunks_exact_mut(4) {
                let a = px[3] as u16;
                if a < 255 {
                    px[0] = ((px[0] as u16 * a) / 255) as u8;
                    px[1] = ((px[1] as u16 * a) / 255) as u8;
                    px[2] = ((px[2] as u16 * a) / 255) as u8;
                }
            }
        }

        Some(IconBgra {
            width: w as u32,
            height: h as u32,
            bgra: pixels,
        })
    }
}

fn extract_private_icon(path: &str, index: i32, size: u32) -> Option<IconBgra> {
    let wide = to_wide(path);
    if wide.len() > 260 {
        return None;
    }
    let mut arr = [0u16; 260];
    arr[..wide.len()].copy_from_slice(&wide);
    unsafe {
        let mut hicons = [HICON::default(); 1];
        let mut ids = [0u32; 1];
        let count = PrivateExtractIconsW(
            &arr,
            index,
            size as i32,
            size as i32,
            Some(&mut hicons),
            Some(ids.as_mut_ptr()),
            0,
        );
        if count > 0 && !hicons[0].0.is_null() {
            let res = hicon_to_premultiplied_bgra(hicons[0]);
            let _ = DestroyIcon(hicons[0]);
            return res;
        }
    }
    None
}

fn extract_shell_extralarge_icon(path: &str, attrs_only: bool, is_folder: bool) -> Option<IconBgra> {
    let wide = to_wide(path);
    unsafe {
        let mut shfi = SHFILEINFOW::default();
        let mut flags = SHGFI_SYSICONINDEX;
        let attrs = if attrs_only {
            flags |= SHGFI_USEFILEATTRIBUTES;
            if is_folder {
                FILE_ATTRIBUTE_DIRECTORY
            } else {
                FILE_ATTRIBUTE_NORMAL
            }
        } else {
            Default::default()
        };

        let rc = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            attrs,
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        );
        if rc != 0 {
            if let Ok(img_list) = SHGetImageList::<IImageList>(SHIL_EXTRALARGE as i32) {
                if let Ok(hicon) = img_list.GetIcon(shfi.iIcon, 1) {
                    if !hicon.0.is_null() {
                        let res = hicon_to_premultiplied_bgra(hicon);
                        let _ = DestroyIcon(hicon);
                        if res.is_some() {
                            return res;
                        }
                    }
                }
            }
        }

        // Fallback to SHGFI_ICON | SHGFI_LARGEICON (32x32)
        let mut shfi2 = SHFILEINFOW::default();
        let mut flags2 = SHGFI_ICON | SHGFI_LARGEICON;
        if attrs_only {
            flags2 |= SHGFI_USEFILEATTRIBUTES;
        }
        let rc2 = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            attrs,
            Some(&mut shfi2),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags2,
        );
        if rc2 != 0 && !shfi2.hIcon.0.is_null() {
            let res = hicon_to_premultiplied_bgra(shfi2.hIcon);
            let _ = DestroyIcon(shfi2.hIcon);
            return res;
        }
    }
    None
}

fn extract_lnk_icon(lnk_path: &str) -> Option<IconBgra> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(shell_link) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) else {
            return extract_shell_extralarge_icon(lnk_path, false, false);
        };
        let Ok(persist) = shell_link.cast::<IPersistFile>() else {
            return extract_shell_extralarge_icon(lnk_path, false, false);
        };
        let wide_lnk = to_wide(lnk_path);
        if persist.Load(PCWSTR(wide_lnk.as_ptr()), STGM_READ).is_err() {
            return extract_shell_extralarge_icon(lnk_path, false, false);
        }

        // 1. Respect custom icon path & icon index defined in shortcut properties
        let mut icon_buf = [0u16; 520];
        let mut icon_idx: i32 = 0;
        if shell_link
            .GetIconLocation(&mut icon_buf, &mut icon_idx)
            .is_ok()
        {
            let icon_path_raw = from_wide_buf(&icon_buf);
            let icon_path = expand_env(icon_path_raw.trim());
            if !icon_path.is_empty() && Path::new(&icon_path).exists() {
                if let Some(bgra) = extract_private_icon(&icon_path, icon_idx, 48) {
                    return Some(bgra);
                }
                if let Some(bgra) = extract_shell_extralarge_icon(&icon_path, false, false) {
                    return Some(bgra);
                }
            }
        }

        // 2. Fallback to shortcut target executable/file icon
        let mut target_buf = [0u16; 520];
        if shell_link
            .GetPath(&mut target_buf, std::ptr::null_mut(), 0)
            .is_ok()
        {
            let target_raw = from_wide_buf(&target_buf);
            let target = expand_env(target_raw.trim());
            if !target.is_empty() && Path::new(&target).exists() {
                if let Some(bgra) = extract_private_icon(&target, 0, 48) {
                    return Some(bgra);
                }
                if let Some(bgra) = extract_shell_extralarge_icon(&target, false, false) {
                    return Some(bgra);
                }
            }
        }
    }

    // 3. Final fallback: shell icon for the .lnk itself
    extract_shell_extralarge_icon(lnk_path, false, false)
}

pub fn extract_icon_for_path(path: &str, is_folder: bool) -> Option<IconBgra> {
    if path.is_empty() || path.starts_with("shell:") {
        return None;
    }
    let lower = path.to_lowercase();
    if lower.ends_with(".lnk") && Path::new(path).exists() {
        return extract_lnk_icon(path);
    }
    if Path::new(path).exists() {
        if lower.ends_with(".exe") || lower.ends_with(".ico") {
            if let Some(bgra) = extract_private_icon(path, 0, 48) {
                return Some(bgra);
            }
        }
        return extract_shell_extralarge_icon(path, false, is_folder);
    }
    extract_shell_extralarge_icon(path, true, is_folder)
}

/// Plugin badge metadata (RGBA/RGB accent + crisp short label) for non-file plugins.
pub fn plugin_badge_style(plugin_id: &str) -> ((u8, u8, u8), &'static str) {
    match plugin_id {
        "791FC278BA414111B8D1886DFE447410" => ((0, 103, 192), "APP"),
        "572be03c74c642baae319fc283e561a8" => ((217, 119, 6), "DIR"),
        "CEA0FDFC6D3B4085823D60DC76F28855" => ((16, 185, 129), "="),
        "565B73353DBF4806919830B9202EE3BF" => ((14, 165, 233), "WEB"),
        "0308FD86DE0A4DEE8D62B9B535370992" => ((37, 99, 235), "URL"),
        "CEA08895D2544B019B2E9C5009600DF4" => ((220, 38, 38), "SYS"),
        "D409510CD0D2481F853690A07E6DC426" => ((30, 41, 59), ">_"),
        "b64d0a79-329a-48b0-b53f-d658318a1bf6" => ((185, 28, 28), "KILL"),
        "0ECADE17459B49F587BF81DC3A125110" => ((234, 88, 12), "BM"),
        "5043CETYU6A748679OPA02D27D99677A" => ((71, 85, 105), "SET"),
        "6A122269676E40EB86EB543B945932B9" => ((124, 58, 237), "?"),
        "9f8f9b14-2518-4907-b211-35ab6290dee7" => ((109, 40, 217), "PM"),
        "C04175CF5284406DAA9E30A85EC7DA76" => ((8, 145, 178), "AUD"),
        "9E3D73EA-6618-40B4-AA2A-60F6F60CDD15" => ((217, 119, 6), "BNB"),
        "8025ce8b-b1ce-49cd-af48-b343a0df8606" => ((79, 70, 229), "CB"),
        "e840a588-fc41-4d80-94a0-88739e529172" => ((219, 39, 119), "OCR"),
        "B9B8174812E4474D96C148317BE2BFB7" => ((2, 132, 199), "RD"),
        "54545DC7B3A542DBB6C7DA50DEAD455B" => ((147, 51, 234), "GM"),
        "81b8c8c8-72ef-427c-a9c1-17cf8f1c766c" => ((13, 148, 136), "TR"),
        "3361362c-97e0-46f3-9461-31d24975f0a9" => ((22, 163, 74), "MAP"),
        "C7529F50-2A71-441D-8200-D5C3BCAADAB2" => ((192, 38, 211), "MC"),
        "9EE99C394F05429991E286E4731BAB81" => ((217, 119, 6), "NS"),
        "eb0c1059-1824-4fa6-b04e-aaeb4303cbe1" => ((202, 138, 4), "SB"),
        "4D5DF575E4964C6AAADCF86134F09CC0" => ((27, 40, 56), "STM"),
        "dd2fd217-e332-4fbd-9012-4940e08d41a7" => ((190, 18, 60), "UNI"),
        "9c7e4a2b-1f8d-4e3a-9b6c-2d5f8a1e7c3b" => ((225, 29, 72), "PIN"),
        "a4d9f12c-8b3e-4c7a-9e12-5f6a7b8c9d0e" => ((99, 102, 241), "AGY"),
        _ => ((71, 85, 105), "PLG"),
    }
}

pub fn _unused_size_marker() -> SIZE {
    SIZE { cx: 48, cy: 48 }
}
