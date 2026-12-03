use crate::config::{push_history, Config, ThemeMode};
use crate::everything::{find_everything_exe, get_everything_status, EverythingStatus};
use crate::plugin::{fuzzy_score, PluginContext, Query, ResultAction, SearchResult};
use crate::registry::{
    execute_action, DebounceCoalescer, ExecutionOutcome, PluginRegistry, DEBOUNCE_DELAY,
};
use crate::store::{
    fetch_store_manifest, install_store_plugin, is_store_language_compatible,
    uninstall_store_plugin, StorePlugin,
};
use crate::win_utils::{
    apply_win11_acrylic_frame, get_cursor_monitor_center, hide_window_native,
    is_window_visible_native, shell_open, shell_open_exe, show_and_focus_window_native, to_wide,
};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_END_CLOSED, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Brush, ID2D1Factory, ID2D1HwndRenderTarget,
    ID2D1StrokeStyle, D2D1_BITMAP_PROPERTIES, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, EndPaint, InvalidateRect,
    CLEARTYPE_QUALITY, DEFAULT_CHARSET, DEFAULT_PITCH, FF_DONTCARE, HBRUSH, HDC, HFONT,
    PAINTSTRUCT, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::DataExchange::{AddClipboardFormatListener, RemoveClipboardFormatListener};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    BeginBufferedPaint, BufferedPaintInit, BufferedPaintSetAlpha, EndBufferedPaint,
    BPBF_TOPDOWNDIB,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW,
    GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, KillTimer, MoveWindow,
    PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW, SetTimer, SetWindowLongPtrW,
    SetWindowPos, SetWindowTextW, TranslateMessage, CREATESTRUCTW, CW_USEDEFAULT, EN_CHANGE,
    ES_AUTOHSCROLL, GWLP_USERDATA, HMENU, HWND_TOPMOST, MSG, SWP_NOMOVE, SWP_NOZORDER,
    WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_CLIPBOARDUPDATE, WM_COMMAND, WM_CREATE,
    WM_CTLCOLOREDIT, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCHITTEST, WM_PAINT, WM_SETFONT, WM_SIZE, WM_TIMER, WM_USER, WNDCLASSW,
    WS_CHILD, WS_CLIPCHILDREN, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

pub const WM_NEO_WAKE: u32 = WM_USER + 201;
pub const WM_NEO_RESULTS: u32 = WM_USER + 202;
pub const WM_NEO_TRAY: u32 = WM_USER + 203;
pub const WM_NEO_STATUS: u32 = WM_USER + 204;
pub const WM_NEO_COLOR_PICKED: u32 = WM_USER + 205;
const TIMER_ANIM_ID: usize = 1;
const EDIT_ID: usize = 1001;

