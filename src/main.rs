#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod everything;
mod fl_compat;
mod icons;
mod plugin;
mod plugins;
mod registry;
mod store;
mod svg_icons;
mod ui;
mod win_utils;

use crate::config::{load_history, Config};
use crate::everything::{get_everything_status, EverythingClient};
use crate::icons::IconCache;
use crate::plugin::{PluginContext, QueryGeneration, SharedCaches};
use crate::plugins::bookmarks::BookmarksPlugin;
use crate::plugins::clipboard_history::record_clipboard_text;
use crate::plugins::games_launcher::GamesLauncherPlugin;
use crate::plugins::program::ProgramPlugin;
use crate::plugins::uninstaller::UninstallerPlugin;
use crate::registry::PluginRegistry;
use crate::store::fetch_store_manifest;
use crate::ui::{run_native_ui, TrayCommand, WM_NEO_TRAY, WM_NEO_WAKE};
use crate::win_utils::{
    get_brightness, list_audio_playback_devices, to_wide,
};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{mpsc, Arc, RwLock};
use std::time::{Duration, Instant};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, TrayIconBuilder};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
    INFINITE,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

fn spawn_cache_warmers(
    caches: Arc<SharedCaches>,
    config: Arc<RwLock<Config>>,
    http: reqwest::Client,
    rt: tokio::runtime::Handle,
) {
    let c1 = caches.clone();
    std::thread::spawn(move || {
        let progs = ProgramPlugin::scan_programs();
        *c1.programs.write().unwrap() = progs;
    });

    let c2 = caches.clone();
    std::thread::spawn(move || {
        let bms = BookmarksPlugin::scan_bookmarks();
        *c2.bookmarks.write().unwrap() = bms;
    });

    let c3 = caches.clone();
    let cfg3 = config.clone();
    std::thread::spawn(move || {
        let steam_override = cfg3.read().unwrap().steam_path.clone();
        let games = GamesLauncherPlugin::scan_all_games(steam_override.as_deref());
        *c3.games.write().unwrap() = games;
    });

    let c4 = caches.clone();
    std::thread::spawn(move || {
        let unis = UninstallerPlugin::scan_uninstallers();
        *c4.uninstallers.write().unwrap() = unis;
    });

    let c5 = caches.clone();
    std::thread::spawn(move || {
        if let Some(b) = get_brightness() {
            *c5.current_brightness.write().unwrap() = Some(b);
        }
        let devs = list_audio_playback_devices();
        *c5.audio_devices.write().unwrap() = devs;
    });

    let c6 = caches.clone();
    std::thread::spawn(move || {
        if let Ok(list) = fetch_store_manifest(&http, &rt, false) {
            *c6.store_plugins.write().unwrap() = list;
        }
    });
}

fn build_tray_icon_rgba() -> Icon {
    let mut rgba = vec![0u8; 16 * 16 * 4];
    for y in 0..16 {
        for x in 0..16 {
            let idx = (y * 16 + x) * 4;
            let border = x == 0 || y == 0 || x == 15 || y == 15;
            let bolt = (x + y >= 13 && x + y <= 17 && y >= 2 && y <= 13)
                || (y == 7 && x >= 4 && x <= 11);
            if bolt {
                rgba[idx] = 255;
                rgba[idx + 1] = 255;
                rgba[idx + 2] = 255;
                rgba[idx + 3] = 255;
            } else if border {
                rgba[idx] = 0;
                rgba[idx + 1] = 103;
                rgba[idx + 2] = 192;
                rgba[idx + 3] = 255;
            } else {
                rgba[idx] = 18;
                rgba[idx + 1] = 24;
                rgba[idx + 2] = 38;
                rgba[idx + 3] = 255;
            }
        }
    }
    Icon::from_rgba(rgba, 16, 16).expect("valid tray icon")
}

fn acquire_single_instance() -> bool {
    let name = to_wide(r"Global\NeolauncherSingleInstance");
    unsafe {
        let handle = CreateMutexW(None, true, PCWSTR(name.as_ptr()));
        if handle.is_err() {
            return true;
        }
        GetLastError() != ERROR_ALREADY_EXISTS
    }
}

fn signal_existing_instance() {
    let ev_name = to_wide(r"Local\NeolauncherShowEvent");
    unsafe {
        if let Ok(h) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(ev_name.as_ptr())) {
            let _ = SetEvent(h);
        }
    }
}

