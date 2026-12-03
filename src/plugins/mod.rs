pub mod antigravity;
pub mod audio_device;
pub mod binance;
pub mod bookmarks;
pub mod calculator;
pub mod clipboard_history;
pub mod color_picker;
pub mod explorer;
pub mod flow_ocr;
pub mod games_launcher;
pub mod libre_translate;
pub mod map_paste;
pub mod media_control;
pub mod no_sleep;
pub mod pin_window;
pub mod plugin_indicator;
pub mod plugins_manager;
pub mod process_killer;
pub mod program;
pub mod raindrop;
pub mod screen_brightness;
pub mod shell;
pub mod steam_search;
pub mod sys_commands;
pub mod uninstaller;
pub mod url;
pub mod web_search;
pub mod win_settings;

use crate::fl_compat::discover_external_flow_plugins;
use crate::plugin::{Plugin, PluginMeta};
use std::collections::HashSet;
use std::sync::Arc;

pub fn build_all_plugins() -> Vec<Arc<dyn Plugin>> {
    let mut base: Vec<Arc<dyn Plugin>> = vec![
        // Built-in 12
        Arc::new(program::ProgramPlugin),
        Arc::new(explorer::ExplorerPlugin),
        Arc::new(calculator::CalculatorPlugin),
        Arc::new(web_search::WebSearchPlugin),
        Arc::new(url::UrlPlugin),
        Arc::new(sys_commands::SysCommandsPlugin),
        Arc::new(shell::ShellPlugin),
        Arc::new(process_killer::ProcessKillerPlugin),
        Arc::new(bookmarks::BookmarksPlugin),
        Arc::new(win_settings::WinSettingsPlugin),
        // User-installed 13
        Arc::new(audio_device::AudioDevicePlugin),
        Arc::new(binance::BinancePlugin::new()),
        Arc::new(clipboard_history::ClipboardHistoryPlugin),
        Arc::new(flow_ocr::FlowOcrPlugin),
        Arc::new(raindrop::RaindropPlugin::new()),
        Arc::new(games_launcher::GamesLauncherPlugin),
        Arc::new(libre_translate::LibreTranslatePlugin),
        Arc::new(map_paste::MapPastePlugin),
        Arc::new(media_control::MediaControlPlugin),
        Arc::new(no_sleep::NoSleepPlugin),
        Arc::new(pin_window::PinWindowPlugin),
        Arc::new(antigravity::AntigravityPlugin),
        Arc::new(color_picker::ColorPickerPlugin),
        Arc::new(screen_brightness::ScreenBrightnessPlugin),
        Arc::new(steam_search::SteamSearchPlugin),
        Arc::new(uninstaller::UninstallerPlugin),
    ];

    let native_ids: HashSet<String> = base.iter().map(|p| p.meta().id).collect();
    base.extend(discover_external_flow_plugins(&native_ids));

    let mut catalog: Vec<PluginMeta> = base.iter().map(|p| p.meta()).collect();

    let ind_meta = PluginMeta {
        id: "6A122269676E40EB86EB543B945932B9".to_string(),
        name: "Plugin Indicator & Guide".to_string(),
        description: "List all plugins, keywords, and usage examples (? or guide)".to_string(),
        version: "0.3.0".to_string(),
        keywords: vec!["?".to_string(), "guide".to_string()],
        builtin: true,
        usage_example: "? | guide | guide everything".to_string(),
        plugin_dir: None,
    };
    let pm_meta = PluginMeta {
        id: "9f8f9b14-2518-4907-b211-35ab6290dee7".to_string(),
        name: "Plugins Manager & Store".to_string(),
        description: "Toggle plugins (pm <name>) or import from Flow Launcher Store (store <name>)".to_string(),
        version: "0.3.0".to_string(),
        keywords: vec!["pm".to_string(), "store".to_string()],
        builtin: true,
        usage_example: "pm | store calc | pm install accent".to_string(),
        plugin_dir: None,
    };
    catalog.push(ind_meta);
    catalog.push(pm_meta);

    base.push(Arc::new(plugin_indicator::PluginIndicatorPlugin {
        catalog: catalog.clone(),
    }));
    base.push(Arc::new(plugins_manager::PluginsManagerPlugin { catalog }));
    base
}