const PAD_X: f32 = 14.0;
const PAD_Y: f32 = 12.0;
const SEARCH_H: f32 = 46.0;
const ROW_H: f32 = 56.0;
const ROW_GAP: f32 = 4.0;
const HUB_TAB_H: f32 = 30.0;
const HUB_ROW_H: f32 = 48.0;
const HUB_ROW_GAP: f32 = 4.0;
const MAX_HUB_ROWS: usize = 7;
const MEDIA_CARD_H: f32 = 88.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Show,
    Settings,
    Guide,
    Store,
    Reload,
    Exit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HubTab {
    General,
    Plugins,
    Guide,
    Store,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ViewMode {
    Search,
    ContextMenu,
    History,
    Hub(HubTab),
    PluginDetail(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum InlineEditField {
    PluginKeywords(String),
    RaindropToken,
    OllamaUrl,
    HfApiKey,
    LibreTranslateUrl,
    MapPasteLocation,
    SteamPath,
}

#[derive(Clone)]
struct HubRow {
    title: String,
    subtitle: String,
    badge_text: String,
    badge_kind: u8,
    action: HubRowAction,
}

#[derive(Clone)]
enum HubRowAction {
    ToggleTheme,
    ToggleClock,
    ToggleHideOnBlur,
    CycleMaxResults,
    ToggleEverythingGlobal,
    StartOrCheckEverything,
    ReloadAllAndStore,
    OpenConfigFile,
    OpenPluginDetail(String),
    BackToPlugins,
    TogglePluginEnabled(String),
    StartInlineEdit(InlineEditField, String, String),
    ResetPluginKeywords(String),
    CycleEverythingMaxResults,
    ToggleOcrBackend,
    ToggleMapPasteAppend,
    ToggleNoSleepDisplay,
    OpenFolderPath(String),
    UninstallStore { name: String, dir: String },
    TryPluginKeyword(String),
    InstallStore(StorePlugin),
    OpenWebsite(String),
    None,
}

struct QueryRequest {
    gen: u64,
    text: String,
}

struct QueryResultMsg {
    gen: u64,
    query: String,
    results: Vec<SearchResult>,
    is_partial: bool,
}

struct D2DResources {
    d2d_factory: ID2D1Factory,
    round_stroke: Option<ID2D1StrokeStyle>,
    _dwrite_factory: IDWriteFactory,
    target: ID2D1HwndRenderTarget,
    fmt_title: IDWriteTextFormat,
    fmt_sub: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    fmt_badge: IDWriteTextFormat,
    bitmaps: HashMap<String, Option<ID2D1Bitmap>>,
}

struct LauncherState {
    hwnd: HWND,
    edit_hwnd: HWND,
    edit_font: HFONT,
    edit_brush_light: HBRUSH,
    edit_brush_dark: HBRUSH,
    dpi_scale: f32,
    registry: Arc<PluginRegistry>,
    ctx: PluginContext,
    history: Vec<String>,
    hotkey_label: String,
    reload_fn: Arc<dyn Fn() + Send + Sync>,
    query_tx: Sender<QueryRequest>,
    result_rx: Receiver<QueryResultMsg>,
    tray_rx: Receiver<TrayCommand>,
    status_tx: Sender<(String, bool)>,
    status_rx: Receiver<(String, bool)>,
    query_text: String,
    results: Vec<SearchResult>,
    selected_idx: usize,
    scroll_offset: usize,
    hovered_idx: Option<usize>,
    hovered_media_btn: Option<usize>,
    now_playing: Option<crate::plugins::media_control::NowPlayingInfo>,
    view_mode: ViewMode,
    inline_edit: Option<(InlineEditField, String)>,
    context_idx: usize,
    status_msg: Option<(String, Instant)>,
    everything_status: EverythingStatus,
    anim_sel_y: f32,
    anim_active: bool,
    d2d: Option<D2DResources>,
    current_height_dip: f32,
    last_shown: Instant,
    last_edit_rect: (i32, i32, i32, i32),
    last_rendered_empty: bool,
    last_rendered_kw: Option<String>,
    last_clipboard_text: String,
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

fn make_text_format(
    dw: &IDWriteFactory,
    size: f32,
    semi_bold: bool,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
    ellipsis: bool,
) -> Option<IDWriteTextFormat> {
    let family = to_wide("Segoe UI Variable Text");
    let locale = to_wide("en-us");
    let weight = if semi_bold {
        DWRITE_FONT_WEIGHT_SEMI_BOLD
    } else {
        DWRITE_FONT_WEIGHT_NORMAL
    };
    unsafe {
        let fmt = dw
            .CreateTextFormat(
                PCWSTR(family.as_ptr()),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                PCWSTR(locale.as_ptr()),
            )
            .ok()?;
        let _ = fmt.SetTextAlignment(align);
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        if ellipsis {
            if let Ok(sign) = dw.CreateEllipsisTrimmingSign(&fmt) {
                let trim = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                let _ = fmt.SetTrimming(&trim, &sign);
            }
        }
        Some(fmt)
    }
}

impl LauncherState {
    fn is_dark(&self) -> bool {
        self.ctx.config.read().unwrap().theme == ThemeMode::Win11DarkMica
    }

    fn window_width_dip(&self) -> f32 {
        self.ctx.config.read().unwrap().window_width
    }

    fn max_results(&self) -> usize {
        self.ctx.config.read().unwrap().max_results
    }

    fn ensure_d2d(&mut self) {
        if self.d2d.is_some() {
            return;
        }
        unsafe {
            let Ok(d2d_factory) = D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) else {
                return;
            };
            let Ok(dwrite_factory) = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) else {
                return;
            };
            let mut rc = RECT::default();
            let _ = GetClientRect(self.hwnd, &mut rc);
            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                ..Default::default()
            };
            let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd: self.hwnd,
                pixelSize: D2D_SIZE_U {
                    width: (rc.right - rc.left).max(1) as u32,
                    height: (rc.bottom - rc.top).max(1) as u32,
                },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            let Ok(target) = d2d_factory.CreateHwndRenderTarget(&rt_props, &hwnd_props) else {
                return;
            };
            let Some(fmt_title) = make_text_format(&dwrite_factory, 14.2, true, DWRITE_TEXT_ALIGNMENT_LEADING, true) else {
                return;
            };
            let Some(fmt_sub) = make_text_format(&dwrite_factory, 11.8, false, DWRITE_TEXT_ALIGNMENT_LEADING, true) else {
                return;
            };
            let Some(fmt_small) = make_text_format(&dwrite_factory, 11.3, false, DWRITE_TEXT_ALIGNMENT_TRAILING, false) else {
                return;
            };
            let Some(fmt_badge) = make_text_format(&dwrite_factory, 11.0, true, DWRITE_TEXT_ALIGNMENT_CENTER, false) else {
                return;
            };

            let round_stroke = crate::svg_icons::create_round_stroke_style(&d2d_factory);
            self.d2d = Some(D2DResources {
                d2d_factory,
                round_stroke,
                _dwrite_factory: dwrite_factory,
                target,
                fmt_title,
                fmt_sub,
                fmt_small,
                fmt_badge,
                bitmaps: HashMap::new(),
            });
        }
    }

    fn build_hub_rows(&self) -> Vec<HubRow> {
        let filter = if self.inline_edit.is_some() {
            ""
        } else {
            self.query_text.trim()
        };
        let cfg = self.ctx.config.read().unwrap().clone();
        let metas = self.registry.snapshot_metas();
        let installed_ids: HashSet<String> = metas.iter().map(|m| m.id.clone()).collect();

        match &self.view_mode {
            ViewMode::Hub(HubTab::General) => {
                let ev_sub = match &self.everything_status {
                    EverythingStatus::Connected { version, instance } => {
                        format!("Connected — {} v{}", instance, version)
                    }
                    EverythingStatus::NotRunning { exe_path } => {
                        format!("Installed at {} — Enter to start Everything", exe_path)
                    }
                    EverythingStatus::NotInstalled => {
                        "Not installed — Enter to open voidtools.com".to_string()
                    }
                };
                let ev_badge = if matches!(self.everything_status, EverythingStatus::Connected { .. }) {
                    ("LIVE", 2)
                } else {
                    ("OFF", 3)
                };
                vec![
                    HubRow {
                        title: "Appearance Theme".to_string(),
                        subtitle: "Toggle between Rofi Light Mica and Win11 Dark Mica".to_string(),
                        badge_text: if cfg.theme == ThemeMode::Win11DarkMica {
                            "Dark".to_string()
                        } else {
                            "Light".to_string()
                        },
                        badge_kind: 1,
                        action: HubRowAction::ToggleTheme,
                    },
                    HubRow {
                        title: "Show Clock in Search Bar".to_string(),
                        subtitle: "Display current time on the right edge of the launcher".to_string(),
                        badge_text: if cfg.show_clock { "ON".to_string() } else { "OFF".to_string() },
                        badge_kind: if cfg.show_clock { 2 } else { 0 },
                        action: HubRowAction::ToggleClock,
                    },
                    HubRow {
                        title: "Hide When Clicking Outside".to_string(),
                        subtitle: "Tap or click anywhere outside the launcher to dismiss it".to_string(),
                        badge_text: if cfg.hide_on_blur { "ON".to_string() } else { "OFF".to_string() },
                        badge_kind: if cfg.hide_on_blur { 2 } else { 0 },
                        action: HubRowAction::ToggleHideOnBlur,
                    },
                    HubRow {
                        title: "Max Visible Results".to_string(),
                        subtitle: "Number of search results displayed without scrolling".to_string(),
                        badge_text: cfg.max_results.to_string(),
                        badge_kind: 1,
                        action: HubRowAction::CycleMaxResults,
                    },
                    HubRow {
                        title: "Everything in Global Search (*)".to_string(),
                        subtitle: "Include live Everything files/folders without typing 'ev '".to_string(),
                        badge_text: if cfg.everything_in_global_search { "ON".to_string() } else { "OFF".to_string() },
                        badge_kind: if cfg.everything_in_global_search { 2 } else { 0 },
                        action: HubRowAction::ToggleEverythingGlobal,
                    },
                    HubRow {
                        title: "Everything IPC Connection".to_string(),
                        subtitle: ev_sub,
                        badge_text: ev_badge.0.to_string(),
                        badge_kind: ev_badge.1,
                        action: HubRowAction::StartOrCheckEverything,
                    },
                    HubRow {
                        title: "Reload Caches & Refresh Flow Store".to_string(),
                        subtitle: format!("Re-index programs, bookmarks, games & {} store plugins", self.ctx.caches.store_plugins.read().unwrap().len()),
                        badge_text: "SYNC".to_string(),
                        badge_kind: 1,
                        action: HubRowAction::ReloadAllAndStore,
                    },
                    HubRow {
                        title: "Open config.json".to_string(),
                        subtitle: Config::config_path().to_string_lossy().to_string(),
                        badge_text: "FILE".to_string(),
                        badge_kind: 0,
                        action: HubRowAction::OpenConfigFile,
                    },
                ]
            }
            ViewMode::Hub(HubTab::Plugins) => {
                let mut rows = Vec::new();
                for m in &metas {
                    let eff = cfg.effective_keywords(&m.id, &m.keywords);
                    let hay = format!("{} {} {}", m.name, eff.join(" "), m.description);
                    if !filter.is_empty() && fuzzy_score(filter, &hay).is_none() {
                        continue;
                    }
                    let enabled = cfg.is_plugin_enabled(&m.id);
                    let src = if m.plugin_dir.is_some() {
                        "Store"
                    } else if m.builtin {
                        "Native"
                    } else {
                        "Ported"
                    };
                    rows.push(HubRow {
                        title: format!("{}  [{}]", m.name, eff.join(", ")),
                        subtitle: format!("{} v{} — {} — Enter for settings", src, m.version, m.description),
                        badge_text: if enabled { "ON".to_string() } else { "OFF".to_string() },
                        badge_kind: if enabled { 2 } else { 3 },
                        action: HubRowAction::OpenPluginDetail(m.id.clone()),
                    });
                }
                rows
            }
            ViewMode::PluginDetail(pid) => {
                let Some(meta) = metas.iter().find(|m| &m.id == pid) else {
                    return Vec::new();
                };
                let enabled = cfg.is_plugin_enabled(&meta.id);
                let eff = cfg.effective_keywords(&meta.id, &meta.keywords);
                let mut rows = vec![
                    HubRow {
                        title: format!("<- Back to Plugins  ({})", meta.name),
                        subtitle: format!("v{} — {}", meta.version, meta.description),
                        badge_text: "BACK".to_string(),
                        badge_kind: 0,
                        action: HubRowAction::BackToPlugins,
                    },
                    HubRow {
                        title: "Plugin Enabled".to_string(),
                        subtitle: "Toggle whether this plugin responds to queries".to_string(),
                        badge_text: if enabled { "ON".to_string() } else { "OFF".to_string() },
                        badge_kind: if enabled { 2 } else { 3 },
                        action: HubRowAction::TogglePluginEnabled(meta.id.clone()),
                    },
                    HubRow {
                        title: "Action Keywords".to_string(),
                        subtitle: format!("Current: [{}] — Enter to customize (comma-separated, * for global)", eff.join(", ")),
                        badge_text: "EDIT".to_string(),
                        badge_kind: 1,
                        action: HubRowAction::StartInlineEdit(
                            InlineEditField::PluginKeywords(meta.id.clone()),
                            format!("{} Keywords", meta.name),
                            eff.join(", "),
                        ),
                    },
                ];

                if cfg.custom_plugin_keywords.contains_key(&meta.id) {
                    rows.push(HubRow {
                        title: "Reset Keywords to Default".to_string(),
                        subtitle: format!("Default: [{}]", meta.keywords.join(", ")),
                        badge_text: "RESET".to_string(),
                        badge_kind: 0,
                        action: HubRowAction::ResetPluginKeywords(meta.id.clone()),
                    });
                }

                match meta.id.as_str() {
                    "572be03c74c642baae319fc283e561a8" => {
                        rows.push(HubRow {
                            title: "Everything in Global Search (*)".to_string(),
                            subtitle: "Search Everything files without 'ev ' prefix".to_string(),
                            badge_text: if cfg.everything_in_global_search { "ON".to_string() } else { "OFF".to_string() },
                            badge_kind: if cfg.everything_in_global_search { 2 } else { 0 },
                            action: HubRowAction::ToggleEverythingGlobal,
                        });
                        rows.push(HubRow {
                            title: "Max Everything Results".to_string(),
                            subtitle: "Cycle between 6, 10, 15 results".to_string(),
                            badge_text: cfg.everything_max_results.to_string(),
                            badge_kind: 1,
                            action: HubRowAction::CycleEverythingMaxResults,
                        });
                    }
                    "B9B8174812E4474D96C148317BE2BFB7" => {
                        rows.push(HubRow {
                            title: "Raindrop.io API Token".to_string(),
                            subtitle: if cfg.raindrop_token.is_empty() {
                                "Not set — Enter to paste token".to_string()
                            } else {
                                "Configured — Enter to update".to_string()
                            },
                            badge_text: "EDIT".to_string(),
                            badge_kind: 1,
                            action: HubRowAction::StartInlineEdit(
                                InlineEditField::RaindropToken,
                                "Raindrop API Token".to_string(),
                                cfg.raindrop_token.clone(),
                            ),
                        });
                    }
                    "e840a588-fc41-4d80-94a0-88739e529172" => {
                        rows.push(HubRow {
                            title: "OCR Backend".to_string(),
                            subtitle: "Switch between local Ollama and HuggingFace Router".to_string(),
                            badge_text: cfg.ocr_backend.to_uppercase(),
                            badge_kind: 1,
                            action: HubRowAction::ToggleOcrBackend,
                        });
                        rows.push(HubRow {
                            title: "Ollama Entrypoint URL".to_string(),
                            subtitle: cfg.ocr_ollama_url.clone(),
                            badge_text: "EDIT".to_string(),
                            badge_kind: 1,
                            action: HubRowAction::StartInlineEdit(
                                InlineEditField::OllamaUrl,
                                "Ollama URL".to_string(),
                                cfg.ocr_ollama_url.clone(),
                            ),
                        });
                        rows.push(HubRow {
                            title: "HuggingFace API Key".to_string(),
                            subtitle: if cfg.ocr_hf_api_key.is_empty() {
                                "Not set".to_string()
                            } else {
                                "Configured — Enter to update".to_string()
                            },
                            badge_text: "EDIT".to_string(),
                            badge_kind: 1,
                            action: HubRowAction::StartInlineEdit(
                                InlineEditField::HfApiKey,
                                "HuggingFace API Key".to_string(),
                                cfg.ocr_hf_api_key.clone(),
                            ),
                        });
                    }
                    "81b8c8c8-72ef-427c-a9c1-17cf8f1c766c" => {
                        rows.push(HubRow {
                            title: "LibreTranslate Endpoint URL".to_string(),
                            subtitle: cfg.libretranslate_url.clone(),
                            badge_text: "EDIT".to_string(),
                            badge_kind: 1,
                            action: HubRowAction::StartInlineEdit(
                                InlineEditField::LibreTranslateUrl,
                                "LibreTranslate URL".to_string(),
                                cfg.libretranslate_url.clone(),
                            ),
                        });
                    }
                    "3361362c-97e0-46f3-9461-31d24975f0a9" => {
                        rows.push(HubRow {
                            title: "Default Map Location".to_string(),
                            subtitle: if cfg.map_paste_default_location.is_empty() {
                                "(none) — Enter to set city/region".to_string()
                            } else {
                                cfg.map_paste_default_location.clone()
                            },
                            badge_text: "EDIT".to_string(),
                            badge_kind: 1,
                            action: HubRowAction::StartInlineEdit(
                                InlineEditField::MapPasteLocation,
                                "Default Location".to_string(),
                                cfg.map_paste_default_location.clone(),
                            ),
                        });
                        rows.push(HubRow {
                            title: "Append Default Location".to_string(),
                            subtitle: "Automatically append default location to Google Maps queries".to_string(),
                            badge_text: if cfg.map_paste_append_default { "ON".to_string() } else { "OFF".to_string() },
                            badge_kind: if cfg.map_paste_append_default { 2 } else { 0 },
                            action: HubRowAction::ToggleMapPasteAppend,
                        });
                    }
                    "9EE99C394F05429991E286E4731BAB81" => {
                        rows.push(HubRow {
                            title: "Keep Display Awake".to_string(),
                            subtitle: "Prevent monitor from turning off while NoSleep is active".to_string(),
                            badge_text: if cfg.no_sleep_keep_display { "ON".to_string() } else { "OFF".to_string() },
                            badge_kind: if cfg.no_sleep_keep_display { 2 } else { 0 },
                            action: HubRowAction::ToggleNoSleepDisplay,
                        });
                    }
                    "4D5DF575E4964C6AAADCF86134F09CC0" => {
                        rows.push(HubRow {
                            title: "Custom Steam Install Path".to_string(),
                            subtitle: cfg
                                .steam_path
                                .clone()
                                .unwrap_or_else(|| "Auto-detected from Registry".to_string()),
                            badge_text: "EDIT".to_string(),
                            badge_kind: 1,
                            action: HubRowAction::StartInlineEdit(
                                InlineEditField::SteamPath,
                                "Steam Path".to_string(),
                                cfg.steam_path.clone().unwrap_or_default(),
                            ),
                        });
                    }
                    _ => {}
                }

                if let Some(ref dir) = meta.plugin_dir {
                    rows.push(HubRow {
                        title: "Open Plugin Folder".to_string(),
                        subtitle: dir.clone(),
                        badge_text: "DIR".to_string(),
                        badge_kind: 0,
                        action: HubRowAction::OpenFolderPath(dir.clone()),
                    });
                    rows.push(HubRow {
                        title: "Uninstall Imported Store Plugin".to_string(),
                        subtitle: "Remove plugin files and hot-reload Neolauncher".to_string(),
                        badge_text: "REMOVE".to_string(),
                        badge_kind: 3,
                        action: HubRowAction::UninstallStore {
                            name: meta.name.clone(),
                            dir: dir.clone(),
                        },
                    });
                }

                rows
            }
            ViewMode::Hub(HubTab::Guide) => {
                let mut rows = Vec::new();
                if filter.is_empty() {
                    rows.push(HubRow {
                        title: "Keyboard Shortcuts".to_string(),
                        subtitle: format!(
                            "{} Toggle | Alt+1..5 Launch | Ctrl+O Actions | Ctrl+I Settings | Ctrl+G Guide | Ctrl+H History",
                            self.hotkey_label
                        ),
                        badge_text: "KEYS".to_string(),
                        badge_kind: 1,
                        action: HubRowAction::None,
                    });
                }
                for m in &metas {
                    let eff = cfg.effective_keywords(&m.id, &m.keywords);
                    let hay = format!("{} {} {} {}", m.name, eff.join(" "), m.usage_example, m.description);
                    if !filter.is_empty() && fuzzy_score(filter, &hay).is_none() {
                        continue;
                    }
                    let first_kw = eff.first().map(String::as_str).unwrap_or("*");
                    let trigger = if first_kw == "*" {
                        String::new()
                    } else if matches!(first_kw, ">" | "?" | "doc:") {
                        first_kw.to_string()
                    } else {
                        format!("{} ", first_kw)
                    };
                    rows.push(HubRow {
                        title: format!("{}  —  Try: {}", m.name, m.usage_example),
                        subtitle: m.description.clone(),
                        badge_text: eff.first().cloned().unwrap_or_else(|| "*".to_string()),
                        badge_kind: 1,
                        action: HubRowAction::TryPluginKeyword(trigger),
                    });
                }
                rows
            }
            ViewMode::Hub(HubTab::Store) => {
                let list = self.ctx.caches.store_plugins.read().unwrap();
                if list.is_empty() {
                    return vec![HubRow {
                        title: "Loading Flow Launcher Community Store...".to_string(),
                        subtitle: "Press Enter to refresh manifest from jsDelivr / GitHub mirrors".to_string(),
                        badge_text: "SYNC".to_string(),
                        badge_kind: 1,
                        action: HubRowAction::ReloadAllAndStore,
                    }];
                }
                let mut scored: Vec<(i64, HubRow)> = Vec::new();
                for sp in list.iter() {
                    let hay = format!("{} {} {} {}", sp.name, sp.description, sp.author, sp.language);
                    let score = if filter.is_empty() {
                        if is_store_language_compatible(&sp.language) { 100 } else { 10 }
                    } else if let Some(s) = fuzzy_score(filter, &hay) {
                        s + if is_store_language_compatible(&sp.language) { 50 } else { 0 }
                    } else {
                        continue;
                    };
                    let already = installed_ids.contains(&sp.id);
                    let compat = is_store_language_compatible(&sp.language);
                    let (badge_text, badge_kind, action) = if already {
                        ("INSTALLED".to_string(), 2, HubRowAction::OpenPluginDetail(sp.id.clone()))
                    } else if compat {
                        ("IMPORT".to_string(), 1, HubRowAction::InstallStore(sp.clone()))
                    } else {
                        (
                            "C# WEB".to_string(),
                            0,
                            HubRowAction::OpenWebsite(if sp.website.is_empty() {
                                sp.url_source_code.clone()
                            } else {
                                sp.website.clone()
                            }),
                        )
                    };
                    scored.push((
                        score,
                        HubRow {
                            title: format!("{}  (v{} • {} • by {})", sp.name, sp.version, sp.language, sp.author),
                            subtitle: sp.description.clone(),
                            badge_text,
                            badge_kind,
                            action,
                        },
                    ));
                }
                scored.sort_by(|a, b| b.0.cmp(&a.0));
                scored.into_iter().take(60).map(|(_, r)| r).collect()
            }
            _ => Vec::new(),
        }
    }

    fn show_media_card(&self) -> bool {
        if self.view_mode != ViewMode::Search {
            return false;
        }
        let kws = self.registry.snapshot_keywords();
        let kw = Query::parse(&self.query_text, &kws).keyword;
        kw.as_deref().map(|k| k.eq_ignore_ascii_case("mc")).unwrap_or(false)
            || self
                .results
                .first()
                .map(|r| r.plugin_id == crate::plugins::media_control::MEDIA_PLUGIN_ID)
                .unwrap_or(false)
    }

    fn search_results_top_dip(&self) -> f32 {
        let body_top = PAD_Y + SEARCH_H + 10.0;
        if self.show_media_card() {
            body_top + MEDIA_CARD_H + 8.0
        } else {
            body_top
        }
    }

    fn media_card_button_rect(&self, idx: usize) -> D2D_RECT_F {
        let w_dip = self.window_width_dip();
        let card_top = PAD_Y + SEARCH_H + 10.0;
        let btn_size = 32.0;
        let gap = 8.0;
        let total_w = 4.0 * btn_size + 3.0 * gap;
        let start_x = w_dip - PAD_X - 14.0 - total_w;
        let bx = start_x + (idx as f32) * (btn_size + gap);
        let by = card_top + (MEDIA_CARD_H - btn_size) / 2.0;
        D2D_RECT_F {
            left: bx,
            top: by,
            right: bx + btn_size,
            bottom: by + btn_size,
        }
    }

    fn compute_target_height_dip(&self) -> f32 {
        let base = PAD_Y * 2.0 + SEARCH_H;
        match &self.view_mode {
            ViewMode::Search => {
                let n = self.results.len().min(self.max_results());
                let media_h = if self.show_media_card() {
                    MEDIA_CARD_H + 8.0
                } else {
                    0.0
                };
                let status_h = if self.status_msg.is_some() { 22.0 } else { 0.0 };
                if n == 0 {
                    base + media_h + status_h
                } else {
                    base + 10.0 + media_h + (n as f32) * (ROW_H + ROW_GAP) + status_h
                }
            }
            ViewMode::ContextMenu => {
                let n = self
                    .results
                    .get(self.selected_idx)
                    .map(|r| r.context_actions.len())
                    .unwrap_or(1)
                    .max(1);
                base + 34.0 + (n as f32) * 40.0
            }
            ViewMode::History => {
                let n = self.history.len().min(7).max(1);
                base + 34.0 + (n as f32) * 36.0
            }
            ViewMode::Hub(_) | ViewMode::PluginDetail(_) => {
                base + 10.0 + HUB_TAB_H + 10.0 + (MAX_HUB_ROWS as f32) * (HUB_ROW_H + HUB_ROW_GAP) + 24.0
            }
        }
    }

    fn sync_window_size_and_edit(&mut self) {
        let target_h = self.compute_target_height_dip();
        let w_dip = self.window_width_dip();
        if (target_h - self.current_height_dip).abs() > 0.5 {
            self.current_height_dip = target_h;
            let w_px = (w_dip * self.dpi_scale).round() as i32;
            let h_px = (target_h * self.dpi_scale).round() as i32;
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    w_px,
                    h_px,
                    SWP_NOMOVE | SWP_NOZORDER,
                );
            }
        }
        self.layout_edit_control();
    }

    fn layout_edit_control(&mut self) {
        let w_dip = self.window_width_dip();
        let has_pill = if self.inline_edit.is_some() {
            true
        } else if self.view_mode == ViewMode::Search {
            let kws = self.registry.snapshot_keywords();
            Query::parse(&self.query_text, &kws).keyword.is_some()
        } else {
            true
        };
        let left_dip = PAD_X + if has_pill { 76.0 } else { 42.0 };
        let right_reserve = if self.ctx.config.read().unwrap().show_clock {
            98.0
        } else {
            28.0
        };
        let edit_w_dip = (w_dip - left_dip - PAD_X - right_reserve).max(160.0);
        let edit_h_dip = 26.0;
        let edit_y_dip = PAD_Y + (SEARCH_H - edit_h_dip) / 2.0 + 1.0;

        let new_rect = (
            (left_dip * self.dpi_scale).round() as i32,
            (edit_y_dip * self.dpi_scale).round() as i32,
            (edit_w_dip * self.dpi_scale).round() as i32,
            (edit_h_dip * self.dpi_scale).round() as i32,
        );
        if new_rect != self.last_edit_rect {
            self.last_edit_rect = new_rect;
            unsafe {
                let _ = MoveWindow(
                    self.edit_hwnd,
                    new_rect.0,
                    new_rect.1,
                    new_rect.2,
                    new_rect.3,
                    true,
                );
            }
        }
    }

    fn request_redraw(&self) {
        if is_window_visible_native(self.hwnd) {
            unsafe {
                let _ = InvalidateRect(self.hwnd, None, false);
            }
        }
    }

    fn hide_launcher(&mut self) {
        if self.anim_active {
            self.anim_active = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_ANIM_ID);
            }
        }
        self.hovered_idx = None;
        self.ctx.query_gen.next();
        hide_window_native(self.hwnd);
    }

    fn start_selection_anim(&mut self) {
        if !is_window_visible_native(self.hwnd) {
            return;
        }
        let target_y = (self.selected_idx as f32) * (ROW_H + ROW_GAP);
        if (target_y - self.anim_sel_y).abs() < 0.6 {
            self.anim_sel_y = target_y;
            return;
        }
        if !self.anim_active {
            self.anim_active = true;
            unsafe {
                SetTimer(self.hwnd, TIMER_ANIM_ID, 16, None);
            }
        }
    }

    fn dispatch_query(&self, text: String) {
        let gen = self.ctx.query_gen.next();
        let _ = self.query_tx.send(QueryRequest { gen, text });
    }

    fn on_edit_changed(&mut self) {
        let txt = get_edit_text(self.edit_hwnd);
        if txt != self.query_text {
            self.query_text = txt.clone();
            if self.inline_edit.is_some() {
                self.request_redraw();
                return;
            }
            self.selected_idx = 0;
            self.scroll_offset = 0;
            self.anim_sel_y = 0.0;
            self.layout_edit_control();
            if self.view_mode == ViewMode::Search {
                let empty_now = txt.trim().is_empty();
                let kws = self.registry.snapshot_keywords();
                let kw_now = Query::parse(&txt, &kws).keyword;
                let visual_shell_changed =
                    empty_now != self.last_rendered_empty || kw_now != self.last_rendered_kw;
                self.last_rendered_empty = empty_now;
                self.last_rendered_kw = kw_now;
                if self.show_media_card() {
                    self.now_playing = crate::plugins::media_control::get_now_playing(false);
                } else {
                    self.now_playing = None;
                }
                self.dispatch_query(txt);
                if visual_shell_changed {
                    self.request_redraw();
                }
            } else {
                self.request_redraw();
            }
        }
    }

    fn set_edit_text_raw(&mut self, text: &str) {
        self.query_text = text.to_string();
        let wide = to_wide(text);
        unsafe {
            let _ = SetWindowTextW(self.edit_hwnd, PCWSTR(wide.as_ptr()));
            let len = text.encode_utf16().count();
            SendMessageW(
                self.edit_hwnd,
                0x00B1,
                WPARAM(len),
                LPARAM(len as isize),
            );
        }
        self.layout_edit_control();
    }

    fn set_query_text(&mut self, text: &str) {
        self.set_edit_text_raw(text);
        self.selected_idx = 0;
        self.scroll_offset = 0;
        self.anim_sel_y = 0.0;
        if self.view_mode == ViewMode::Search {
            self.dispatch_query(self.query_text.clone());
        }
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn open_hub(&mut self, tab: HubTab) {
        self.inline_edit = None;
        self.everything_status = get_everything_status();
        self.view_mode = ViewMode::Hub(tab);
        self.selected_idx = 0;
        self.scroll_offset = 0;
        self.set_edit_text_raw("");
        self.sync_window_size_and_edit();
        if tab == HubTab::Store && self.ctx.caches.store_plugins.read().unwrap().is_empty() {
            self.spawn_store_refresh(false);
        }
        unsafe {
            let _ = SetFocus(self.edit_hwnd);
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn spawn_store_refresh(&self, force: bool) {
        let http = self.ctx.http.clone();
        let rt = self.ctx.rt.clone();
        let caches = self.ctx.caches.clone();
        let st_tx = self.status_tx.clone();
        let hwnd_raw = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            match fetch_store_manifest(&http, &rt, force) {
                Ok(list) => {
                    let count = list.len();
                    *caches.store_plugins.write().unwrap() = list;
                    let _ = st_tx.send((format!("Flow Store loaded: {} plugins", count), false));
                }
                Err(e) => {
                    let _ = st_tx.send((format!("Store error: {}", e), false));
                }
            }
            unsafe {
                let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_NEO_STATUS, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn spawn_store_install(&mut self, name: String, version: String, language: String, url_download: String, website: String) {
        if !is_store_language_compatible(&language) {
            if !website.is_empty() {
                let _ = shell_open(&website);
                self.status_msg = Some((
                    format!("{} is C#/.NET — opened plugin page", name),
                    Instant::now(),
                ));
            }
            return;
        }
        self.status_msg = Some((format!("Importing {} v{}...", name, version), Instant::now()));
        let http = self.ctx.http.clone();
        let rt = self.ctx.rt.clone();
        let st_tx = self.status_tx.clone();
        let hwnd_raw = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let msg = match install_store_plugin(&name, &version, &url_download, &http, &rt) {
                Ok(_) => (format!("Imported {} v{} — ready to use!", name, version), true),
                Err(e) => (format!("Import failed ({}): {}", name, e), false),
            };
            let _ = st_tx.send(msg);
            unsafe {
                let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_NEO_STATUS, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn commit_inline_edit(&mut self) {
        let Some((field, label)) = self.inline_edit.take() else {
            return;
        };
        let val = self.query_text.trim().to_string();
        let mut reload_reg = false;
        {
            let mut cfg = self.ctx.config.write().unwrap();
            match field {
                InlineEditField::PluginKeywords(ref pid) => {
                    let kws: Vec<String> = val
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    cfg.set_plugin_keywords(pid, kws);
                    reload_reg = true;
                }
                InlineEditField::RaindropToken => cfg.raindrop_token = val,
                InlineEditField::OllamaUrl => cfg.ocr_ollama_url = val,
                InlineEditField::HfApiKey => cfg.ocr_hf_api_key = val,
                InlineEditField::LibreTranslateUrl => cfg.libretranslate_url = val,
                InlineEditField::MapPasteLocation => cfg.map_paste_default_location = val,
                InlineEditField::SteamPath => {
                    cfg.steam_path = if val.is_empty() { None } else { Some(val) };
                }
            }
            let _ = cfg.save();
        }
        if reload_reg {
            let cfg_snap = self.ctx.config.read().unwrap().clone();
            self.registry.reload(&cfg_snap);
        }
        self.set_edit_text_raw("");
        self.status_msg = Some((format!("Saved {}", label), Instant::now()));
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn execute_hub_row(&mut self, action: HubRowAction) {
        match action {
            HubRowAction::ToggleTheme => {
                let dark_now = {
                    let mut cfg = self.ctx.config.write().unwrap();
                    cfg.theme = if cfg.theme == ThemeMode::Win11DarkMica {
                        ThemeMode::RofiLightMica
                    } else {
                        ThemeMode::Win11DarkMica
                    };
                    let _ = cfg.save();
                    cfg.theme == ThemeMode::Win11DarkMica
                };
                apply_win11_acrylic_frame(self.hwnd, dark_now);
                unsafe {
                    let _ = InvalidateRect(self.edit_hwnd, None, true);
                }
            }
            HubRowAction::ToggleClock => {
                let mut cfg = self.ctx.config.write().unwrap();
                cfg.show_clock = !cfg.show_clock;
                let _ = cfg.save();
                drop(cfg);
                self.layout_edit_control();
            }
            HubRowAction::ToggleHideOnBlur => {
                let mut cfg = self.ctx.config.write().unwrap();
                cfg.hide_on_blur = !cfg.hide_on_blur;
                let _ = cfg.save();
            }
            HubRowAction::CycleMaxResults => {
                let mut cfg = self.ctx.config.write().unwrap();
                cfg.max_results = match cfg.max_results {
                    5 => 6,
                    6 => 8,
                    8 => 10,
                    _ => 5,
                };
                let _ = cfg.save();
            }
            HubRowAction::ToggleEverythingGlobal => {
                let mut cfg = self.ctx.config.write().unwrap();
                cfg.everything_in_global_search = !cfg.everything_in_global_search;
                let _ = cfg.save();
            }
            HubRowAction::StartOrCheckEverything => {
                self.everything_status = get_everything_status();
                match &self.everything_status {
                    EverythingStatus::NotRunning { exe_path } => {
                        let _ = shell_open_exe(exe_path, &["-startup".to_string()], None, false);
                        self.status_msg = Some(("Starting Everything...".to_string(), Instant::now()));
                    }
                    EverythingStatus::NotInstalled => {
                        let _ = shell_open("https://www.voidtools.com/");
                    }
                    EverythingStatus::Connected { version, .. } => {
                        self.status_msg = Some((format!("Everything v{} connected", version), Instant::now()));
                    }
                }
            }
            HubRowAction::ReloadAllAndStore => {
                (self.reload_fn)();
                let cfg_snap = self.ctx.config.read().unwrap().clone();
                self.registry.reload(&cfg_snap);
                self.everything_status = get_everything_status();
                self.spawn_store_refresh(true);
                self.status_msg = Some(("Refreshing caches & Flow Store...".to_string(), Instant::now()));
            }
            HubRowAction::OpenConfigFile => {
                let _ = shell_open(&Config::config_path().to_string_lossy());
            }
            HubRowAction::OpenPluginDetail(pid) => {
                self.view_mode = ViewMode::PluginDetail(pid);
                self.selected_idx = 0;
                self.scroll_offset = 0;
                self.set_edit_text_raw("");
                self.sync_window_size_and_edit();
            }
            HubRowAction::BackToPlugins => {
                self.open_hub(HubTab::Plugins);
            }
            HubRowAction::TogglePluginEnabled(pid) => {
                let enabled = {
                    let mut cfg = self.ctx.config.write().unwrap();
                    let r = cfg.toggle_plugin(&pid);
                    let _ = cfg.save();
                    r
                };
                self.status_msg = Some((
                    if enabled { "Plugin enabled" } else { "Plugin disabled" }.to_string(),
                    Instant::now(),
                ));
            }
            HubRowAction::StartInlineEdit(field, label, current) => {
                self.inline_edit = Some((field, label));
                self.set_edit_text_raw(&current);
                unsafe {
                    let _ = SetFocus(self.edit_hwnd);
                }
            }
            HubRowAction::ResetPluginKeywords(pid) => {
                {
                    let mut cfg = self.ctx.config.write().unwrap();
                    cfg.set_plugin_keywords(&pid, Vec::new());
                    let _ = cfg.save();
                }
                let cfg_snap = self.ctx.config.read().unwrap().clone();
                self.registry.reload(&cfg_snap);
                self.status_msg = Some(("Reset keywords to default".to_string(), Instant::now()));
            }
            HubRowAction::CycleEverythingMaxResults => {
                let mut cfg = self.ctx.config.write().unwrap();
                cfg.everything_max_results = match cfg.everything_max_results {
                    6 => 10,
                    10 => 15,
                    _ => 6,
                };
                let _ = cfg.save();
            }
            HubRowAction::ToggleOcrBackend => {
                let mut cfg = self.ctx.config.write().unwrap();
                cfg.ocr_backend = if cfg.ocr_backend == "ollama" {
                    "huggingface".to_string()
                } else {
                    "ollama".to_string()
                };
                let _ = cfg.save();
            }
            HubRowAction::ToggleMapPasteAppend => {
                let mut cfg = self.ctx.config.write().unwrap();
                cfg.map_paste_append_default = !cfg.map_paste_append_default;
                let _ = cfg.save();
            }
            HubRowAction::ToggleNoSleepDisplay => {
                let mut cfg = self.ctx.config.write().unwrap();
                cfg.no_sleep_keep_display = !cfg.no_sleep_keep_display;
                let _ = cfg.save();
            }
            HubRowAction::OpenFolderPath(dir) => {
                let _ = shell_open(&dir);
            }
            HubRowAction::UninstallStore { name, dir } => {
                match uninstall_store_plugin(Path::new(&dir)) {
                    Ok(()) => {
                        let cfg_snap = self.ctx.config.read().unwrap().clone();
                        self.registry.reload(&cfg_snap);
                        self.status_msg = Some((format!("Uninstalled {}", name), Instant::now()));
                        self.open_hub(HubTab::Plugins);
                    }
                    Err(e) => {
                        self.status_msg = Some((format!("Uninstall failed: {}", e), Instant::now()));
                    }
                }
            }
            HubRowAction::TryPluginKeyword(trigger) => {
                self.view_mode = ViewMode::Search;
                self.sync_window_size_and_edit();
                self.set_query_text(&trigger);
            }
            HubRowAction::InstallStore(sp) => {
                self.spawn_store_install(
                    sp.name,
                    sp.version,
                    sp.language,
                    sp.url_download,
                    if sp.website.is_empty() {
                        sp.url_source_code
                    } else {
                        sp.website
                    },
                );
            }
            HubRowAction::OpenWebsite(url) => {
                if !url.is_empty() {
                    let _ = shell_open(&url);
                }
            }
            HubRowAction::None => {}
        }
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn execute_action_and_handle(&mut self, action: ResultAction) {
        if !self.query_text.trim().is_empty() {
            push_history(&mut self.history, &self.query_text);
        }
        if matches!(action, ResultAction::PickScreenColor) {
            self.view_mode = ViewMode::Search;
            self.hide_launcher();
            let hwnd_raw = self.hwnd.0 as isize;
            std::thread::spawn(move || {
                if let Some((r, g, b)) = crate::plugins::color_picker::pick_screen_color_blocking() {
                    let hex = format!("#{:02X}{:02X}{:02X}", r, g, b);
                    if let Ok(mut cb) = arboard::Clipboard::new() {
                        let _ = cb.set_text(hex);
                    }
                    let packed = ((r as usize) << 16) | ((g as usize) << 8) | (b as usize);
                    unsafe {
                        let _ = PostMessageW(
                            HWND(hwnd_raw as *mut _),
                            WM_NEO_COLOR_PICKED,
                            WPARAM(packed),
                            LPARAM(0),
                        );
                    }
                }
            });
            return;
        }
        let hides_immediately = matches!(
            action,
            ResultAction::OpenUrl(_)
                | ResultAction::RunExe { .. }
                | ResultAction::RunShell { .. }
                | ResultAction::OpenFolder(_)
                | ResultAction::CopyText(_)
                | ResultAction::SetBrightness(_)
                | ResultAction::SwitchAudio(_)
                | ResultAction::NoSleep(_)
                | ResultAction::TriggerOcr
                | ResultAction::TogglePinWindow { .. }
                | ResultAction::SendToAntigravity { .. }
                | ResultAction::Uninstall(_)
                | ResultAction::JsonRpcAction { .. }
                | ResultAction::SystemCommand(
                    crate::plugin::SysCmd::Shutdown
                        | crate::plugin::SysCmd::Restart
                        | crate::plugin::SysCmd::Logoff
                        | crate::plugin::SysCmd::Lock
                        | crate::plugin::SysCmd::Sleep
                        | crate::plugin::SysCmd::Hibernate
                        | crate::plugin::SysCmd::EmptyRecycleBin
                )
        );
        if hides_immediately {
            self.view_mode = ViewMode::Search;
            self.hide_launcher();
            let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                let _ = execute_action(&action, &ctx);
            });
            return;
        }
        match execute_action(&action, &self.ctx) {
            Ok(ExecutionOutcome::HideWindow(_)) => {
                self.view_mode = ViewMode::Search;
                self.hide_launcher();
            }
            Ok(ExecutionOutcome::KeepOpen(msg)) => {
                if !msg.is_empty() {
                    self.status_msg = Some((msg, Instant::now()));
                }
                if self.show_media_card() {
                    std::thread::sleep(std::time::Duration::from_millis(80));
                    self.now_playing = crate::plugins::media_control::get_now_playing(true);
                }
                self.dispatch_query(self.query_text.clone());
            }
            Ok(ExecutionOutcome::SetQuery(q)) => {
                self.view_mode = ViewMode::Search;
                self.set_query_text(&q);
            }
            Ok(ExecutionOutcome::OpenSettings) => self.open_hub(HubTab::Plugins),
            Ok(ExecutionOutcome::OpenGuide) => self.open_hub(HubTab::Guide),
            Ok(ExecutionOutcome::OpenStore) => self.open_hub(HubTab::Store),
            Ok(ExecutionOutcome::InstallStorePlugin {
                name,
                version,
                language,
                url_download,
                website,
                ..
            }) => {
                self.spawn_store_install(name, version, language, url_download, website);
            }
            Ok(ExecutionOutcome::UninstallStorePlugin {
                name, plugin_dir, ..
            }) => {
                let _ = uninstall_store_plugin(Path::new(&plugin_dir));
                let cfg_snap = self.ctx.config.read().unwrap().clone();
                self.registry.reload(&cfg_snap);
                self.status_msg = Some((format!("Uninstalled {}", name), Instant::now()));
                self.dispatch_query(self.query_text.clone());
            }
            Ok(ExecutionOutcome::ReloadCaches) => {
                (self.reload_fn)();
                let cfg_snap = self.ctx.config.read().unwrap().clone();
                self.registry.reload(&cfg_snap);
                self.everything_status = get_everything_status();
                self.status_msg = Some(("Reloading caches...".to_string(), Instant::now()));
            }
            Ok(ExecutionOutcome::ExitApp) => unsafe {
                PostQuitMessage(0);
            },
            Err(e) => {
                self.status_msg = Some((format!("Error: {}", e), Instant::now()));
            }
        }
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn move_hub_selection(&mut self, delta: isize) {
        let rows = self.build_hub_rows();
        let len = rows.len();
        if len == 0 {
            self.selected_idx = 0;
            self.scroll_offset = 0;
            return;
        }
        let next = if delta > 0 {
            (self.selected_idx + delta as usize).min(len - 1)
        } else {
            self.selected_idx.saturating_sub((-delta) as usize)
        };
        self.selected_idx = next;
        if self.selected_idx < self.scroll_offset {
            self.scroll_offset = self.selected_idx;
        } else if self.selected_idx >= self.scroll_offset + MAX_HUB_ROWS {
            self.scroll_offset = self.selected_idx + 1 - MAX_HUB_ROWS;
        }
    }

    fn paint(&mut self) {
        let dark = self.is_dark();
        let show_clock = self.ctx.config.read().unwrap().show_clock;
        let w_dip = self.window_width_dip();
        let h_dip = self.current_height_dip;
        let max_res = self.max_results();
        let kws = self.registry.snapshot_keywords();
        let kw = Query::parse(&self.query_text, &kws).keyword;

        let show_mc = self.show_media_card();
        let now_playing = if show_mc { self.now_playing.clone() } else { None };
        let visible_n = self.results.len().min(max_res);
        let mut extracted_icons: Vec<(String, crate::icons::IconBgra)> = Vec::new();
        if let Some(ref np) = now_playing {
            if let Some(ref bgra_bytes) = np.art_bgra {
                let already = self
                    .d2d
                    .as_ref()
                    .map(|d| d.bitmaps.contains_key(&np.art_key))
                    .unwrap_or(false);
                if !already {
                    extracted_icons.push((
                        np.art_key.clone(),
                        crate::icons::IconBgra {
                            width: np.art_w,
                            height: np.art_h,
                            bgra: bgra_bytes.clone(),
                        },
                    ));
                }
            }
        }
        if self.view_mode == ViewMode::Search {
            for i in 0..visible_n {
                let r = &self.results[i];
                if let Some(ref p) = r.icon_path {
                    if p.starts_with("swatch:#") {
                        continue;
                    }
                    let already = self
                        .d2d
                        .as_ref()
                        .map(|d| d.bitmaps.contains_key(p))
                        .unwrap_or(false);
                    if !already {
                        if let Some(bgra) = self.ctx.icons.get_or_extract(p, r.is_folder) {
                            extracted_icons.push((p.clone(), bgra));
                        }
                    }
                }
            }
        }

        let hub_rows = if matches!(self.view_mode, ViewMode::Hub(_) | ViewMode::PluginDetail(_)) {
            self.build_hub_rows()
        } else {
            Vec::new()
        };

        self.ensure_d2d();
        let Some(mut d2d) = self.d2d.take() else {
            return;
        };

        unsafe {
            for (path, bgra) in extracted_icons {
                let props = D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                };
                let bmp = d2d
                    .target
                    .CreateBitmap(
                        D2D_SIZE_U {
                            width: bgra.width,
                            height: bgra.height,
                        },
                        Some(bgra.bgra.as_ptr() as *const _),
                        bgra.width * 4,
                        &props,
                    )
                    .ok();
                d2d.bitmaps.insert(path, bmp);
            }

            let target = &d2d.target;
            target.BeginDraw();
            target.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            let (shell_bg, shell_border, card_bg, card_border, text_pri, text_mut, sel_bg, hov_bg, accent) =
                if dark {
                    (
                        rgba(26, 28, 34, 0.78),
                        rgba(255, 255, 255, 0.14),
                        rgba(38, 41, 50, 0.90),
                        rgba(96, 205, 255, 0.45),
                        rgba(244, 246, 250, 1.0),
                        rgba(160, 168, 182, 1.0),
                        rgba(96, 205, 255, 0.16),
                        rgba(255, 255, 255, 0.06),
                        rgba(96, 205, 255, 1.0),
                    )
                } else {
                    (
                        rgba(249, 250, 252, 0.72),
                        rgba(0, 0, 0, 0.10),
                        rgba(255, 255, 255, 0.92),
                        rgba(0, 103, 192, 0.35),
                        rgba(22, 24, 29, 1.0),
                        rgba(98, 104, 116, 1.0),
                        rgba(0, 103, 192, 0.11),
                        rgba(0, 0, 0, 0.045),
                        rgba(0, 103, 192, 1.0),
                    )
                };

            let Ok(b_shell) = target.CreateSolidColorBrush(&shell_bg, None) else {
                let _ = target.EndDraw(None, None);
                self.d2d = Some(d2d);
                return;
            };
            let Ok(b_shell_border) = target.CreateSolidColorBrush(&shell_border, None) else {
                let _ = target.EndDraw(None, None);
                self.d2d = Some(d2d);
                return;
            };
            let Ok(b_card) = target.CreateSolidColorBrush(&card_bg, None) else {
                let _ = target.EndDraw(None, None);
                self.d2d = Some(d2d);
                return;
            };
            let Ok(b_card_border) = target.CreateSolidColorBrush(&card_border, None) else {
                let _ = target.EndDraw(None, None);
                self.d2d = Some(d2d);
                return;
            };
            let Ok(b_pri) = target.CreateSolidColorBrush(&text_pri, None) else {
                let _ = target.EndDraw(None, None);
                self.d2d = Some(d2d);
                return;
            };
            let Ok(b_mut) = target.CreateSolidColorBrush(&text_mut, None) else {
                let _ = target.EndDraw(None, None);
                self.d2d = Some(d2d);
                return;
            };
            let Ok(b_sel) = target.CreateSolidColorBrush(&sel_bg, None) else {
                let _ = target.EndDraw(None, None);
                self.d2d = Some(d2d);
                return;
            };
            let Ok(b_hov) = target.CreateSolidColorBrush(&hov_bg, None) else {
                let _ = target.EndDraw(None, None);
                self.d2d = Some(d2d);
                return;
            };
            let Ok(b_acc) = target.CreateSolidColorBrush(&accent, None) else {
                let _ = target.EndDraw(None, None);
                self.d2d = Some(d2d);
                return;
            };
            let Ok(b_green) = target.CreateSolidColorBrush(&rgba(16, 185, 129, 0.95), None) else {
                let _ = target.EndDraw(None, None);
                self.d2d = Some(d2d);
                return;
            };
            let Ok(b_red) = target.CreateSolidColorBrush(&rgba(220, 38, 38, 0.92), None) else {
                let _ = target.EndDraw(None, None);
                self.d2d = Some(d2d);
                return;
            };

            // 1. Frosted outer shell
            let outer_rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 0.5,
                    top: 0.5,
                    right: w_dip - 0.5,
                    bottom: h_dip - 0.5,
                },
                radiusX: 14.0,
                radiusY: 14.0,
            };
            target.FillRoundedRectangle(&outer_rr, &b_shell);
            target.DrawRoundedRectangle(&outer_rr, &b_shell_border, 1.0, None);

            // 2. Elevated search card
            let search_rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: PAD_X,
                    top: PAD_Y,
                    right: w_dip - PAD_X,
                    bottom: PAD_Y + SEARCH_H,
                },
                radiusX: 12.0,
                radiusY: 12.0,
            };
            target.FillRoundedRectangle(&search_rr, &b_card);
            target.DrawRoundedRectangle(&search_rr, &b_card_border, 1.0, None);

            let left_pill_label: Option<String> = if self.inline_edit.is_some() {
                Some("EDIT".to_string())
            } else {
                match &self.view_mode {
                    ViewMode::Search => kw.clone(),
                    ViewMode::Hub(HubTab::General) => Some("SET".to_string()),
                    ViewMode::Hub(HubTab::Plugins) | ViewMode::PluginDetail(_) => Some("PLG".to_string()),
                    ViewMode::Hub(HubTab::Guide) => Some("GUIDE".to_string()),
                    ViewMode::Hub(HubTab::Store) => Some("STORE".to_string()),
                    ViewMode::ContextMenu => Some("ACT".to_string()),
                    ViewMode::History => Some("HIST".to_string()),
                }
            };

            if let Some(ref pill_txt) = left_pill_label {
                let pill_rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: PAD_X + 10.0,
                        top: PAD_Y + 11.0,
                        right: PAD_X + 66.0,
                        bottom: PAD_Y + SEARCH_H - 11.0,
                    },
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                target.FillRoundedRectangle(&pill_rr, &b_sel);
                let pw = to_wide(pill_txt);
                target.DrawText(
                    &pw[..pw.len() - 1],
                    &d2d.fmt_badge,
                    &pill_rr.rect,
                    &b_acc,
                    Default::default(),
                    Default::default(),
                );
            } else {
                let cx = PAD_X + 22.0;
                let cy = PAD_Y + SEARCH_H / 2.0 - 1.0;
                target.DrawEllipse(
                    &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy },
                        radiusX: 6.5,
                        radiusY: 6.5,
                    },
                    &b_mut,
                    1.7,
                    None,
                );
                target.DrawLine(
                    D2D_POINT_2F { x: cx + 4.7, y: cy + 4.7 },
                    D2D_POINT_2F { x: cx + 9.5, y: cy + 9.5 },
                    &b_mut,
                    1.7,
                    None,
                );
            }

            let ev_ok = matches!(self.everything_status, EverythingStatus::Connected { .. });
            let dot_brush = if ev_ok { &b_green } else { &b_red };
            target.FillEllipse(
                &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: w_dip - PAD_X - if show_clock { 84.0 } else { 14.0 },
                        y: PAD_Y + SEARCH_H / 2.0,
                    },
                    radiusX: 3.5,
                    radiusY: 3.5,
                },
                dot_brush,
            );
            if show_clock {
                let now_str = chrono::Local::now().format("%I:%M %p").to_string();
                let now_w = to_wide(&now_str);
                target.DrawText(
                    &now_w[..now_w.len() - 1],
                    &d2d.fmt_small,
                    &D2D_RECT_F {
                        left: w_dip - PAD_X - 80.0,
                        top: PAD_Y,
                        right: w_dip - PAD_X - 12.0,
                        bottom: PAD_Y + SEARCH_H,
                    },
                    &b_mut,
                    Default::default(),
                    Default::default(),
                );
            }

            let body_top = PAD_Y + SEARCH_H + 10.0;
            if show_mc {
                let card_rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: PAD_X,
                        top: body_top,
                        right: w_dip - PAD_X,
                        bottom: body_top + MEDIA_CARD_H,
                    },
                    radiusX: 12.0,
                    radiusY: 12.0,
                };
                target.FillRoundedRectangle(&card_rr, &b_card);
                target.DrawRoundedRectangle(&card_rr, &b_shell_border, 1.0, None);

                let art_rect = D2D_RECT_F {
                    left: PAD_X + 14.0,
                    top: body_top + 14.0,
                    right: PAD_X + 74.0,
                    bottom: body_top + 74.0,
                };
                let mut drew_art = false;
                if let Some(ref np) = now_playing {
                    if let Some(Some(bmp)) = d2d.bitmaps.get(&np.art_key) {
                        target.DrawBitmap(
                            bmp,
                            Some(&art_rect),
                            1.0,
                            windows::Win32::Graphics::Direct2D::D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                        drew_art = true;
                    }
                }
                if !drew_art {
                    let art_rr = D2D1_ROUNDED_RECT {
                        rect: art_rect,
                        radiusX: 10.0,
                        radiusY: 10.0,
                    };
                    target.FillRoundedRectangle(&art_rr, &b_sel);
                    target.DrawRoundedRectangle(&art_rr, &b_shell_border, 1.0, None);
                    // Centered 3-bar vector equalizer icon
                    let cx = (art_rect.left + art_rect.right) / 2.0;
                    let cy = (art_rect.top + art_rect.bottom) / 2.0;
                    let bars = [(-8.0_f32, 10.0_f32), (0.0, 18.0), (8.0, 13.0)];
                    let eq_brush: &ID2D1Brush = if now_playing.as_ref().map(|n| n.is_playing).unwrap_or(false) {
                        &b_acc
                    } else {
                        &b_mut
                    };
                    for (dx, bh) in bars {
                        let bar_rr = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: cx + dx - 2.2,
                                top: cy - bh / 2.0,
                                right: cx + dx + 2.2,
                                bottom: cy + bh / 2.0,
                            },
                            radiusX: 2.0,
                            radiusY: 2.0,
                        };
                        target.FillRoundedRectangle(&bar_rr, eq_brush);
                    }
                }

                let text_left = PAD_X + 88.0;
                let text_right = w_dip - PAD_X - 182.0;
                let (m_title, m_sub, m_status, m_playing) = match &now_playing {
                    Some(np) => {
                        let sub = if !np.artist.is_empty() && !np.album.is_empty() {
                            format!("{}  •  {}", np.artist, np.album)
                        } else if !np.artist.is_empty() {
                            np.artist.clone()
                        } else if !np.album.is_empty() {
                            np.album.clone()
                        } else {
                            np.app_name.clone()
                        };
                        let st = if np.is_playing {
                            format!("Playing  •  {}", np.app_name)
                        } else {
                            format!("Paused  •  {}", np.app_name)
                        };
                        (np.title.clone(), sub, st, np.is_playing)
                    }
                    None => (
                        "No Active Media".to_string(),
                        "Play audio or video in Spotify, Chrome, or Edge".to_string(),
                        "Idle".to_string(),
                        false,
                    ),
                };

                let tw = to_wide(&m_title);
                target.DrawText(
                    &tw[..tw.len() - 1],
                    &d2d.fmt_title,
                    &D2D_RECT_F {
                        left: text_left,
                        top: body_top + 13.0,
                        right: text_right,
                        bottom: body_top + 35.0,
                    },
                    &b_pri,
                    Default::default(),
                    Default::default(),
                );
                let sw = to_wide(&m_sub);
                target.DrawText(
                    &sw[..sw.len() - 1],
                    &d2d.fmt_sub,
                    &D2D_RECT_F {
                        left: text_left,
                        top: body_top + 36.0,
                        right: text_right,
                        bottom: body_top + 54.0,
                    },
                    &b_mut,
                    Default::default(),
                    Default::default(),
                );
                // Left-aligned status dot + text under subtitle
                let dot_cx = text_left + 4.0;
                let dot_cy = body_top + 65.0;
                target.FillEllipse(
                    &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: dot_cx, y: dot_cy },
                        radiusX: 3.5,
                        radiusY: 3.5,
                    },
                    if m_playing { &b_green } else { &b_mut },
                );
                let st_w = to_wide(&m_status);
                target.DrawText(
                    &st_w[..st_w.len() - 1],
                    &d2d.fmt_sub,
                    &D2D_RECT_F {
                        left: text_left + 13.0,
                        top: body_top + 56.0,
                        right: text_right,
                        bottom: body_top + 74.0,
                    },
                    if m_playing { &b_green } else { &b_mut },
                    Default::default(),
                    Default::default(),
                );

                // Crisp vector transport buttons (Prev, Play/Pause, Next, Mute)
                let fill_tri = |p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), brush: &ID2D1Brush| {
                    if let Ok(geo) = d2d.d2d_factory.CreatePathGeometry() {
                        if let Ok(sink) = geo.Open() {
                            sink.BeginFigure(D2D_POINT_2F { x: p0.0, y: p0.1 }, D2D1_FIGURE_BEGIN_FILLED);
                            sink.AddLine(D2D_POINT_2F { x: p1.0, y: p1.1 });
                            sink.AddLine(D2D_POINT_2F { x: p2.0, y: p2.1 });
                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                            let _ = sink.Close();
                            target.FillGeometry(&geo, brush, None);
                        }
                    }
                };

                for bi in 0..4 {
                    let br = self.media_card_button_rect(bi);
                    let is_hov = self.hovered_media_btn == Some(bi);
                    let brr = D2D1_ROUNDED_RECT {
                        rect: br,
                        radiusX: 16.0,
                        radiusY: 16.0,
                    };
                    let fill: &ID2D1Brush = if bi == 1 {
                        if is_hov { &b_acc } else { &b_sel }
                    } else if is_hov {
                        &b_sel
                    } else {
                        &b_hov
                    };
                    target.FillRoundedRectangle(&brr, fill);
                    target.DrawRoundedRectangle(&brr, &b_shell_border, 0.9, None);

                    let fg_white = if bi == 1 && is_hov {
                        target
                            .CreateSolidColorBrush(&rgba(255, 255, 255, 1.0), None)
                            .ok()
                    } else {
                        None
                    };
                    let fg: &ID2D1Brush = fg_white.as_ref().map(|b| b as &ID2D1Brush).unwrap_or(&b_pri);
                    let cx = (br.left + br.right) / 2.0;
                    let cy = (br.top + br.bottom) / 2.0;

                    match bi {
                        0 => {
                            // Previous: vertical bar + left-pointing triangle
                            target.FillRectangle(
                                &D2D_RECT_F { left: cx - 5.5, top: cy - 5.0, right: cx - 3.7, bottom: cy + 5.0 },
                                fg,
                            );
                            fill_tri((cx + 5.0, cy - 5.0), (cx + 5.0, cy + 5.0), (cx - 2.5, cy), fg);
                        }
                        1 => {
                            if m_playing {
                                // Pause: two vertical bars
                                target.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: cx - 4.5, top: cy - 5.5, right: cx - 1.5, bottom: cy + 5.5 },
                                        radiusX: 1.0,
                                        radiusY: 1.0,
                                    },
                                    fg,
                                );
                                target.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: cx + 1.5, top: cy - 5.5, right: cx + 4.5, bottom: cy + 5.5 },
                                        radiusX: 1.0,
                                        radiusY: 1.0,
                                    },
                                    fg,
                                );
                            } else {
                                // Play: centered right-pointing triangle
                                fill_tri((cx - 3.5, cy - 6.0), (cx - 3.5, cy + 6.0), (cx + 6.0, cy), fg);
                            }
                        }
                        2 => {
                            // Next: right-pointing triangle + vertical bar
                            fill_tri((cx - 5.0, cy - 5.0), (cx - 5.0, cy + 5.0), (cx + 2.5, cy), fg);
                            target.FillRectangle(
                                &D2D_RECT_F { left: cx + 3.7, top: cy - 5.0, right: cx + 5.5, bottom: cy + 5.0 },
                                fg,
                            );
                        }
                        _ => {
                            // Speaker + X (Mute)
                            target.FillRectangle(
                                &D2D_RECT_F { left: cx - 6.0, top: cy - 2.5, right: cx - 3.0, bottom: cy + 2.5 },
                                fg,
                            );
                            fill_tri((cx - 3.0, cy - 2.5), (cx - 3.0, cy + 2.5), (cx + 1.5, cy - 5.5), fg);
                            fill_tri((cx - 3.0, cy + 2.5), (cx + 1.5, cy - 5.5), (cx + 1.5, cy + 5.5), fg);
                            target.DrawLine(
                                D2D_POINT_2F { x: cx + 3.5, y: cy - 2.8 },
                                D2D_POINT_2F { x: cx + 7.5, y: cy + 2.8 },
                                fg,
                                1.5,
                                None,
                            );
                            target.DrawLine(
                                D2D_POINT_2F { x: cx + 7.5, y: cy - 2.8 },
                                D2D_POINT_2F { x: cx + 3.5, y: cy + 2.8 },
                                fg,
                                1.5,
                                None,
                            );
                        }
                    }
                }
            }

            let results_top = self.search_results_top_dip();
            match &self.view_mode {
                ViewMode::Search if visible_n > 0 => {
                    if let Some(hov) = self.hovered_idx {
                        if hov < visible_n && hov != self.selected_idx {
                            let ry = results_top + (hov as f32) * (ROW_H + ROW_GAP);
                            let r_rr = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: PAD_X,
                                    top: ry,
                                    right: w_dip - PAD_X,
                                    bottom: ry + ROW_H,
                                },
                                radiusX: 10.0,
                                radiusY: 10.0,
                            };
                            target.FillRoundedRectangle(&r_rr, &b_hov);
                        }
                    }

                    let sel_y = results_top + self.anim_sel_y;
                    let sel_rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: PAD_X,
                            top: sel_y,
                            right: w_dip - PAD_X,
                            bottom: sel_y + ROW_H,
                        },
                        radiusX: 10.0,
                        radiusY: 10.0,
                    };
                    target.FillRoundedRectangle(&sel_rr, &b_sel);
                    let pill = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: PAD_X + 3.0,
                            top: sel_y + 11.0,
                            right: PAD_X + 7.0,
                            bottom: sel_y + ROW_H - 11.0,
                        },
                        radiusX: 2.0,
                        radiusY: 2.0,
                    };
                    target.FillRoundedRectangle(&pill, &b_acc);

                    for i in 0..visible_n {
                        let res = &self.results[i];
                        let ry = results_top + (i as f32) * (ROW_H + ROW_GAP);
                        let icon_rect = D2D_RECT_F {
                            left: PAD_X + 16.0,
                            top: ry + 12.0,
                            right: PAD_X + 48.0,
                            bottom: ry + 44.0,
                        };

                        let mut drew_bmp = false;
                        if let Some(ref p) = res.icon_path {
                            if let Some(hex) = p.strip_prefix("swatch:#") {
                                if let Some((sr, sg, sb)) = crate::plugins::color_picker::parse_color(hex) {
                                    if let Ok(b_sw) = target.CreateSolidColorBrush(&rgba(sr, sg, sb, 1.0), None) {
                                        let sw_rr = D2D1_ROUNDED_RECT {
                                            rect: icon_rect,
                                            radiusX: 8.0,
                                            radiusY: 8.0,
                                        };
                                        target.FillRoundedRectangle(&sw_rr, &b_sw);
                                        target.DrawRoundedRectangle(&sw_rr, &b_shell_border, 1.0, None);
                                        drew_bmp = true;
                                    }
                                }
                            } else if let Some(Some(bmp)) = d2d.bitmaps.get(p) {
                                target.DrawBitmap(
                                    bmp,
                                    Some(&icon_rect),
                                    1.0,
                                    windows::Win32::Graphics::Direct2D::D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                    None,
                                );
                                drew_bmp = true;
                            }
                        }
                        if !drew_bmp {
                            let svg_rect = D2D_RECT_F {
                                left: icon_rect.left + 4.0,
                                top: icon_rect.top + 4.0,
                                right: icon_rect.right - 4.0,
                                bottom: icon_rect.bottom - 4.0,
                            };
                            let shapes = crate::svg_icons::svg_registry()
                                .shapes_for_plugin(&res.plugin_id, res.is_folder);
                            let icon_brush: &ID2D1Brush = if i == self.selected_idx {
                                &b_acc
                            } else {
                                &b_pri
                            };
                            crate::svg_icons::draw_svg_shapes(
                                target,
                                &d2d.d2d_factory,
                                d2d.round_stroke.as_ref(),
                                shapes,
                                svg_rect,
                                icon_brush,
                            );
                        }

                        let text_left = PAD_X + 60.0;
                        let text_right = w_dip - PAD_X - 58.0;
                        let title_w = to_wide(&res.title);
                        target.DrawText(
                            &title_w[..title_w.len() - 1],
                            &d2d.fmt_title,
                            &D2D_RECT_F {
                                left: text_left,
                                top: ry + 8.0,
                                right: text_right,
                                bottom: ry + 29.0,
                            },
                            &b_pri,
                            Default::default(),
                            Default::default(),
                        );

                        let sub_w = to_wide(&res.subtitle);
                        target.DrawText(
                            &sub_w[..sub_w.len() - 1],
                            &d2d.fmt_sub,
                            &D2D_RECT_F {
                                left: text_left,
                                top: ry + 29.0,
                                right: text_right,
                                bottom: ry + 48.0,
                            },
                            &b_mut,
                            Default::default(),
                            Default::default(),
                        );

                        if i < 5 {
                            let hint_w = to_wide(&format!("Alt+{}", i + 1));
                            target.DrawText(
                                &hint_w[..hint_w.len() - 1],
                                &d2d.fmt_small,
                                &D2D_RECT_F {
                                    left: text_right,
                                    top: ry,
                                    right: w_dip - PAD_X - 12.0,
                                    bottom: ry + ROW_H,
                                },
                                if i == self.selected_idx { &b_acc } else { &b_mut },
                                Default::default(),
                                Default::default(),
                            );
                        }
                    }
                }
                ViewMode::ContextMenu => {
                    if let Some(res) = self.results.get(self.selected_idx) {
                        let hdr = to_wide(&format!("Actions — {}", res.title));
                        target.DrawText(
                            &hdr[..hdr.len() - 1],
                            &d2d.fmt_sub,
                            &D2D_RECT_F {
                                left: PAD_X + 6.0,
                                top: body_top,
                                right: w_dip - PAD_X,
                                bottom: body_top + 22.0,
                            },
                            &b_mut,
                            Default::default(),
                            Default::default(),
                        );
                        for (i, ca) in res.context_actions.iter().enumerate() {
                            let ry = body_top + 26.0 + (i as f32) * 40.0;
                            if i == self.context_idx {
                                let r_rr = D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F {
                                        left: PAD_X,
                                        top: ry,
                                        right: w_dip - PAD_X,
                                        bottom: ry + 36.0,
                                    },
                                    radiusX: 8.0,
                                    radiusY: 8.0,
                                };
                                target.FillRoundedRectangle(&r_rr, &b_sel);
                            }
                            let lbl_w = to_wide(&ca.label);
                            target.DrawText(
                                &lbl_w[..lbl_w.len() - 1],
                                &d2d.fmt_title,
                                &D2D_RECT_F {
                                    left: PAD_X + 12.0,
                                    top: ry,
                                    right: w_dip - PAD_X - 12.0,
                                    bottom: ry + 36.0,
                                },
                                &b_pri,
                                Default::default(),
                                Default::default(),
                            );
                        }
                    }
                }
                ViewMode::History => {
                    let hdr = to_wide("Recent Queries (Ctrl+H)");
                    target.DrawText(
                        &hdr[..hdr.len() - 1],
                        &d2d.fmt_sub,
                        &D2D_RECT_F {
                            left: PAD_X + 6.0,
                            top: body_top,
                            right: w_dip - PAD_X,
                            bottom: body_top + 22.0,
                        },
                        &b_mut,
                        Default::default(),
                        Default::default(),
                    );
                    for (i, h) in self.history.iter().take(7).enumerate() {
                        let ry = body_top + 26.0 + (i as f32) * 36.0;
                        if i == self.selected_idx {
                            let r_rr = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: PAD_X,
                                    top: ry,
                                    right: w_dip - PAD_X,
                                    bottom: ry + 32.0,
                                },
                                radiusX: 8.0,
                                radiusY: 8.0,
                            };
                            target.FillRoundedRectangle(&r_rr, &b_sel);
                        }
                        let hw = to_wide(h);
                        target.DrawText(
                            &hw[..hw.len() - 1],
                            &d2d.fmt_title,
                            &D2D_RECT_F {
                                left: PAD_X + 12.0,
                                top: ry,
                                right: w_dip - PAD_X - 12.0,
                                bottom: ry + 32.0,
                            },
                            &b_pri,
                            Default::default(),
                            Default::default(),
                        );
                    }
                }
                ViewMode::Hub(_) | ViewMode::PluginDetail(_) => {
                    let cur_tab = match self.view_mode {
                        ViewMode::Hub(t) => t,
                        ViewMode::PluginDetail(_) => HubTab::Plugins,
                        _ => HubTab::General,
                    };

                    let tabs = [
                        (HubTab::General, "General"),
                        (HubTab::Plugins, "Plugins Settings"),
                        (HubTab::Guide, "Plugins Guide"),
                        (HubTab::Store, "Flow Store"),
                    ];
                    let tab_w = (w_dip - PAD_X * 2.0 - 18.0) / 4.0;
                    for (idx, (t, label)) in tabs.iter().enumerate() {
                        let tx = PAD_X + (idx as f32) * (tab_w + 6.0);
                        let tr = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: tx,
                                top: body_top,
                                right: tx + tab_w,
                                bottom: body_top + HUB_TAB_H,
                            },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        let active = *t == cur_tab;
                        target.FillRoundedRectangle(&tr, if active { &b_sel } else { &b_hov });
                        if active {
                            target.DrawRoundedRectangle(&tr, &b_card_border, 1.0, None);
                        }
                        let lw = to_wide(label);
                        target.DrawText(
                            &lw[..lw.len() - 1],
                            &d2d.fmt_badge,
                            &tr.rect,
                            if active { &b_acc } else { &b_mut },
                            Default::default(),
                            Default::default(),
                        );
                    }

                    let list_top = body_top + HUB_TAB_H + 10.0;
                    if let Some((_, ref edit_lbl)) = self.inline_edit {
                        let banner = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: PAD_X,
                                top: list_top,
                                right: w_dip - PAD_X,
                                bottom: list_top + 44.0,
                            },
                            radiusX: 10.0,
                            radiusY: 10.0,
                        };
                        target.FillRoundedRectangle(&banner, &b_sel);
                        let msg = to_wide(&format!(
                            "Editing {} — Type in box above, Enter to Save, Esc to Cancel",
                            edit_lbl
                        ));
                        target.DrawText(
                            &msg[..msg.len() - 1],
                            &d2d.fmt_title,
                            &D2D_RECT_F {
                                left: PAD_X + 14.0,
                                top: list_top,
                                right: w_dip - PAD_X - 14.0,
                                bottom: list_top + 44.0,
                            },
                            &b_acc,
                            Default::default(),
                            Default::default(),
                        );
                    } else {
                        let total = hub_rows.len();
                        let start = self.scroll_offset.min(total);
                        let end = (start + MAX_HUB_ROWS).min(total);
                        for (vis_i, row_idx) in (start..end).enumerate() {
                            let row = &hub_rows[row_idx];
                            let ry = list_top + (vis_i as f32) * (HUB_ROW_H + HUB_ROW_GAP);
                            let is_sel = row_idx == self.selected_idx;
                            let is_hov = self.hovered_idx == Some(row_idx);

                            let rr = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: PAD_X,
                                    top: ry,
                                    right: w_dip - PAD_X,
                                    bottom: ry + HUB_ROW_H,
                                },
                                radiusX: 9.0,
                                radiusY: 9.0,
                            };
                            if is_sel {
                                target.FillRoundedRectangle(&rr, &b_sel);
                                let pill = D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F {
                                        left: PAD_X + 3.0,
                                        top: ry + 9.0,
                                        right: PAD_X + 6.5,
                                        bottom: ry + HUB_ROW_H - 9.0,
                                    },
                                    radiusX: 2.0,
                                    radiusY: 2.0,
                                };
                                target.FillRoundedRectangle(&pill, &b_acc);
                            } else if is_hov {
                                target.FillRoundedRectangle(&rr, &b_hov);
                            }

                            let text_left = PAD_X + 14.0;
                            let badge_left = w_dip - PAD_X - 88.0;
                            let tw = to_wide(&row.title);
                            target.DrawText(
                                &tw[..tw.len() - 1],
                                &d2d.fmt_title,
                                &D2D_RECT_F {
                                    left: text_left,
                                    top: ry + 5.0,
                                    right: badge_left - 8.0,
                                    bottom: ry + 25.0,
                                },
                                &b_pri,
                                Default::default(),
                                Default::default(),
                            );
                            let sw = to_wide(&row.subtitle);
                            target.DrawText(
                                &sw[..sw.len() - 1],
                                &d2d.fmt_sub,
                                &D2D_RECT_F {
                                    left: text_left,
                                    top: ry + 24.0,
                                    right: badge_left - 8.0,
                                    bottom: ry + 43.0,
                                },
                                &b_mut,
                                Default::default(),
                                Default::default(),
                            );

                            let badge_rr = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: badge_left,
                                    top: ry + 11.0,
                                    right: w_dip - PAD_X - 10.0,
                                    bottom: ry + HUB_ROW_H - 11.0,
                                },
                                radiusX: 6.0,
                                radiusY: 6.0,
                            };
                            target.FillRoundedRectangle(&badge_rr, &b_hov);
                            let b_txt_brush = match row.badge_kind {
                                1 => &b_acc,
                                2 => &b_green,
                                3 => &b_red,
                                _ => &b_mut,
                            };
                            let bw = to_wide(&row.badge_text);
                            target.DrawText(
                                &bw[..bw.len() - 1],
                                &d2d.fmt_badge,
                                &badge_rr.rect,
                                b_txt_brush,
                                Default::default(),
                                Default::default(),
                            );
                        }

                        let foot_y = h_dip - 24.0;
                        let left_foot = if let Some((ref msg, _)) = self.status_msg {
                            msg.clone()
                        } else {
                            "Tab Switch Tabs | Type to Filter | Enter Select | Esc Close".to_string()
                        };
                        let lfw = to_wide(&left_foot);
                        target.DrawText(
                            &lfw[..lfw.len() - 1],
                            &d2d.fmt_sub,
                            &D2D_RECT_F {
                                left: PAD_X + 6.0,
                                top: foot_y,
                                right: w_dip - PAD_X - 90.0,
                                bottom: h_dip - 4.0,
                            },
                            if self.status_msg.is_some() { &b_acc } else { &b_mut },
                            Default::default(),
                            Default::default(),
                        );

                        if total > 0 {
                            let cnt = to_wide(&format!("{} / {}", (self.selected_idx + 1).min(total), total));
                            target.DrawText(
                                &cnt[..cnt.len() - 1],
                                &d2d.fmt_small,
                                &D2D_RECT_F {
                                    left: w_dip - PAD_X - 88.0,
                                    top: foot_y,
                                    right: w_dip - PAD_X - 6.0,
                                    bottom: h_dip - 4.0,
                                },
                                &b_mut,
                                Default::default(),
                                Default::default(),
                            );
                        }
                    }
                }
                _ => {}
            }

            if self.view_mode == ViewMode::Search {
                if let Some((ref msg, _)) = self.status_msg {
                    let mw = to_wide(msg);
                    target.DrawText(
                        &mw[..mw.len() - 1],
                        &d2d.fmt_sub,
                        &D2D_RECT_F {
                            left: PAD_X + 8.0,
                            top: h_dip - 24.0,
                            right: w_dip - PAD_X - 8.0,
                            bottom: h_dip - 4.0,
                        },
                        &b_acc,
                        Default::default(),
                        Default::default(),
                    );
                }
            }

            let _ = target.EndDraw(None, None);
        }
        self.d2d = Some(d2d);
    }
}