fn spawn_show_event_listener(hwnd_slot: Arc<AtomicIsize>) {
    let ev_name = to_wide(r"Local\NeolauncherShowEvent");
    std::thread::spawn(move || unsafe {
        let Ok(h) = CreateEventW(None, false, false, PCWSTR(ev_name.as_ptr())) else {
            return;
        };
        loop {
            WaitForSingleObject(h, INFINITE);
            let raw = hwnd_slot.load(Ordering::Relaxed);
            if raw != 0 {
                let _ = PostMessageW(HWND(raw as *mut _), WM_NEO_WAKE, WPARAM(0), LPARAM(0));
            }
        }
    });
}

fn run_diag(registry: &PluginRegistry, ctx: &PluginContext, out_path: &str) {
    let t0 = Instant::now();
    *ctx.caches.programs.write().unwrap() = ProgramPlugin::scan_programs();
    *ctx.caches.bookmarks.write().unwrap() = BookmarksPlugin::scan_bookmarks();
    *ctx.caches.games.write().unwrap() = GamesLauncherPlugin::scan_all_games(None);
    *ctx.caches.uninstallers.write().unwrap() = UninstallerPlugin::scan_uninstallers();
    let index_ms = t0.elapsed().as_millis();

    let mut report = String::new();
    let store_count = fetch_store_manifest(&ctx.http, &ctx.rt, false)
        .map(|l| {
            let n = l.len();
            *ctx.caches.store_plugins.write().unwrap() = l;
            n
        })
        .unwrap_or(0);

    report.push_str(&format!(
        "Neolauncher v0.3.0 Diagnostics\nPlugins: {} | Flow Store Manifest: {} plugins\nCaches: {}ms (programs={}, bookmarks={}, games={}, uninstallers={})\n",
        registry.snapshot_metas().len(),
        store_count,
        index_ms,
        ctx.caches.programs.read().unwrap().len(),
        ctx.caches.bookmarks.read().unwrap().len(),
        ctx.caches.games.read().unwrap().len(),
        ctx.caches.uninstallers.read().unwrap().len(),
    ));

    let ev_status = get_everything_status();
    report.push_str(&format!("Everything Status: {:?}\n", ev_status));

    let ev_t0 = Instant::now();
    match ctx.everything.search("Everything.exe", 5, Duration::from_millis(1200)) {
        Ok(items) => {
            report.push_str(&format!(
                "Everything IPC Query ('Everything.exe'): {} results in {}ms\n",
                items.len(),
                ev_t0.elapsed().as_millis()
            ));
            for it in items.iter().take(5) {
                report.push_str(&format!(
                    "  - [{}] {} ({})\n",
                    if it.is_folder { "DIR" } else { "FILE" },
                    it.name,
                    it.full_path
                ));
            }
        }
        Err(st) => {
            report.push_str(&format!("Everything IPC Query Error: {:?}\n", st));
        }
    }

    // Test real .lnk shortcut icon extraction
    let progs = ctx.caches.programs.read().unwrap();
    let lnk_sample: Vec<_> = progs
        .iter()
        .filter(|p| p.path.to_lowercase().ends_with(".lnk"))
        .take(5)
        .collect();
    report.push_str("Sample Start Menu .lnk icon extractions:\n");
    for p in lnk_sample {
        let icon = ctx.icons.get_or_extract(&p.path, false);
        report.push_str(&format!(
            "  - {} -> {}\n",
            p.name,
            icon.map(|b| format!("{}x{} BGRA", b.width, b.height))
                .unwrap_or_else(|| "NONE".to_string())
        ));
    }

    let test_queries = [
        "2+2*10",
        "github.com",
        "g rust lang",
        "ev *.ini",
        "notepad",
        "lock",
        "> echo hi",
        "kill explorer",
        "b ",
        "s display",
        "? ",
        "pm ",
        "cb ",
        "ocr",
        "gl ",
        "mp cairo",
        "mc play",
        "ns 30m",
        "sb 75",
        "uni ",
        "pin ",
        "agy hello",
        "color #3b82f6",
        "guide ",
        "store calc",
    ];
    report.push_str("Plugin query smoke checks:\n");
    for q in test_queries {
        let res = registry.query(q, ctx);
        report.push_str(&format!("  {:<16} -> {} result(s)\n", format!("\"{}\"", q), res.len()));
    }

    let _ = std::fs::write(out_path, report);
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let args: Vec<String> = std::env::args().collect();
    let diag_path = args
        .windows(2)
        .find(|w| w[0] == "--diag")
        .map(|w| w[1].clone());

    if diag_path.is_none() && !acquire_single_instance() {
        signal_existing_instance();
        return;
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    let config = Arc::new(RwLock::new(Config::load_or_init()));
    let caches = Arc::new(SharedCaches::default());
    let icons = Arc::new(IconCache::new());
    let everything = EverythingClient::start();
    let http = reqwest::Client::builder()
        .user_agent("Neolauncher/0.2.0")
        .build()
        .expect("reqwest client");

    let ctx = PluginContext {
        config: config.clone(),
        caches: caches.clone(),
        icons,
        everything,
        http: http.clone(),
        rt: rt.handle().clone(),
        query_gen: QueryGeneration::new(),
    };

    let registry = Arc::new(PluginRegistry::new(&config.read().unwrap()));

    if let Some(out_path) = diag_path {
        run_diag(&registry, &ctx, &out_path);
        return;
    }

    spawn_cache_warmers(caches.clone(), config.clone(), http, rt.handle().clone());

    let hwnd_slot = Arc::new(AtomicIsize::new(0));
    spawn_show_event_listener(hwnd_slot.clone());

    // Global hotkey (Alt+Space, auto-fallback to Ctrl+Space if Alt+Space is already bound)
    let hotkey_manager = GlobalHotKeyManager::new().ok();
    let mut hotkey_label = "Alt+Space".to_string();
    let mut active_hotkey_id = 0u32;
    if let Some(ref mgr) = hotkey_manager {
        let hk_alt = HotKey::new(Some(Modifiers::ALT), Code::Space);
        if mgr.register(hk_alt).is_ok() {
            active_hotkey_id = hk_alt.id();
        } else {
            let hk_ctrl = HotKey::new(Some(Modifiers::CONTROL), Code::Space);
            if mgr.register(hk_ctrl).is_ok() {
                active_hotkey_id = hk_ctrl.id();
                hotkey_label = "Ctrl+Space (Alt+Space in use)".to_string();
            }
        }
    }

    let hk_hwnd_slot = hwnd_slot.clone();
    std::thread::spawn(move || {
        let receiver = GlobalHotKeyEvent::receiver();
        while let Ok(ev) = receiver.recv() {
            if ev.id == active_hotkey_id && ev.state == HotKeyState::Pressed {
                let raw = hk_hwnd_slot.load(Ordering::Relaxed);
                if raw != 0 {
                    unsafe {
                        let _ = PostMessageW(HWND(raw as *mut _), WM_NEO_WAKE, WPARAM(1), LPARAM(0));
                    }
                }
            }
        }
    });

    // System tray
    let tray_menu = Menu::new();
    let item_show = MenuItem::new("Show Neolauncher", true, None);
    let item_settings = MenuItem::new("Plugins Settings (Ctrl+I)", true, None);
    let item_guide = MenuItem::new("Plugins Guide (Ctrl+G)", true, None);
    let item_store = MenuItem::new("Flow Launcher Store", true, None);
    let item_reload = MenuItem::new("Reload Caches", true, None);
    let item_exit = MenuItem::new("Exit", true, None);
    let _ = tray_menu.append_items(&[
        &item_show,
        &item_settings,
        &item_guide,
        &item_store,
        &item_reload,
        &item_exit,
    ]);

    let _tray_icon = TrayIconBuilder::new()
        .with_menu(Box::new(tray_menu))
        .with_tooltip(format!("Neolauncher ({})", hotkey_label))
        .with_icon(build_tray_icon_rgba())
        .build()
        .ok();

    let (tray_tx, tray_rx) = mpsc::channel::<TrayCommand>();
    let id_show = item_show.id().clone();
    let id_settings = item_settings.id().clone();
    let id_guide = item_guide.id().clone();
    let id_store = item_store.id().clone();
    let id_reload = item_reload.id().clone();
    let id_exit = item_exit.id().clone();
    let tray_hwnd_slot = hwnd_slot.clone();
    std::thread::spawn(move || {
        let receiver = MenuEvent::receiver();
        while let Ok(ev) = receiver.recv() {
            let cmd = if ev.id == id_show {
                Some(TrayCommand::Show)
            } else if ev.id == id_settings {
                Some(TrayCommand::Settings)
            } else if ev.id == id_guide {
                Some(TrayCommand::Guide)
            } else if ev.id == id_store {
                Some(TrayCommand::Store)
            } else if ev.id == id_reload {
                Some(TrayCommand::Reload)
            } else if ev.id == id_exit {
                Some(TrayCommand::Exit)
            } else {
                None
            };
            if let Some(c) = cmd {
                let _ = tray_tx.send(c);
                let raw = tray_hwnd_slot.load(Ordering::Relaxed);
                if raw != 0 {
                    unsafe {
                        let _ = PostMessageW(HWND(raw as *mut _), WM_NEO_TRAY, WPARAM(0), LPARAM(0));
                    }
                }
            }
        }
    });

    let history = load_history();
    let reload_caches = caches.clone();
    let reload_cfg = config.clone();
    let reload_http = ctx.http.clone();
    let reload_rt = ctx.rt.clone();
    let reload_fn = Arc::new(move || {
        spawn_cache_warmers(
            reload_caches.clone(),
            reload_cfg.clone(),
            reload_http.clone(),
            reload_rt.clone(),
        );
    });

    run_native_ui(
        registry,
        ctx,
        history,
        tray_rx,
        hotkey_label,
        reload_fn,
        move |raw_hwnd| {
            hwnd_slot.store(raw_hwnd, Ordering::Relaxed);
        },
    );
    crate::fl_compat::shutdown_all_plugin_processes();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::everything::{encode_query2, parse_list2, EVERYTHING_IPC_FOLDER};
    use crate::plugin::Query;
    use crate::plugins::binance::parse_binance_query;
    use crate::plugins::bookmarks::parse_chromium_bookmarks_json;
    use crate::plugins::calculator::eval_expression;
    use crate::plugins::libre_translate::parse_translate_query;
    use crate::plugins::map_paste::build_google_maps_url;
    use crate::plugins::steam_search::{parse_acf_manifest, parse_vdf_kv};
    use crate::plugins::url::detect_url;
    use crate::plugins::web_search::build_search_url;

    #[test]
    fn test_all_25_native_plugins_registered() {
        let reg = PluginRegistry::new(&Config::default());
        assert!(reg.snapshot_metas().len() >= 25, "Expected at least 25 plugins");
    }

    #[test]
    fn test_query_parsing_no_midword_hijack() {
        let reg = PluginRegistry::new(&Config::default());
        let kws = reg.snapshot_keywords();
        assert_eq!(Query::parse("g", &kws).keyword, None);
        assert_eq!(Query::parse("git", &kws).keyword, None);
        assert_eq!(Query::parse("google", &kws).keyword, None);

        let q_g = Query::parse("g rust", &kws);
        assert_eq!(q_g.keyword.as_deref(), Some("g"));
        assert_eq!(q_g.search, "rust");

        let q_ev = Query::parse("ev Cargo.toml", &kws);
        assert_eq!(q_ev.keyword.as_deref(), Some("ev"));
        assert_eq!(q_ev.search, "Cargo.toml");

        let q_sh = Query::parse(">ipconfig", &kws);
        assert_eq!(q_sh.keyword.as_deref(), Some(">"));
        assert_eq!(q_sh.search, "ipconfig");
    }

    #[test]
    fn test_everything_ipc_encode_and_parse_list2() {
        let encoded = encode_query2(1234, "test.txt", 10, 17);
        assert!(encoded.len() > 28);
        assert_eq!(u32::from_le_bytes(encoded[0..4].try_into().unwrap()), 1234);

        // Synthesize a valid EVERYTHING_IPC_LIST2 payload with 1 folder item
        let mut list = Vec::new();
        list.extend_from_slice(&1u32.to_le_bytes()); // totitems
        list.extend_from_slice(&1u32.to_le_bytes()); // numitems
        list.extend_from_slice(&0u32.to_le_bytes()); // offset
        list.extend_from_slice(&EVERYTHING_IPC_FOLDER.to_le_bytes()); // flags
        list.extend_from_slice(&20u32.to_le_bytes()); // data_offset = 12 + 8 = 20

        let name = "Projects";
        let path = r"C:\Users\hsn";
        list.extend_from_slice(&(name.encode_utf16().count() as u32).to_le_bytes());
        for u in name.encode_utf16() {
            list.extend_from_slice(&u.to_le_bytes());
        }
        list.extend_from_slice(&0u16.to_le_bytes());

        list.extend_from_slice(&(path.encode_utf16().count() as u32).to_le_bytes());
        for u in path.encode_utf16() {
            list.extend_from_slice(&u.to_le_bytes());
        }
        list.extend_from_slice(&0u16.to_le_bytes());
        list.extend_from_slice(&u64::MAX.to_le_bytes()); // folder size unknown

        let parsed = parse_list2(&list);
        assert_eq!(parsed.len(), 1);
        assert!(parsed[0].is_folder);
        assert_eq!(parsed[0].name, "Projects");
        assert_eq!(parsed[0].full_path, r"C:\Users\hsn\Projects");
    }

    #[test]
    fn test_calculator_url_mappaste_steam_bookmarks() {
        assert_eq!(eval_expression("2+2*10").unwrap().0, "22");
        assert_eq!(eval_expression("0xFF").unwrap().0, "255");
        assert_eq!(detect_url("github.com").as_deref(), Some("https://github.com"));
        assert_eq!(
            build_search_url("https://github.com/search?q={q}", "rust"),
            "https://github.com/search?q=rust"
        );
        assert_eq!(
            build_google_maps_url("coffee", "Cairo", true, "map-paste"),
            "https://www.google.com/maps/search/?api=1&query=coffee%20Cairo&utm_source=map-paste"
        );
        assert_eq!(
            parse_acf_manifest("\"appid\" \"1091500\"\n\"name\" \"Cyberpunk 2077\""),
            Some(("1091500".to_string(), "Cyberpunk 2077".to_string()))
        );
        assert_eq!(parse_vdf_kv("\"path\" \"D:\\\\Steam\"", "path"), vec![r"D:\Steam"]);
        let bms = parse_chromium_bookmarks_json(
            r#"{"roots":{"bar":{"children":[{"type":"url","name":"Rust","url":"https://rust-lang.org"}]}}}"#,
            "Chrome",
        );
        assert_eq!(bms.len(), 1);
        assert_eq!(parse_binance_query("2.5 eth"), (2.5, "ETH".to_string()));
        assert_eq!(parse_translate_query("en-ar hi"), ("en", "ar", "hi"));
    }

    #[test]
    fn test_config_plugin_toggle() {
        let mut cfg = Config::default();
        assert!(cfg.hide_on_blur);
        assert!(cfg.is_plugin_enabled("abc"));
        assert!(!cfg.toggle_plugin("abc"));
        assert!(!cfg.is_plugin_enabled("abc"));
        assert!(cfg.toggle_plugin("abc"));
        assert!(cfg.is_plugin_enabled("abc"));

        cfg.set_plugin_keywords("9E3D73EA-6618-40B4-AA2A-60F6F60CDD15", vec!["crypto".to_string()]);
        let reg = PluginRegistry::new(&cfg);
        let kws = reg.snapshot_keywords();
        assert!(kws.iter().any(|k| k == "crypto"));
    }

    #[test]
    fn test_store_manifest_and_zip_flatten() {
        use crate::store::{extract_plugin_zip_bytes, is_store_language_compatible, StorePlugin};
        use std::io::Write;

        assert!(is_store_language_compatible("python"));
        assert!(is_store_language_compatible("Python_v2"));
        assert!(is_store_language_compatible("javascript"));
        assert!(is_store_language_compatible("typescript"));
        assert!(is_store_language_compatible("Executable"));
        assert!(!is_store_language_compatible("csharp"));

        let sample_json = r#"[{"ID":"1","Name":"Demo","Description":"Test","Author":"A","Version":"1.0.0","Language":"python","UrlDownload":"https://example.com/a.zip"}]"#;
        let parsed: Vec<StorePlugin> = serde_json::from_str(sample_json).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "Demo");

        // Build an in-memory zip with a single top-level wrapper folder
        let mut buf = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("Demo-1.0.0/plugin.json", opts).unwrap();
            zw.write_all(br#"{"ID":"1","Name":"Demo","Language":"python","ExecuteFileName":"main.py"}"#).unwrap();
            zw.finish().unwrap();
        }
        let temp_dest = std::env::temp_dir().join("neolauncher_zip_test");
        let extracted = extract_plugin_zip_bytes(&buf, &temp_dest).unwrap();
        assert!(extracted.join("plugin.json").is_file());
        let _ = std::fs::remove_dir_all(&temp_dest);
    }

    #[test]
    fn test_parse_uninstall_command() {
        assert_eq!(
            registry::parse_uninstall_command(r#""C:\Program Files\Foo\unins000.exe" /S"#),
            (
                r#"C:\Program Files\Foo\unins000.exe"#.to_string(),
                "/S".to_string()
            )
        );
        assert_eq!(
            registry::parse_uninstall_command("MsiExec.exe /X{1234-5678}"),
            ("MsiExec.exe".to_string(), "/X{1234-5678}".to_string())
        );
    }

    #[test]
    fn test_debounce_coalescer_delays_and_coalesces() {
        let mut debouncer = registry::DebounceCoalescer::new(Duration::from_millis(180));
        let t0 = Instant::now();
        debouncer.push("c".to_string(), t0);
        debouncer.push("ch".to_string(), t0 + Duration::from_millis(60));
        debouncer.push("chr".to_string(), t0 + Duration::from_millis(120));

        assert_eq!(
            debouncer.take_ready(t0 + Duration::from_millis(299)),
            None
        );
        assert_eq!(
            debouncer.take_ready(t0 + Duration::from_millis(300)),
            Some("chr".to_string())
        );
        assert_eq!(
            debouncer.take_ready(t0 + Duration::from_millis(500)),
            None
        );

        debouncer.push("cancelme".to_string(), t0 + Duration::from_millis(600));
        debouncer.cancel();
        assert_eq!(
            debouncer.take_ready(t0 + Duration::from_secs(2)),
            None
        );
    }

    #[test]
    fn test_instant_plugins_calculator_and_program() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let cfg = Arc::new(RwLock::new(Config::default()));
        let reg = PluginRegistry::new(&cfg.read().unwrap());
        let ctx = PluginContext {
            config: cfg,
            caches: Arc::new(SharedCaches::default()),
            icons: Arc::new(IconCache::new()),
            everything: EverythingClient::start(),
            http: reqwest::Client::new(),
            rt: rt.handle().clone(),
            query_gen: QueryGeneration::new(),
        };
        let instant = reg.query_instant("2+2*10", &ctx);
        assert_eq!(instant.len(), 1);
        assert_eq!(instant[0].title, "22");
    }

    #[test]
    fn test_query_generation_invalidates_older() {
        let gen_ctl = QueryGeneration::new();
        let g1 = gen_ctl.next();
        assert!(!gen_ctl.is_stale(g1));
        let g2 = gen_ctl.next();
        assert!(gen_ctl.is_stale(g1));
        assert!(!gen_ctl.is_stale(g2));
        assert_eq!(gen_ctl.current(), g2);
    }

    #[test]
    fn test_stale_query_cancels_remaining_plugins() {
        use crate::plugin::{Plugin, PluginMeta, SearchResult};
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct AdvanceGenPlugin;
        impl Plugin for AdvanceGenPlugin {
            fn meta(&self) -> PluginMeta {
                PluginMeta {
                    id: "test-adv-gen".to_string(),
                    name: "Advance".to_string(),
                    description: String::new(),
                    version: "1.0".to_string(),
                    keywords: vec!["*".to_string()],
                    builtin: true,
                    usage_example: String::new(),
                    plugin_dir: None,
                }
            }
            fn query(&self, _q: &Query, ctx: &PluginContext) -> Vec<SearchResult> {
                // Simulate a newer keystroke arriving mid-query
                ctx.query_gen.next();
                Vec::new()
            }
        }

        struct CountingPlugin(Arc<AtomicUsize>);
        impl Plugin for CountingPlugin {
            fn meta(&self) -> PluginMeta {
                PluginMeta {
                    id: "test-counting".to_string(),
                    name: "Counting".to_string(),
                    description: String::new(),
                    version: "1.0".to_string(),
                    keywords: vec!["*".to_string()],
                    builtin: true,
                    usage_example: String::new(),
                    plugin_dir: None,
                }
            }
            fn query(&self, _q: &Query, _ctx: &PluginContext) -> Vec<SearchResult> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Vec::new()
            }
        }

        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let cfg = Arc::new(RwLock::new(Config::default()));
        let count = Arc::new(AtomicUsize::new(0));
        let reg = PluginRegistry {
            plugins: RwLock::new(vec![
                Arc::new(AdvanceGenPlugin),
                Arc::new(CountingPlugin(count.clone())),
            ]),
            all_keywords: RwLock::new(Vec::new()),
        };
        let ctx = PluginContext {
            config: cfg,
            caches: Arc::new(SharedCaches::default()),
            icons: Arc::new(IconCache::new()),
            everything: EverythingClient::start(),
            http: reqwest::Client::new(),
            rt: rt.handle().clone(),
            query_gen: QueryGeneration::new(),
        };
        let gen_id = ctx.query_gen.next();
        let res = reg.query_cancellable("hello", &ctx, gen_id);
        assert!(res.is_none());
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn test_persistent_plugin_reuse_and_crash_disable() {
        use crate::fl_compat::PersistentPluginPool;
        let pool = PersistentPluginPool::with_idle_ttl(Duration::from_millis(200));
        let wd = std::env::temp_dir();

        // 1. Reuse same persistent process across multiple JSON-RPC calls
        let script = r#"while ($null -ne ($line = [Console]::In.ReadLine())) { Write-Output ('{"result":[{"Title":"' + $PID + '"}]}') }"#;
        let args = vec![
            "-NoProfile".to_string(),
            "-NonInteractive".to_string(),
            "-Command".to_string(),
            script.to_string(),
        ];
        let r1 = pool
            .invoke_command("ps-echo", "powershell.exe", &args, &wd, serde_json::json!({"method": "query", "parameters": ["a"]}))
            .expect("first call succeeds");
        let r2 = pool
            .invoke_command("ps-echo", "powershell.exe", &args, &wd, serde_json::json!({"method": "query", "parameters": ["b"]}))
            .expect("second call succeeds");
        let pid1 = r1["result"][0]["Title"].as_str().unwrap();
        let pid2 = r2["result"][0]["Title"].as_str().unwrap();
        assert_eq!(pid1, pid2, "persistent child process should be reused");
        assert!(pool.has_live_process("ps-echo"));

        // 2. Idle TTL kills the live process cleanly
        std::thread::sleep(Duration::from_millis(350));
        assert!(!pool.has_live_process("ps-echo"), "idle reaper should stop expired child");

        // 3. Crash once -> restart once; fail twice -> disable plugin
        let crash_args = vec!["/C".to_string(), "exit".to_string(), "1".to_string()];
        let c1 = pool.invoke_command("crash-test", "cmd.exe", &crash_args, &wd, serde_json::json!({"method": "query"}));
        assert!(c1.is_none());
        assert!(pool.is_disabled("crash-test"), "plugin should be disabled after failing twice");
        pool.shutdown_all();
    }

    #[test]
    fn test_pin_window_plugin_registered() {
        let cfg = Config::default();
        let reg = PluginRegistry::new(&cfg);
        let metas = reg.snapshot_metas();
        assert!(
            metas
                .iter()
                .any(|m| m.id == crate::plugins::pin_window::PIN_PLUGIN_ID
                    && m.keywords.iter().any(|k| k.eq_ignore_ascii_case("pin"))),
            "Pin to Top plugin should be registered with keyword 'pin'"
        );
        let kws = reg.snapshot_keywords();
        let q = Query::parse("PIN chrome", &kws);
        assert_eq!(q.keyword.as_deref(), Some("pin"));
        assert_eq!(q.search, "chrome");
    }

    #[test]
    fn test_antigravity_plugin_registered_and_query() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let cfg = Arc::new(RwLock::new(Config::default()));
        let reg = PluginRegistry::new(&cfg.read().unwrap());
        let ctx = PluginContext {
            config: cfg,
            caches: Arc::new(SharedCaches::default()),
            icons: Arc::new(IconCache::new()),
            everything: EverythingClient::start(),
            http: reqwest::Client::new(),
            rt: rt.handle().clone(),
            query_gen: QueryGeneration::new(),
        };
        let res = reg.query("agy fix build error", &ctx);
        assert_eq!(res.len(), 2);
        assert!(res[0].title.contains("Send to Antigravity: fix build error"));
        assert!(matches!(
            res[0].action,
            crate::plugin::ResultAction::SendToAntigravity { submit: true, .. }
        ));
    }

    #[test]
    fn test_color_picker_plugin() {
        use crate::plugins::color_picker::{parse_color, rgb_to_hsl, rgb_to_hsv};
        assert_eq!(parse_color("#3b82f6"), Some((59, 130, 246)));
        assert_eq!(parse_color("#f0a"), Some((255, 0, 170)));
        assert_eq!(parse_color("rgb(59, 130, 246)"), Some((59, 130, 246)));
        assert_eq!(parse_color("hsl(0, 100%, 50%)"), Some((255, 0, 0)));
        assert_eq!(rgb_to_hsl(255, 0, 0), (0, 100, 50));
        assert_eq!(rgb_to_hsv(255, 0, 0), (0, 100, 100));

        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let cfg = Arc::new(RwLock::new(Config::default()));
        let reg = PluginRegistry::new(&cfg.read().unwrap());
        let ctx = PluginContext {
            config: cfg,
            caches: Arc::new(SharedCaches::default()),
            icons: Arc::new(IconCache::new()),
            everything: EverythingClient::start(),
            http: reqwest::Client::new(),
            rt: rt.handle().clone(),
            query_gen: QueryGeneration::new(),
        };
        let res = reg.query_instant("cp #3b82f6", &ctx);
        assert_eq!(res.len(), 5);
        assert_eq!(res[0].title, "#3B82F6");
        assert_eq!(res[1].title, "rgb(59, 130, 246)");
    }

    #[test]
    fn test_svg_icon_set_unified_and_crisp_dpi() {
        use crate::svg_icons::{create_round_stroke_style, svg_registry, SvgShape};
        use windows::Win32::Graphics::Direct2D::{
            D2D1CreateFactory, ID2D1Factory, D2D1_FACTORY_TYPE_SINGLE_THREADED,
        };

        let reg = svg_registry();
        assert!(reg.embedded_count() >= 30, "expected >=30 embedded SVGs");

        // Verify every SVG follows unified spec and has zero text/letters
        for (name, src) in crate::svg_icons::EMBEDDED_SVGS {
            assert!(src.contains("viewBox=\"0 0 24 24\""), "{} missing 24x24 viewBox", name);
            assert!(src.contains("stroke=\"currentColor\""), "{} missing currentColor", name);
            assert!(src.contains("stroke-width=\"2\""), "{} missing 2px stroke", name);
            assert!(src.contains("stroke-linecap=\"round\""), "{} missing round cap", name);
            assert!(src.contains("stroke-linejoin=\"round\""), "{} missing round join", name);
            assert!(!src.contains("<text"), "{} must not contain <text>", name);
            assert!(!src.contains("<tspan"), "{} must not contain <tspan>", name);
            assert!(!crate::svg_icons::parse_svg_shapes(src).is_empty(), "{} has no shapes", name);
        }

        // Verify every registered built-in plugin maps to an icon, and unknown plugins use fallback
        let plugin_reg = PluginRegistry::new(&Config::default());
        for meta in plugin_reg.snapshot_metas() {
            assert!(
                !reg.shapes_for_plugin(&meta.id, false).is_empty(),
                "plugin {} missing SVG icon",
                meta.name
            );
        }
        assert!(!reg.shapes_for_plugin("unknown-plugin-id", false).is_empty());

        // Verify Direct2D vector geometry creation at 16, 24, 32 px and 125% / 150% DPI scaling
        let factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }.unwrap();
        let stroke = create_round_stroke_style(&factory);
        assert!(stroke.is_some());

        for base_px in [16.0_f32, 24.0, 32.0] {
            for dpi_scale in [1.0_f32, 1.25, 1.50] {
                let scaled = base_px * dpi_scale;
                let scale = scaled / 24.0;
                assert!(scale > 0.0);
                for (_, src) in crate::svg_icons::EMBEDDED_SVGS {
                    for shape in crate::svg_icons::parse_svg_shapes(src) {
                        if let SvgShape::Path(cmds) = shape {
                            let geo = unsafe { factory.CreatePathGeometry() }.unwrap();
                            let sink = unsafe { geo.Open() }.unwrap();
                            let mut open = false;
                            for cmd in cmds {
                                match cmd {
                                    crate::svg_icons::PathCmd::MoveTo(x, y) => {
                                        if open {
                                            unsafe { sink.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_OPEN) };
                                        }
                                        unsafe {
                                            sink.BeginFigure(
                                                windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F {
                                                    x: x * scale,
                                                    y: y * scale,
                                                },
                                                windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_BEGIN_HOLLOW,
                                            );
                                        }
                                        open = true;
                                    }
                                    crate::svg_icons::PathCmd::LineTo(x, y) if open => unsafe {
                                        sink.AddLine(windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F {
                                            x: x * scale,
                                            y: y * scale,
                                        });
                                    },
                                    crate::svg_icons::PathCmd::CubicTo(x1, y1, x2, y2, x, y) if open => unsafe {
                                        sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
                                            point1: windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F { x: x1 * scale, y: y1 * scale },
                                            point2: windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F { x: x2 * scale, y: y2 * scale },
                                            point3: windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F { x: x * scale, y: y * scale },
                                        });
                                    },
                                    crate::svg_icons::PathCmd::Close if open => {
                                        unsafe { sink.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_CLOSED) };
                                        open = false;
                                    }
                                    _ => {}
                                }
                            }
                            if open {
                                unsafe { sink.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_OPEN) };
                            }
                            unsafe { sink.Close() }.unwrap();
                        }
                    }
                }
            }
        }
    }
}
