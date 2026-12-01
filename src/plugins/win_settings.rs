use crate::plugin::{
    fuzzy_score, Plugin, PluginContext, PluginMeta, Query, ResultAction, SearchResult,
};

pub struct WinSettingsPlugin;

struct WinSettingItem {
    title: &'static str,
    uri: &'static str,
    category: &'static str,
}

const SETTINGS: &[WinSettingItem] = &[
    WinSettingItem { title: "Display", uri: "ms-settings:display", category: "System" },
    WinSettingItem { title: "Night light", uri: "ms-settings:nightlight", category: "System" },
    WinSettingItem { title: "Sound", uri: "ms-settings:sound", category: "System" },
    WinSettingItem { title: "Notifications", uri: "ms-settings:notifications", category: "System" },
    WinSettingItem { title: "Focus assist", uri: "ms-settings:quiethours", category: "System" },
    WinSettingItem { title: "Power & battery", uri: "ms-settings:powersleep", category: "System" },
    WinSettingItem { title: "Storage", uri: "ms-settings:storagesense", category: "System" },
    WinSettingItem { title: "Multitasking", uri: "ms-settings:multitasking", category: "System" },
    WinSettingItem { title: "Clipboard", uri: "ms-settings:clipboard", category: "System" },
    WinSettingItem { title: "Remote Desktop", uri: "ms-settings:remotedesktop", category: "System" },
    WinSettingItem { title: "About PC", uri: "ms-settings:about", category: "System" },
    WinSettingItem { title: "Bluetooth & devices", uri: "ms-settings:bluetooth", category: "Devices" },
    WinSettingItem { title: "Printers & scanners", uri: "ms-settings:printers", category: "Devices" },
    WinSettingItem { title: "Mouse", uri: "ms-settings:mousetouchpad", category: "Devices" },
    WinSettingItem { title: "Touchpad", uri: "ms-settings:devices-touchpad", category: "Devices" },
    WinSettingItem { title: "Typing", uri: "ms-settings:typing", category: "Devices" },
    WinSettingItem { title: "USB", uri: "ms-settings:usb", category: "Devices" },
    WinSettingItem { title: "Network & internet", uri: "ms-settings:network-status", category: "Network" },
    WinSettingItem { title: "Wi-Fi", uri: "ms-settings:network-wifi", category: "Network" },
    WinSettingItem { title: "Ethernet", uri: "ms-settings:network-ethernet", category: "Network" },
    WinSettingItem { title: "VPN", uri: "ms-settings:network-vpn", category: "Network" },
    WinSettingItem { title: "Proxy", uri: "ms-settings:network-proxy", category: "Network" },
    WinSettingItem { title: "Airplane mode", uri: "ms-settings:network-airplanemode", category: "Network" },
    WinSettingItem { title: "Mobile hotspot", uri: "ms-settings:network-mobilehotspot", category: "Network" },
    WinSettingItem { title: "Personalization", uri: "ms-settings:personalization", category: "Personalization" },
    WinSettingItem { title: "Background", uri: "ms-settings:personalization-background", category: "Personalization" },
    WinSettingItem { title: "Colors", uri: "ms-settings:colors", category: "Personalization" },
    WinSettingItem { title: "Themes", uri: "ms-settings:themes", category: "Personalization" },
    WinSettingItem { title: "Lock screen", uri: "ms-settings:lockscreen", category: "Personalization" },
    WinSettingItem { title: "Taskbar", uri: "ms-settings:taskbar", category: "Personalization" },
    WinSettingItem { title: "Fonts", uri: "ms-settings:fonts", category: "Personalization" },
    WinSettingItem { title: "Installed apps", uri: "ms-settings:appsfeatures", category: "Apps" },
    WinSettingItem { title: "Default apps", uri: "ms-settings:defaultapps", category: "Apps" },
    WinSettingItem { title: "Startup apps", uri: "ms-settings:startupapps", category: "Apps" },
    WinSettingItem { title: "Optional features", uri: "ms-settings:optionalfeatures", category: "Apps" },
    WinSettingItem { title: "Accounts & Your info", uri: "ms-settings:yourinfo", category: "Accounts" },
    WinSettingItem { title: "Sign-in options", uri: "ms-settings:signinoptions", category: "Accounts" },
    WinSettingItem { title: "Time & language", uri: "ms-settings:dateandtime", category: "Time & Language" },
    WinSettingItem { title: "Region & language", uri: "ms-settings:regionlanguage", category: "Time & Language" },
    WinSettingItem { title: "Gaming & Game Mode", uri: "ms-settings:gaming-gamemode", category: "Gaming" },
    WinSettingItem { title: "Accessibility", uri: "ms-settings:easeofaccess-display", category: "Accessibility" },
    WinSettingItem { title: "Privacy & security", uri: "ms-settings:privacy", category: "Privacy" },
    WinSettingItem { title: "Windows Security", uri: "ms-settings:windowsdefender", category: "Privacy" },
    WinSettingItem { title: "Windows Update", uri: "ms-settings:windowsupdate", category: "Windows Update" },
    WinSettingItem { title: "Recovery", uri: "ms-settings:recovery", category: "Windows Update" },
    WinSettingItem { title: "For developers", uri: "ms-settings:developers", category: "Windows Update" },
];

impl Plugin for WinSettingsPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "5043CETYU6A748679OPA02D27D99677A".to_string(),
            name: "Windows Settings".to_string(),
            description: "Open Windows 11 Settings pages (s <query>)".to_string(),
            version: "0.2.0".to_string(),
            keywords: vec!["s".to_string()],
            builtin: true,
            usage_example: "s display | s bluetooth | s update".to_string(),
            plugin_dir: None,
        }
    }

    fn query(&self, q: &Query, _ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.as_deref() != Some("s") {
            return Vec::new();
        }
        let needle = q.search.trim();
        let mut results = Vec::new();
        for item in SETTINGS {
            let label = format!("{} ({})", item.title, item.category);
            if let Some(score) = fuzzy_score(needle, &label) {
                results.push(SearchResult {
                    id: format!("wset:{}", item.uri),
                    title: item.title.to_string(),
                    subtitle: format!("Windows Settings -> {} ({})", item.category, item.uri),
                    score,
                    plugin_id: self.meta().id,
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::OpenUrl(item.uri.to_string()),
                    context_actions: Vec::new(),
                });
            }
        }
        results.sort_by(|a, b| b.score.cmp(&a.score));
        results.truncate(10);
        results
    }
}
