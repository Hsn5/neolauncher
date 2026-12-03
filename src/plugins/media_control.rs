use crate::plugin::{
    fuzzy_score, MediaCommand, Plugin, PluginContext, PluginMeta, Query, ResultAction,
    SearchResult,
};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

pub const MEDIA_PLUGIN_ID: &str = "C7529F50-2A71-441D-8200-D5C3BCAADAB2";

pub struct MediaControlPlugin;

#[derive(Clone)]
pub struct NowPlayingInfo {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub app_name: String,
    pub is_playing: bool,
    pub art_bgra: Option<Vec<u8>>,
    pub art_w: u32,
    pub art_h: u32,
    pub art_key: String,
}

static NOW_PLAYING_CACHE: OnceLock<RwLock<Option<(Instant, Option<NowPlayingInfo>)>>> =
    OnceLock::new();

fn clean_app_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "Media".to_string();
    }
    let lower = trimmed.to_lowercase();
    if lower.contains("spotify") {
        return "Spotify".to_string();
    }
    if lower.contains("chrome") {
        return "Chrome".to_string();
    }
    if lower.contains("msedge") || lower.contains("edge") {
        return "Edge".to_string();
    }
    if lower.contains("firefox") {
        return "Firefox".to_string();
    }
    if lower.contains("vlc") {
        return "VLC".to_string();
    }
    if lower.contains("zunemusic") || lower.contains("mediaplayer") {
        return "Media Player".to_string();
    }
    trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .trim_end_matches(".exe")
        .split('!')
        .next()
        .unwrap_or(trimmed)
        .split('_')
        .next()
        .unwrap_or(trimmed)
        .to_string()
}

fn read_thumbnail_bgra(thumb_ref: &IRandomAccessStreamReference) -> Option<(Vec<u8>, u32, u32)> {
    let stream = thumb_ref.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()? as u32;
    if size == 0 || size > 4 * 1024 * 1024 {
        return None;
    }
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let loaded = reader.LoadAsync(size).ok()?.get().ok()?;
    if loaded == 0 {
        return None;
    }
    let mut bytes = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut bytes).ok()?;

    let img = image::load_from_memory(&bytes).ok()?;
    let resized = img
        .resize_to_fill(64, 64, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let (w, h) = resized.dimensions();
    let mut bgra = Vec::with_capacity((w * h * 4) as usize);
    for px in resized.pixels() {
        let [r, g, b, a] = px.0;
        let alpha = a as u16;
        let pr = ((r as u16 * alpha) / 255) as u8;
        let pg = ((g as u16 * alpha) / 255) as u8;
        let pb = ((b as u16 * alpha) / 255) as u8;
        bgra.extend_from_slice(&[pb, pg, pr, a]);
    }
    Some((bgra, w, h))
}

fn query_smtc_now_playing() -> Option<NowPlayingInfo> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .ok()?
        .get()
        .ok()?;
    let session = mgr.GetCurrentSession().ok()?;

    let playback = session.GetPlaybackInfo().ok();
    let is_playing = playback
        .and_then(|p| p.PlaybackStatus().ok())
        .map(|s| s == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        .unwrap_or(false);

    let app_raw = session
        .SourceAppUserModelId()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let app_name = clean_app_name(&app_raw);

    let props = session.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let title = props
        .Title()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default()
        .trim()
        .to_string();
    let artist = props
        .Artist()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default()
        .trim()
        .to_string();
    let album = props
        .AlbumTitle()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default()
        .trim()
        .to_string();

    if title.is_empty() && artist.is_empty() {
        return None;
    }

    let (art_bgra, art_w, art_h) = props
        .Thumbnail()
        .ok()
        .and_then(|t| read_thumbnail_bgra(&t))
        .map(|(b, w, h)| (Some(b), w, h))
        .unwrap_or((None, 0, 0));

    let art_key = format!("mc_art:{}:{}:{}", app_name, title, artist);
    Some(NowPlayingInfo {
        title: if title.is_empty() {
            "Unknown Track".to_string()
        } else {
            title
        },
        artist,
        album,
        app_name,
        is_playing,
        art_bgra,
        art_w,
        art_h,
        art_key,
    })
}

pub fn get_now_playing(force: bool) -> Option<NowPlayingInfo> {
    let lock = NOW_PLAYING_CACHE.get_or_init(|| RwLock::new(None));
    if !force {
        if let Some((at, ref cached)) = *lock.read().unwrap() {
            if at.elapsed() < Duration::from_secs(1) {
                return cached.clone();
            }
        }
    }
    let fresh = query_smtc_now_playing();
    *lock.write().unwrap() = Some((Instant::now(), fresh.clone()));
    fresh
}

struct MediaAction {
    name: &'static str,
    subtitle: &'static str,
    cmd: MediaCommand,
}

const ACTIONS: &[MediaAction] = &[
    MediaAction { name: "Play / Pause", subtitle: "Toggle media playback", cmd: MediaCommand::PlayPause },
    MediaAction { name: "Next Track", subtitle: "Skip to next media track", cmd: MediaCommand::Next },
    MediaAction { name: "Previous Track", subtitle: "Go to previous media track", cmd: MediaCommand::Previous },
    MediaAction { name: "Stop", subtitle: "Stop media playback", cmd: MediaCommand::Stop },
    MediaAction { name: "Mute / Unmute", subtitle: "Toggle system audio mute", cmd: MediaCommand::Mute },
    MediaAction { name: "Volume Up", subtitle: "Increase system volume", cmd: MediaCommand::VolumeUp },
    MediaAction { name: "Volume Down", subtitle: "Decrease system volume", cmd: MediaCommand::VolumeDown },
];

impl Plugin for MediaControlPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: MEDIA_PLUGIN_ID.to_string(),
            name: "MediaControl".to_string(),
            description: "Now Playing media card & playback controls (mc)".to_string(),
            version: "1.1.0".to_string(),
            keywords: vec!["mc".to_string()],
            builtin: false,
            usage_example: "mc | mc play | mc next | mc mute".to_string(),
            plugin_dir: None,
        }
    }

    fn is_instant(&self) -> bool {
        true
    }

    fn query(&self, q: &Query, _ctx: &PluginContext) -> Vec<SearchResult> {
        if q.keyword.as_deref() != Some("mc") {
            return Vec::new();
        }
        let needle = q.search.trim();
        let mut results = Vec::new();
        for (idx, a) in ACTIONS.iter().enumerate() {
            if let Some(score) = fuzzy_score(needle, a.name) {
                results.push(SearchResult {
                    id: format!("mc:{}", a.name),
                    title: a.name.to_string(),
                    subtitle: a.subtitle.to_string(),
                    score: score + (10 - idx as i64),
                    plugin_id: MEDIA_PLUGIN_ID.to_string(),
                    icon_path: None,
                    is_folder: false,
                    action: ResultAction::MediaKey(a.cmd.clone()),
                    context_actions: Vec::new(),
                });
            }
        }
        results.sort_by(|a, b| b.score.cmp(&a.score));
        results
    }
}
