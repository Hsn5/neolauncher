# Neolauncher v0.3.0

A fast, lightweight, native launcher written in Rust (`Win32` + `Direct2D` + `DirectWrite` + `Windows 11 Acrylic`), inspired by Rofi's SimpleMenu Light theme, with **full Flow Launcher plugin support** and **Everything search** integration.

> **Platform Support**: Currently built for **Windows 11** — **Linux version coming soon**.

## Features

- **Flow Launcher Plugin Support**: Compatible with existing **Flow Launcher** JSON-RPC / `javascript_v2` plugins without modification, plus built-in **Flow Launcher Community Store** browsing and one-click ZIP installation (`store <query>` / `pm install <query>`).
- **25 Built-in Native Rust Plugins**: Calculator, Programs, Explorer, Everything, Web Search, URL, Shell, System Commands, Process Killer, Windows Settings, Bookmarks, Clipboard History, Flow OCR, LibreTranslate, Map Paste, Media Control, Audio Device, Screen Brightness, No Sleep, Raindrop, Steam Search, Games Launcher, Uninstaller+ (`uni`), Plugin Indicator (`?` / `guide`), and Plugins Manager (`pm` / `store`).
- **Native Win32 + Direct2D UI**: Rofi SimpleMenu Light and Windows 11 Dark Mica themes with rounded corners, translucent Acrylic backdrop, and `BeginBufferedPaint` ClearType text rendering.
- **Responsive Native Typing**: Uses a native Win32 `EDIT` control for instant keystrokes, IME/international layouts, RTL support, and zero focus hijacking.
- **Native Windows Shortcut Icons**: Extracts real `48x48` premultiplied BGRA icons from per-user and system-wide Start Menu `.lnk` shortcuts via `IShellLinkW` and `PrivateExtractIconsW` / `SHGetImageList`.
- **Everything IPC Integration**: Real-time file & folder search via Voidtools Everything's `WM_COPYDATA` (`EVERYTHING_IPC_QUERY2W`) interface.
- **Interactive Hub & Shortcuts**:
  - `Alt+Space`: Toggle launcher
  - `Ctrl+I`: Open Settings Hub (`General`, `Plugins Settings`, `Plugins Guide`, `Flow Store`)
  - `Ctrl+G`: Toggle **Plugins Guide**
  - `Ctrl+H`: Search History
  - `Ctrl+O` / `Ctrl+Enter`: Result context actions
  - **Hide When Clicking Outside** (`hide_on_blur` toggle in `General` settings)

## Build & Run

```powershell
cargo test
cargo build --release
```

The compiled binary is at `target\release\neolauncher.exe`. Run `neolauncher.exe --diag <path>` to output a full diagnostics report.