fn get_edit_text(edit_hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(edit_hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(edit_hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}

fn is_ctrl_down() -> bool {
    unsafe { (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 }
}
fn is_alt_down() -> bool {
    unsafe { (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0 }
}
fn is_shift_down() -> bool {
    unsafe { (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 }
}

unsafe extern "system" fn edit_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid_subclass: usize,
    dw_ref_data: usize,
) -> LRESULT {
    let state_ptr = dw_ref_data as *mut LauncherState;

    if msg == WM_PAINT {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let mut buf_hdc = HDC::default();
        let hpaint = BeginBufferedPaint(hdc, &rc, BPBF_TOPDOWNDIB, None, &mut buf_hdc);
        if hpaint != 0 {
            let _ = DefSubclassProc(hwnd, WM_PAINT, WPARAM(buf_hdc.0 as usize), LPARAM(0));
            let _ = BufferedPaintSetAlpha(hpaint, Some(&rc), 255);
            let _ = EndBufferedPaint(hpaint, true);
        } else {
            let _ = DefSubclassProc(hwnd, WM_PAINT, WPARAM(hdc.0 as usize), LPARAM(0));
        }
        let _ = EndPaint(hwnd, &ps);
        return LRESULT(0);
    }

    if msg == WM_KEYDOWN && !state_ptr.is_null() {
        let state = &mut *state_ptr;
        let vk = wparam.0 as u16;
        let ctrl = is_ctrl_down();
        let alt = is_alt_down();
        let shift = is_shift_down();

        if state.inline_edit.is_some() {
            if vk == 0x0D {
                state.commit_inline_edit();
                return LRESULT(0);
            }
            if vk == 0x1B {
                state.inline_edit = None;
                state.set_edit_text_raw("");
                let _ = InvalidateRect(state.hwnd, None, false);
                return LRESULT(0);
            }
            return DefSubclassProc(hwnd, msg, wparam, lparam);
        }

        if vk == 0x1B {
            match &state.view_mode {
                ViewMode::PluginDetail(_) => state.open_hub(HubTab::Plugins),
                ViewMode::Search => state.hide_launcher(),
                _ => {
                    state.view_mode = ViewMode::Search;
                    state.set_edit_text_raw("");
                    state.sync_window_size_and_edit();
                    let _ = InvalidateRect(state.hwnd, None, false);
                }
            }
            return LRESULT(0);
        }

        if ctrl && vk == b'I' as u16 {
            if matches!(state.view_mode, ViewMode::Hub(_) | ViewMode::PluginDetail(_)) {
                state.view_mode = ViewMode::Search;
                state.set_edit_text_raw("");
                state.sync_window_size_and_edit();
                let _ = InvalidateRect(state.hwnd, None, false);
            } else {
                state.open_hub(HubTab::Plugins);
            }
            return LRESULT(0);
        }

        if ctrl && vk == b'G' as u16 {
            if state.view_mode == ViewMode::Hub(HubTab::Guide) {
                state.view_mode = ViewMode::Search;
                state.inline_edit = None;
                state.set_edit_text_raw("");
                state.sync_window_size_and_edit();
                let _ = InvalidateRect(state.hwnd, None, false);
            } else {
                state.open_hub(HubTab::Guide);
            }
            return LRESULT(0);
        }

        if ctrl && vk == b'H' as u16 {
            state.view_mode = if state.view_mode == ViewMode::History {
                ViewMode::Search
            } else {
                ViewMode::History
            };
            state.selected_idx = 0;
            state.sync_window_size_and_edit();
            let _ = InvalidateRect(state.hwnd, None, false);
            return LRESULT(0);
        }

        if ctrl && (vk == b'O' as u16 || vk == 0x0D) && state.view_mode == ViewMode::Search {
            if !state.results.is_empty()
                && !state.results[state.selected_idx].context_actions.is_empty()
            {
                state.view_mode = ViewMode::ContextMenu;
                state.context_idx = 0;
                state.sync_window_size_and_edit();
                let _ = InvalidateRect(state.hwnd, None, false);
            }
            return LRESULT(0);
        }

        if alt && (b'1' as u16..=b'5' as u16).contains(&vk) && state.view_mode == ViewMode::Search {
            let idx = (vk - b'1' as u16) as usize;
            if let Some(res) = state.results.get(idx).cloned() {
                state.execute_action_and_handle(res.action);
            }
            return LRESULT(0);
        }

        if vk == 0x09 && matches!(state.view_mode, ViewMode::Hub(_) | ViewMode::PluginDetail(_)) {
            let cur = match state.view_mode {
                ViewMode::Hub(t) => t,
                _ => HubTab::Plugins,
            };
            let order = [HubTab::General, HubTab::Plugins, HubTab::Guide, HubTab::Store];
            let idx = order.iter().position(|t| *t == cur).unwrap_or(0);
            let next = if shift {
                order[(idx + order.len() - 1) % order.len()]
            } else {
                order[(idx + 1) % order.len()]
            };
            state.open_hub(next);
            return LRESULT(0);
        }

        if vk == 0x28 || (vk == 0x09 && !shift) {
            match &state.view_mode {
                ViewMode::Search => {
                    let vis = state.results.len().min(state.max_results());
                    if vis > 0 {
                        state.selected_idx = (state.selected_idx + 1) % vis;
                        state.start_selection_anim();
                        let _ = InvalidateRect(state.hwnd, None, false);
                    }
                }
                ViewMode::ContextMenu => {
                    let len = state
                        .results
                        .get(state.selected_idx)
                        .map(|r| r.context_actions.len())
                        .unwrap_or(0);
                    if len > 0 {
                        state.context_idx = (state.context_idx + 1) % len;
                        let _ = InvalidateRect(state.hwnd, None, false);
                    }
                }
                ViewMode::History => {
                    let len = state.history.len().min(7);
                    if len > 0 {
                        state.selected_idx = (state.selected_idx + 1) % len;
                        let _ = InvalidateRect(state.hwnd, None, false);
                    }
                }
                ViewMode::Hub(_) | ViewMode::PluginDetail(_) => {
                    state.move_hub_selection(1);
                    let _ = InvalidateRect(state.hwnd, None, false);
                }
            }
            return LRESULT(0);
        }

        if vk == 0x26 || (vk == 0x09 && shift) {
            match &state.view_mode {
                ViewMode::Search => {
                    let vis = state.results.len().min(state.max_results());
                    if vis > 0 {
                        state.selected_idx = (state.selected_idx + vis - 1) % vis;
                        state.start_selection_anim();
                        let _ = InvalidateRect(state.hwnd, None, false);
                    }
                }
                ViewMode::ContextMenu => {
                    let len = state
                        .results
                        .get(state.selected_idx)
                        .map(|r| r.context_actions.len())
                        .unwrap_or(0);
                    if len > 0 {
                        state.context_idx = (state.context_idx + len - 1) % len;
                        let _ = InvalidateRect(state.hwnd, None, false);
                    }
                }
                ViewMode::History => {
                    let len = state.history.len().min(7);
                    if len > 0 {
                        state.selected_idx = (state.selected_idx + len - 1) % len;
                        let _ = InvalidateRect(state.hwnd, None, false);
                    }
                }
                ViewMode::Hub(_) | ViewMode::PluginDetail(_) => {
                    state.move_hub_selection(-1);
                    let _ = InvalidateRect(state.hwnd, None, false);
                }
            }
            return LRESULT(0);
        }

        if vk == 0x0D && !ctrl {
            match &state.view_mode {
                ViewMode::Search => {
                    if let Some(res) = state.results.get(state.selected_idx).cloned() {
                        state.execute_action_and_handle(res.action);
                    }
                }
                ViewMode::ContextMenu => {
                    if let Some(ca) = state
                        .results
                        .get(state.selected_idx)
                        .and_then(|r| r.context_actions.get(state.context_idx))
                        .cloned()
                    {
                        state.execute_action_and_handle(ca.action);
                    }
                }
                ViewMode::History => {
                    if let Some(h) = state.history.get(state.selected_idx).cloned() {
                        state.view_mode = ViewMode::Search;
                        state.set_query_text(&h);
                        state.sync_window_size_and_edit();
                    }
                }
                ViewMode::Hub(_) | ViewMode::PluginDetail(_) => {
                    let rows = state.build_hub_rows();
                    if let Some(row) = rows.get(state.selected_idx).cloned() {
                        state.execute_hub_row(row.action);
                    }
                }
            }
            return LRESULT(0);
        }

        if ctrl && vk == 0x08 {
            let txt = get_edit_text(hwnd);
            if !txt.is_empty() {
                let mut chars: Vec<char> = txt.chars().collect();
                while chars.last().map(|c| c.is_whitespace()).unwrap_or(false) {
                    chars.pop();
                }
                while chars.last().map(|c| !c.is_whitespace()).unwrap_or(false) {
                    chars.pop();
                }
                let new_txt: String = chars.into_iter().collect();
                state.set_query_text(&new_txt);
            }
            return LRESULT(0);
        }
    }

    if msg == WM_CHAR {
        let ch = wparam.0 as u32;
        if ch == 0x07 || ch == 0x09 || ch == 0x0D || ch == 0x0F || ch == 0x1B || ch == 0x7F {
            return LRESULT(0);
        }
    }

    DefSubclassProc(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return LRESULT(0);
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut LauncherState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;

    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => LRESULT(1),
        WM_SIZE => {
            let w = (lparam.0 & 0xFFFF) as u32;
            let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
            if let Some(d2d) = &mut state.d2d {
                let _ = d2d.target.Resize(&D2D_SIZE_U {
                    width: w.max(1),
                    height: h.max(1),
                });
            }
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wparam.0 as *mut _);
            SetBkMode(hdc, TRANSPARENT);
            if state.is_dark() {
                SetTextColor(hdc, COLORREF(0x00FAF6F4));
                LRESULT(state.edit_brush_dark.0 as isize)
            } else {
                SetTextColor(hdc, COLORREF(0x001D1816));
                LRESULT(state.edit_brush_light.0 as isize)
            }
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as usize;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            if id == EDIT_ID && code == EN_CHANGE {
                state.on_edit_changed();
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if matches!(state.view_mode, ViewMode::Hub(_) | ViewMode::PluginDetail(_)) {
                let delta = ((wparam.0 >> 16) as i16) as isize;
                if delta < 0 {
                    state.move_hub_selection(1);
                } else if delta > 0 {
                    state.move_hub_selection(-1);
                }
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x_dip = ((lparam.0 & 0xFFFF) as i16 as f32) / state.dpi_scale;
            let y_dip = (((lparam.0 >> 16) & 0xFFFF) as i16 as f32) / state.dpi_scale;
            let body_top = PAD_Y + SEARCH_H + 10.0;
            let results_top = state.search_results_top_dip();
            let mut new_media_btn = None;
            if state.show_media_card() {
                for bi in 0..4 {
                    let r = state.media_card_button_rect(bi);
                    if x_dip >= r.left && x_dip <= r.right && y_dip >= r.top && y_dip <= r.bottom {
                        new_media_btn = Some(bi);
                        break;
                    }
                }
            }
            let new_hov = match &state.view_mode {
                ViewMode::Search if y_dip >= results_top => {
                    let idx = ((y_dip - results_top) / (ROW_H + ROW_GAP)) as usize;
                    if idx < state.results.len().min(state.max_results()) {
                        Some(idx)
                    } else {
                        None
                    }
                }
                ViewMode::Hub(_) | ViewMode::PluginDetail(_) => {
                    let list_top = body_top + HUB_TAB_H + 10.0;
                    if y_dip >= list_top {
                        let vis = ((y_dip - list_top) / (HUB_ROW_H + HUB_ROW_GAP)) as usize;
                        if vis < MAX_HUB_ROWS {
                            Some(state.scroll_offset + vis)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if new_hov != state.hovered_idx || new_media_btn != state.hovered_media_btn {
                state.hovered_idx = new_hov;
                state.hovered_media_btn = new_media_btn;
                state.request_redraw();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x_dip = ((lparam.0 & 0xFFFF) as i16 as f32) / state.dpi_scale;
            let y_dip = (((lparam.0 >> 16) & 0xFFFF) as i16 as f32) / state.dpi_scale;
            let body_top = PAD_Y + SEARCH_H + 10.0;
            let results_top = state.search_results_top_dip();

            if state.show_media_card() {
                let cmds = [
                    crate::plugin::MediaCommand::Previous,
                    crate::plugin::MediaCommand::PlayPause,
                    crate::plugin::MediaCommand::Next,
                    crate::plugin::MediaCommand::Mute,
                ];
                for (bi, cmd) in cmds.iter().enumerate() {
                    let r = state.media_card_button_rect(bi);
                    if x_dip >= r.left && x_dip <= r.right && y_dip >= r.top && y_dip <= r.bottom {
                        let _ = crate::win_utils::send_media_key(cmd);
                        std::thread::sleep(std::time::Duration::from_millis(80));
                        state.now_playing = crate::plugins::media_control::get_now_playing(true);
                        state.request_redraw();
                        let _ = SetFocus(state.edit_hwnd);
                        return LRESULT(0);
                    }
                }
            }

            match &state.view_mode {
                ViewMode::Search if y_dip >= results_top => {
                    let idx = ((y_dip - results_top) / (ROW_H + ROW_GAP)) as usize;
                    if let Some(res) = state.results.get(idx).cloned() {
                        state.execute_action_and_handle(res.action);
                    }
                }
                ViewMode::Hub(_) | ViewMode::PluginDetail(_) => {
                    if y_dip >= body_top && y_dip <= body_top + HUB_TAB_H {
                        let tab_w = (state.window_width_dip() - PAD_X * 2.0 - 18.0) / 4.0;
                        let tabs = [HubTab::General, HubTab::Plugins, HubTab::Guide, HubTab::Store];
                        for (i, t) in tabs.iter().enumerate() {
                            let tx = PAD_X + (i as f32) * (tab_w + 6.0);
                            if x_dip >= tx && x_dip <= tx + tab_w {
                                state.open_hub(*t);
                                break;
                            }
                        }
                    } else {
                        let list_top = body_top + HUB_TAB_H + 10.0;
                        if y_dip >= list_top && state.inline_edit.is_none() {
                            let vis = ((y_dip - list_top) / (HUB_ROW_H + HUB_ROW_GAP)) as usize;
                            if vis < MAX_HUB_ROWS {
                                let row_idx = state.scroll_offset + vis;
                                let rows = state.build_hub_rows();
                                if let Some(row) = rows.get(row_idx).cloned() {
                                    state.selected_idx = row_idx;
                                    state.execute_hub_row(row.action);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            let _ = SetFocus(state.edit_hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_ANIM_ID {
                if !is_window_visible_native(hwnd) {
                    state.anim_active = false;
                    let _ = KillTimer(hwnd, TIMER_ANIM_ID);
                    return LRESULT(0);
                }
                let target_y = (state.selected_idx as f32) * (ROW_H + ROW_GAP);
                let diff = target_y - state.anim_sel_y;
                if diff.abs() < 0.6 {
                    state.anim_sel_y = target_y;
                    state.anim_active = false;
                    let _ = KillTimer(hwnd, TIMER_ANIM_ID);
                } else {
                    state.anim_sel_y += diff * 0.35;
                }
                state.request_redraw();
            }
            LRESULT(0)
        }
        WM_NEO_RESULTS => {
            let mut latest: Option<QueryResultMsg> = None;
            while let Ok(msg_res) = state.result_rx.try_recv() {
                if !state.ctx.query_gen.is_stale(msg_res.gen) {
                    latest = Some(msg_res);
                }
            }
            if let Some(msg_res) = latest {
                if !state.ctx.query_gen.is_stale(msg_res.gen)
                    && msg_res.query == state.query_text
                    && state.view_mode == ViewMode::Search
                {
                    if msg_res.is_partial
                        && msg_res.results.is_empty()
                        && !msg_res.query.trim().is_empty()
                    {
                        return LRESULT(0);
                    }
                    let max_vis = state.max_results();
                    let same_vis = state.results.len().min(max_vis)
                        == msg_res.results.len().min(max_vis)
                        && state
                            .results
                            .iter()
                            .take(max_vis)
                            .zip(msg_res.results.iter().take(max_vis))
                            .all(|(a, b)| {
                                a.id == b.id && a.title == b.title && a.subtitle == b.subtitle
                            });
                    state.results = msg_res.results;
                    if state.selected_idx >= state.results.len() {
                        state.selected_idx = 0;
                    }
                    state.anim_sel_y = (state.selected_idx as f32) * (ROW_H + ROW_GAP);
                    if !same_vis {
                        state.sync_window_size_and_edit();
                        state.request_redraw();
                    }
                }
            }
            LRESULT(0)
        }
        WM_NEO_STATUS => {
            let mut any = false;
            while let Ok((msg, should_reload)) = state.status_rx.try_recv() {
                any = true;
                if should_reload {
                    let cfg_snap = state.ctx.config.read().unwrap().clone();
                    state.registry.reload(&cfg_snap);
                }
                state.status_msg = Some((msg, Instant::now()));
                state.sync_window_size_and_edit();
            }
            if any {
                state.request_redraw();
            }
            LRESULT(0)
        }
        WM_NEO_COLOR_PICKED => {
            let packed = wparam.0;
            let r = ((packed >> 16) & 0xFF) as u8;
            let g = ((packed >> 8) & 0xFF) as u8;
            let b = (packed & 0xFF) as u8;
            let hex = format!("#{:02X}{:02X}{:02X}", r, g, b);
            state.view_mode = ViewMode::Search;
            state.status_msg = Some((format!("Copied {}", hex), Instant::now()));
            let w_px = (state.window_width_dip() * state.dpi_scale).round() as i32;
            state.last_shown = Instant::now();
            show_and_focus_window_native(hwnd, w_px);
            state.set_query_text(&format!("color {}", hex));
            let _ = SetFocus(state.edit_hwnd);
            state.request_redraw();
            LRESULT(0)
        }
        WM_CLIPBOARDUPDATE => {
            if let Ok(mut cb) = arboard::Clipboard::new() {
                if let Ok(txt) = cb.get_text() {
                    if txt != state.last_clipboard_text {
                        state.last_clipboard_text = txt.clone();
                        crate::plugins::clipboard_history::record_clipboard_text(
                            &state.ctx.caches,
                            txt,
                        );
                    }
                }
            }
            LRESULT(0)
        }
        WM_NEO_WAKE => {
            let toggle = wparam.0 == 1;
            if toggle && is_window_visible_native(hwnd) {
                state.hide_launcher();
            } else {
                state.everything_status = get_everything_status();
                let w_px = (state.window_width_dip() * state.dpi_scale).round() as i32;
                state.last_shown = Instant::now();
                show_and_focus_window_native(hwnd, w_px);
                let _ = SetFocus(state.edit_hwnd);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            let active_state = (wparam.0 & 0xFFFF) as u32;
            if active_state == WA_INACTIVE && is_window_visible_native(hwnd) {
                let hide_on_blur = state.ctx.config.read().unwrap().hide_on_blur;
                if hide_on_blur && state.last_shown.elapsed().as_millis() >= 250 {
                    state.inline_edit = None;
                    state.view_mode = ViewMode::Search;
                    state.hide_launcher();
                }
            }
            LRESULT(0)
        }
        WM_NEO_TRAY => {
            while let Ok(cmd) = state.tray_rx.try_recv() {
                let w_px = (state.window_width_dip() * state.dpi_scale).round() as i32;
                match cmd {
                    TrayCommand::Show => {
                        state.last_shown = Instant::now();
                        show_and_focus_window_native(hwnd, w_px);
                        let _ = SetFocus(state.edit_hwnd);
                    }
                    TrayCommand::Settings => {
                        state.open_hub(HubTab::Plugins);
                        state.last_shown = Instant::now();
                        show_and_focus_window_native(hwnd, w_px);
                        let _ = SetFocus(state.edit_hwnd);
                    }
                    TrayCommand::Guide => {
                        state.open_hub(HubTab::Guide);
                        state.last_shown = Instant::now();
                        show_and_focus_window_native(hwnd, w_px);
                        let _ = SetFocus(state.edit_hwnd);
                    }
                    TrayCommand::Store => {
                        state.open_hub(HubTab::Store);
                        state.last_shown = Instant::now();
                        show_and_focus_window_native(hwnd, w_px);
                        let _ = SetFocus(state.edit_hwnd);
                    }
                    TrayCommand::Reload => {
                        (state.reload_fn)();
                        let cfg_snap = state.ctx.config.read().unwrap().clone();
                        state.registry.reload(&cfg_snap);
                        state.everything_status = get_everything_status();
                    }
                    TrayCommand::Exit => PostQuitMessage(0),
                }
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            if is_window_visible_native(hwnd) {
                state.paint();
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = RemoveClipboardFormatListener(hwnd);
            let _ = KillTimer(hwnd, TIMER_ANIM_ID);
            crate::fl_compat::shutdown_all_plugin_processes();
            let _ = DeleteObject(state.edit_font);
            let _ = DeleteObject(state.edit_brush_light);
            let _ = DeleteObject(state.edit_brush_dark);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub fn run_native_ui(
    registry: Arc<PluginRegistry>,
    ctx: PluginContext,
    history: Vec<String>,
    tray_rx: Receiver<TrayCommand>,
    hotkey_label: String,
    reload_fn: Arc<dyn Fn() + Send + Sync>,
    on_hwnd_ready: impl FnOnce(isize),
) {
    let _ = find_everything_exe;
    unsafe {
        let _ = BufferedPaintInit();
        let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        let cls_name = to_wide("NeolauncherNativeWnd");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(main_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(cls_name.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let (query_tx, query_rx) = mpsc::channel::<QueryRequest>();
        let (result_tx, result_rx) = mpsc::channel::<QueryResultMsg>();
        let (status_tx, status_rx) = mpsc::channel::<(String, bool)>();

        let state = Box::new(LauncherState {
            hwnd: HWND::default(),
            edit_hwnd: HWND::default(),
            edit_font: HFONT::default(),
            edit_brush_light: CreateSolidBrush(COLORREF(0x00FFFFFF)),
            edit_brush_dark: CreateSolidBrush(COLORREF(0x00322926)),
            dpi_scale: 1.0,
            registry: registry.clone(),
            ctx: ctx.clone(),
            history,
            hotkey_label,
            reload_fn,
            query_tx,
            result_rx,
            tray_rx,
            status_tx,
            status_rx,
            query_text: String::new(),
            results: Vec::new(),
            selected_idx: 0,
            scroll_offset: 0,
            hovered_idx: None,
            hovered_media_btn: None,
            now_playing: None,
            view_mode: ViewMode::Search,
            inline_edit: None,
            context_idx: 0,
            status_msg: None,
            everything_status: get_everything_status(),
            anim_sel_y: 0.0,
            anim_active: false,
            d2d: None,
            current_height_dip: PAD_Y * 2.0 + SEARCH_H,
            last_shown: Instant::now(),
            last_edit_rect: (0, 0, 0, 0),
            last_rendered_empty: true,
            last_rendered_kw: None,
            last_clipboard_text: String::new(),
        });
        let state_ptr = Box::into_raw(state);

        let title = to_wide("Neolauncher");
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            PCWSTR(cls_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            680,
            70,
            None,
            None,
            hinst,
            Some(state_ptr as *const _),
        )
        .expect("CreateWindowExW");

        let _ = AddClipboardFormatListener(hwnd);

        let dpi = GetDpiForWindow(hwnd);
        let dpi_scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
        (*state_ptr).hwnd = hwnd;
        (*state_ptr).dpi_scale = dpi_scale;

        let w_px = ((*state_ptr).window_width_dip() * dpi_scale).round() as i32;
        let h_px = ((*state_ptr).current_height_dip * dpi_scale).round() as i32;
        let (sx, sy) = get_cursor_monitor_center(w_px, h_px);
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, sx, sy, w_px, h_px, SWP_NOZORDER);

        apply_win11_acrylic_frame(hwnd, (*state_ptr).is_dark());

        let edit_cls = to_wide("EDIT");
        let edit_hwnd = CreateWindowExW(
            Default::default(),
            PCWSTR(edit_cls.as_ptr()),
            PCWSTR::null(),
            WS_CHILD
                | WS_VISIBLE
                | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            0,
            0,
            100,
            24,
            hwnd,
            HMENU(EDIT_ID as *mut _),
            hinst,
            None,
        )
        .expect("Create EDIT");

        let font_name = to_wide("Segoe UI Variable Text");
        let font_h = -(18.0 * dpi_scale).round() as i32;
        let hfont = CreateFontW(
            font_h,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            0,
            0,
            CLEARTYPE_QUALITY.0 as u32,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            PCWSTR(font_name.as_ptr()),
        );
        SendMessageW(edit_hwnd, WM_SETFONT, WPARAM(hfont.0 as usize), LPARAM(1));
        let _ = SetWindowSubclass(edit_hwnd, Some(edit_subclass_proc), 1, state_ptr as usize);

        (*state_ptr).edit_hwnd = edit_hwnd;
        (*state_ptr).edit_font = hfont;
        (*state_ptr).layout_edit_control();

        let hwnd_raw = hwnd.0 as isize;
        std::thread::spawn(move || {
            let mut debouncer: DebounceCoalescer<QueryRequest> =
                DebounceCoalescer::new(DEBOUNCE_DELAY);
            loop {
                let next_input = if let Some(wait) = debouncer.time_until_ready(Instant::now()) {
                    if wait.is_zero() {
                        None
                    } else {
                        match query_rx.recv_timeout(wait) {
                            Ok(q) => Some(q),
                            Err(mpsc::RecvTimeoutError::Timeout) => None,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    }
                } else {
                    match query_rx.recv() {
                        Ok(q) => Some(q),
                        Err(_) => break,
                    }
                };

                if let Some(mut latest) = next_input {
                    while let Ok(newer) = query_rx.try_recv() {
                        latest = newer;
                    }
                    if ctx.query_gen.is_stale(latest.gen) {
                        debouncer.cancel();
                        continue;
                    }
                    if latest.text.trim().is_empty() {
                        debouncer.cancel();
                        if !ctx.query_gen.is_stale(latest.gen) {
                            let _ = result_tx.send(QueryResultMsg {
                                gen: latest.gen,
                                query: latest.text,
                                results: Vec::new(),
                                is_partial: false,
                            });
                            let _ = PostMessageW(
                                HWND(hwnd_raw as *mut _),
                                WM_NEO_RESULTS,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    } else {
                        if let Some(instant) =
                            registry.query_instant_cancellable(&latest.text, &ctx, latest.gen)
                        {
                            if !instant.is_empty() && !ctx.query_gen.is_stale(latest.gen) {
                                let _ = result_tx.send(QueryResultMsg {
                                    gen: latest.gen,
                                    query: latest.text.clone(),
                                    results: instant,
                                    is_partial: true,
                                });
                                let _ = PostMessageW(
                                    HWND(hwnd_raw as *mut _),
                                    WM_NEO_RESULTS,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                        }
                        if !ctx.query_gen.is_stale(latest.gen) {
                            debouncer.push(latest, Instant::now());
                        }
                    }
                    continue;
                }

                if let Some(ready_req) = debouncer.take_ready(Instant::now()) {
                    if ctx.query_gen.is_stale(ready_req.gen) {
                        continue;
                    }
                    if let Some(res) =
                        registry.query_cancellable(&ready_req.text, &ctx, ready_req.gen)
                    {
                        if !ctx.query_gen.is_stale(ready_req.gen) {
                            let _ = result_tx.send(QueryResultMsg {
                                gen: ready_req.gen,
                                query: ready_req.text,
                                results: res,
                                is_partial: false,
                            });
                            let _ = PostMessageW(
                                HWND(hwnd_raw as *mut _),
                                WM_NEO_RESULTS,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                }
            }
        });

        on_hwnd_ready(hwnd.0 as isize);

        show_and_focus_window_native(hwnd, w_px);
        let _ = SetFocus(edit_hwnd);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = Box::from_raw(state_ptr);
    }
}
