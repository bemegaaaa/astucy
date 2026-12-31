//! Dynamic Island HUD pill (iPhone-inspired): displays Spotify / media playback
//! (Linux MPRIS & Windows Spotify window title) with real album cover art,
//! smooth spring morphing (expanded Live Activity card on track change ->
//! compact pill), 6-bar waveform, and live combat alerts.

use horizon_client::{
    menu_style::hud_colour as hex,
    ui_theme::{Face, Ui},
};
use horizon_client_render::hud::{ALBUM_ART_SIZE, ALBUM_ART_SPRITE, HudAtlas, decode_image_bytes};
use std::{
    io::Read,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Default)]
pub struct MediaInfo {
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub source: String,
    pub art_url: String,
    pub art_rgba: Option<Arc<Vec<u8>>>,
    pub art_version: u64,
    pub art_accent_rgb: u32,
}

pub struct DynamicIslandState {
    media: Arc<Mutex<MediaInfo>>,
    ram_mb: Arc<AtomicU64>,
    fps_boost: Arc<AtomicBool>,
    poller_started: bool,
    uploaded_art_version: u64,
    last_track_key: String,
    track_change_at: Option<Instant>,
    last_draw_at: Option<Instant>,
    pub pill_w: f32,
    pub pill_h: f32,
    pub expand_t: f32,
}

impl Default for DynamicIslandState {
    fn default() -> Self {
        Self {
            media: Arc::new(Mutex::new(MediaInfo::default())),
            ram_mb: Arc::new(AtomicU64::new(0)),
            fps_boost: Arc::new(AtomicBool::new(false)),
            poller_started: false,
            uploaded_art_version: 0,
            last_track_key: String::new(),
            track_change_at: None,
            last_draw_at: None,
            pill_w: 168.0,
            pill_h: 30.0,
            expand_t: 0.0,
        }
    }
}

impl DynamicIslandState {
    pub fn set_fps_boost(&self, active: bool) {
        self.fps_boost.store(active, Ordering::Relaxed);
    }

    pub fn ensure_started(&mut self) {
        if self.poller_started {
            return;
        }
        self.poller_started = true;
        let shared = Arc::clone(&self.media);
        let ram_shared = Arc::clone(&self.ram_mb);
        let fps_boost = Arc::clone(&self.fps_boost);
        let _ = std::thread::Builder::new()
            .name("astucy-media".into())
            .spawn(move || {
                let mut cached_art_key = String::new();
                let mut cached_art_rgba: Option<Arc<Vec<u8>>> = None;
                let mut cached_art_accent: u32 = 0x1DB954;
                let mut cached_art_url = String::new();
                let mut art_version: u64 = 0;

                loop {
                    let mut next = poll_media();
                    let track_key = if !next.art_url.is_empty() {
                        next.art_url.clone()
                    } else if !next.title.is_empty() {
                        format!("{} - {}", next.artist, next.title)
                    } else {
                        String::new()
                    };

                    if track_key.is_empty() {
                        cached_art_key.clear();
                        cached_art_rgba = None;
                        cached_art_url.clear();
                        cached_art_accent = 0x1DB954;
                    } else if track_key != cached_art_key {
                        cached_art_key = track_key;
                        let resolved_url = if !next.art_url.is_empty() {
                            next.art_url.clone()
                        } else {
                            lookup_artwork_url(&next.artist, &next.title).unwrap_or_default()
                        };
                        if !resolved_url.is_empty() {
                            if let Some((rgba, accent)) = fetch_and_prepare_art(&resolved_url) {
                                art_version = art_version.wrapping_add(1).max(1);
                                cached_art_rgba = Some(Arc::new(rgba));
                                cached_art_accent = accent;
                                cached_art_url = resolved_url;
                            } else {
                                cached_art_rgba = None;
                                cached_art_accent = 0x1DB954;
                                cached_art_url.clear();
                            }
                        } else {
                            cached_art_rgba = None;
                            cached_art_accent = 0x1DB954;
                            cached_art_url.clear();
                        }
                    }

                    next.art_url = cached_art_url.clone();
                    next.art_rgba = cached_art_rgba.clone();
                    next.art_version = art_version;
                    next.art_accent_rgb = cached_art_accent;

                    if let Ok(mut guard) = shared.lock() {
                        *guard = next;
                    }
                    let mb = poll_process_ram_mb();
                    if mb > 0 {
                        ram_shared.store(mb, Ordering::Relaxed);
                    }
                    let sleep_ms = if fps_boost.load(Ordering::Relaxed) {
                        2500
                    } else {
                        1300
                    };
                    std::thread::sleep(Duration::from_millis(sleep_ms));
                }
            });
    }

    pub fn current_ram_mb(&self) -> u64 {
        self.ram_mb.load(Ordering::Relaxed)
    }

    pub fn snapshot_media(&self) -> MediaInfo {
        self.media.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Emits a 64x64 atlas patch when new album cover art has finished decoding.
    pub fn take_pending_art_patch(&mut self, atlas: &HudAtlas) -> Option<horizon_client::font::Patch> {
        let media = self.snapshot_media();
        if media.art_version == 0 || media.art_version == self.uploaded_art_version {
            return None;
        }
        let rgba = media.art_rgba?;
        let rect = atlas.sprites.get(ALBUM_ART_SPRITE).copied()?;
        self.uploaded_art_version = media.art_version;
        let (w, h) = (atlas.width as f32, atlas.height as f32);
        Some(horizon_client::font::Patch {
            x: (rect.u0 * w).round() as u32,
            y: (rect.v0 * h).round() as u32,
            width: ALBUM_ART_SIZE,
            height: ALBUM_ART_SIZE,
            rgba: (*rgba).clone(),
        })
    }
}

#[cfg(target_os = "linux")]
fn poll_media() -> MediaInfo {
    use std::process::Command;

    // 1. Prefer Spotify via playerctl if installed.
    if let Ok(out) = Command::new("playerctl")
        .args([
            "-p",
            "spotify",
            "metadata",
            "--format",
            "{{status}}||{{title}}||{{artist}}||{{mpris:artUrl}}",
        ])
        .output()
        && out.status.success()
    {
        let s = String::from_utf8_lossy(&out.stdout);
        let parts: Vec<&str> = s.trim().splitn(4, "||").collect();
        if parts.len() >= 3 && !parts[1].is_empty() {
            return MediaInfo {
                playing: parts[0].eq_ignore_ascii_case("Playing"),
                title: parts[1].to_owned(),
                artist: parts[2].to_owned(),
                source: "Spotify".to_owned(),
                art_url: parts.get(3).copied().unwrap_or_default().to_owned(),
                ..Default::default()
            };
        }
    }

    // 2. Any active MPRIS player via playerctl.
    if let Ok(out) = Command::new("playerctl")
        .args([
            "metadata",
            "--format",
            "{{playerName}}||{{status}}||{{title}}||{{artist}}||{{mpris:artUrl}}",
        ])
        .output()
        && out.status.success()
    {
        let s = String::from_utf8_lossy(&out.stdout);
        let parts: Vec<&str> = s.trim().splitn(5, "||").collect();
        if parts.len() >= 4 && !parts[2].is_empty() {
            return MediaInfo {
                playing: parts[1].eq_ignore_ascii_case("Playing"),
                title: parts[2].to_owned(),
                artist: parts[3].to_owned(),
                source: parts[0].to_owned(),
                art_url: parts.get(4).copied().unwrap_or_default().to_owned(),
                ..Default::default()
            };
        }
    }

    // 3. Fallback: gdbus (available by default on Fedora/GNOME without playerctl).
    if let Ok(out) = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.mpris.MediaPlayer2.spotify",
            "--object-path",
            "/org/mpris/MediaPlayer2",
            "--method",
            "org.freedesktop.DBus.Properties.GetAll",
            "org.mpris.MediaPlayer2.Player",
        ])
        .output()
        && out.status.success()
    {
        let s = String::from_utf8_lossy(&out.stdout);
        let playing = s.contains("'PlaybackStatus': <'Playing'>");
        let title = extract_gvariant_str(&s, "'xesam:title': <'").unwrap_or_default();
        let artist = extract_gvariant_str(&s, "'xesam:artist': <['").unwrap_or_default();
        let art_url = extract_gvariant_str(&s, "'mpris:artUrl': <'").unwrap_or_default();
        if !title.is_empty() {
            return MediaInfo {
                playing,
                title,
                artist,
                source: "Spotify".to_owned(),
                art_url,
                ..Default::default()
            };
        }
    }

    MediaInfo::default()
}

#[cfg(target_os = "linux")]
fn extract_gvariant_str(haystack: &str, marker: &str) -> Option<String> {
    let start = haystack.find(marker)? + marker.len();
    let rest = &haystack[start..];
    let end = rest.find('\'')?;
    Some(rest[..end].to_owned())
}

#[cfg(windows)]
fn poll_media() -> MediaInfo {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Ok(out) = Command::new("powershell")
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            "(Get-Process -Name Spotify -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle -ne '' } | Select-Object -First 1 -ExpandProperty MainWindowTitle)",
        ])
        .output()
    else {
        return MediaInfo::default();
    };
    if !out.status.success() {
        return MediaInfo::default();
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("Spotify")
        || trimmed.eq_ignore_ascii_case("Spotify Free")
        || trimmed.eq_ignore_ascii_case("Spotify Premium")
    {
        return MediaInfo::default();
    }
    if let Some((artist, track)) = trimmed.split_once(" - ") {
        return MediaInfo {
            playing: true,
            title: track.trim().to_owned(),
            artist: artist.trim().to_owned(),
            source: "Spotify".to_owned(),
            ..Default::default()
        };
    }
    MediaInfo::default()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn poll_media() -> MediaInfo {
    MediaInfo::default()
}

fn url_encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn lookup_artwork_url(artist: &str, title: &str) -> Option<String> {
    if title.is_empty() {
        return None;
    }
    let query = if artist.is_empty() {
        title.to_owned()
    } else {
        format!("{title} {artist}")
    };
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(3))
        .build();

    // 1. Deezer Search API (strong coverage for Brazilian funk/rap & international tracks)
    if let Some(url) = lookup_deezer(&agent, &query) {
        return Some(url);
    }
    // 2. iTunes Search API fallback
    if let Some(url) = lookup_itunes(&agent, &query) {
        return Some(url);
    }
    // 3. Title-only retry on Deezer if artist string caused a mismatch
    if !artist.is_empty() {
        return lookup_deezer(&agent, title);
    }
    None
}

fn lookup_deezer(agent: &ureq::Agent, query: &str) -> Option<String> {
    let url = format!(
        "https://api.deezer.com/search?q={}&limit=1",
        url_encode_query(query)
    );
    let resp = agent.get(&url).call().ok()?;
    let mut body = String::new();
    resp.into_reader()
        .take(256 * 1024)
        .read_to_string(&mut body)
        .ok()?;
    let val: serde_json::Value = serde_json::from_str(&body).ok()?;
    let album = val.get("data")?.get(0)?.get("album")?;
    album
        .get("cover_medium")
        .or_else(|| album.get("cover_big"))
        .or_else(|| album.get("cover"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_owned())
}

fn lookup_itunes(agent: &ureq::Agent, query: &str) -> Option<String> {
    let url = format!(
        "https://itunes.apple.com/search?term={}&entity=song&limit=1",
        url_encode_query(query)
    );
    let resp = agent.get(&url).call().ok()?;
    let mut body = String::new();
    resp.into_reader()
        .take(256 * 1024)
        .read_to_string(&mut body)
        .ok()?;
    let val: serde_json::Value = serde_json::from_str(&body).ok()?;
    val.get("results")?
        .get(0)?
        .get("artworkUrl100")?
        .as_str()
        .map(|s| s.to_owned())
}

fn decode_file_uri(uri: &str) -> Option<std::path::PathBuf> {
    let raw = uri.strip_prefix("file://")?;
    let mut bytes = Vec::with_capacity(raw.len());
    let b = raw.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(hex_str) = std::str::from_utf8(&b[i + 1..i + 3])
                && let Ok(val) = u8::from_str_radix(hex_str, 16)
            {
                bytes.push(val);
                i += 3;
                continue;
            }
        }
        bytes.push(b[i]);
        i += 1;
    }
    let path_str = String::from_utf8(bytes).ok()?;
    #[cfg(windows)]
    let path_str = path_str.strip_prefix('/').unwrap_or(&path_str).to_owned();
    Some(std::path::PathBuf::from(path_str))
}

fn fetch_and_prepare_art(url: &str) -> Option<(Vec<u8>, u32)> {
    let bytes = if url.starts_with("file://") {
        let path = decode_file_uri(url)?;
        std::fs::read(path).ok()?
    } else if url.starts_with("http://") || url.starts_with("https://") {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(3))
            .build();
        let resp = agent.get(url).call().ok()?;
        let mut buf = Vec::with_capacity(32 * 1024);
        resp.into_reader()
            .take(2 * 1024 * 1024)
            .read_to_end(&mut buf)
            .ok()?;
        buf
    } else {
        return None;
    };

    let (sw, sh, src) = decode_image_bytes(&bytes).ok()?;
    if sw == 0 || sh == 0 || src.len() < (sw * sh * 4) as usize {
        return None;
    }
    let dw = ALBUM_ART_SIZE;
    let dh = ALBUM_ART_SIZE;
    let mut dst = vec![0u8; (dw * dh * 4) as usize];
    let radius = 14.0_f32;
    let half = dw as f32 * 0.5;
    let inner = half - radius;

    let mut r_sum: u64 = 0;
    let mut g_sum: u64 = 0;
    let mut b_sum: u64 = 0;
    let mut weight_sum: u64 = 0;

    for y in 0..dh {
        let sy = ((y as f32 + 0.5) / dh as f32 * sh as f32 - 0.5).clamp(0.0, (sh - 1) as f32);
        let y0 = sy.floor() as u32;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = sy - y0 as f32;

        for x in 0..dw {
            let sx = ((x as f32 + 0.5) / dw as f32 * sw as f32 - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = sx.floor() as u32;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = sx - x0 as f32;

            let idx00 = ((y0 * sw + x0) * 4) as usize;
            let idx10 = ((y0 * sw + x1) * 4) as usize;
            let idx01 = ((y1 * sw + x0) * 4) as usize;
            let idx11 = ((y1 * sw + x1) * 4) as usize;

            let mut rgba = [0u8; 4];
            for c in 0..4 {
                let top = src[idx00 + c] as f32 * (1.0 - fx) + src[idx10 + c] as f32 * fx;
                let bot = src[idx01 + c] as f32 * (1.0 - fx) + src[idx11 + c] as f32 * fx;
                rgba[c] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
            }

            // Anti-aliased rounded rectangle mask
            let px = (x as f32 + 0.5 - half).abs();
            let py = (y as f32 + 0.5 - half).abs();
            let dx = (px - inner).max(0.0);
            let dy = (py - inner).max(0.0);
            let dist = (dx * dx + dy * dy).sqrt() - radius;
            let mask = (0.5 - dist).clamp(0.0, 1.0);
            rgba[3] = ((rgba[3] as f32) * mask).round().clamp(0.0, 255.0) as u8;

            if mask > 0.5 && (x + y) % 2 == 0 {
                let max_c = rgba[0].max(rgba[1]).max(rgba[2]) as i32;
                let min_c = rgba[0].min(rgba[1]).min(rgba[2]) as i32;
                let sat = (max_c - min_c) as u64;
                let luma = (rgba[0] as u64 * 299 + rgba[1] as u64 * 587 + rgba[2] as u64 * 114) / 1000;
                if luma > 32 && luma < 235 {
                    let w = 1 + sat / 8;
                    r_sum += rgba[0] as u64 * w;
                    g_sum += rgba[1] as u64 * w;
                    b_sum += rgba[2] as u64 * w;
                    weight_sum += w;
                }
            }

            let di = ((y * dw + x) * 4) as usize;
            dst[di..di + 4].copy_from_slice(&rgba);
        }
    }

    let accent = if weight_sum > 0 {
        let r = ((r_sum / weight_sum).min(255) as u32).max(48);
        let g = ((g_sum / weight_sum).min(255) as u32).max(48);
        let b = ((b_sum / weight_sum).min(255) as u32).max(48);
        (r << 16) | (g << 8) | b
    } else {
        0x1DB954
    };

    Some((dst, accent))
}

#[cfg(target_os = "linux")]
fn poll_process_ram_mb() -> u64 {
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok())
        .map_or(0, |pages| (pages * 4) / 1024)
}

#[cfg(windows)]
fn poll_process_ram_mb() -> u64 {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let pid = std::process::id();
    let Ok(out) = Command::new("tasklist")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .output()
    else {
        return 0;
    };
    if !out.status.success() {
        return 0;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    let Some(last_col) = s.trim().rsplit(',').next() else {
        return 0;
    };
    let digits: String = last_col.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse::<u64>().map_or(0, |kb| kb / 1024)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn poll_process_ram_mb() -> u64 {
    0
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Draws an iPhone-style Dynamic Island pill / Live Activity card (music-only) and returns its bounding box.
#[allow(clippy::too_many_arguments)]
pub fn draw_dynamic_island(
    ui: &mut Ui<'_>,
    state: &mut DynamicIslandState,
    anchor: [f32; 2],
    scale: f32,
    bg_opacity: f32,
    allow_expand: bool,
    editing_hud: bool,
    now_secs: f64,
    _dt_hint: f32,
    uw: f32,
    uh: f32,
) -> [f32; 4] {
    state.ensure_started();
    let now = Instant::now();
    let dt = state
        .last_draw_at
        .map_or(0.016, |prev| now.duration_since(prev).as_secs_f32().clamp(0.001, 0.05));
    state.last_draw_at = Some(now);

    let media = state.snapshot_media();

    let track_key = if !media.title.is_empty() {
        format!("{}|{}", media.title, media.artist)
    } else {
        String::new()
    };
    if !track_key.is_empty() && track_key != state.last_track_key {
        state.last_track_key = track_key;
        state.track_change_at = Some(now);
    } else if track_key.is_empty() {
        state.last_track_key.clear();
    }
    let track_elapsed = state
        .track_change_at
        .map(|t| t.elapsed().as_secs_f32())
        .unwrap_or(99.0);
    let expanded_music = allow_expand && !media.title.is_empty() && track_elapsed < 3.6;

    let has_art = media.art_rgba.is_some()
        && state.uploaded_art_version > 0
        && ui.atlas.sprites.contains_key(ALBUM_ART_SPRITE);

    let (mode, primary, secondary, accent_rgb, playing) = if !media.title.is_empty() {
        let title = truncate_chars(&media.title, if expanded_music { 28 } else { 22 });
        let artist = if media.artist.is_empty() {
            media.source.clone()
        } else {
            truncate_chars(&media.artist, if expanded_music { 26 } else { 18 })
        };
        (
            1u8,
            title,
            artist,
            if has_art {
                media.art_accent_rgb
            } else {
                0x1DB954
            },
            media.playing,
        )
    } else if editing_hud {
        (
            0u8,
            "Spotify / Mídia".to_owned(),
            "Dynamic Island".to_owned(),
            0x1DB954,
            false,
        )
    } else {
        return [0.0; 4];
    };

    let k_expand = 1.0 - (-10.0 * dt).exp();
    let expand_target = if mode == 1 && expanded_music { 1.0 } else { 0.0 };
    state.expand_t += (expand_target - state.expand_t) * k_expand;

    let f_main = if expanded_music { 14.5 * scale } else { 13.5 * scale };
    let f_sub = if expanded_music { 12.0 * scale } else { 12.5 * scale };
    let main_w = ui.measure(Face::SemiBold, f_main, &primary);
    let sub_w = if secondary.is_empty() {
        0.0
    } else {
        ui.measure(Face::Regular, f_sub, &secondary)
    };

    let (target_w, target_h) = if mode == 1 && state.expand_t > 0.35 {
        let art_big = 36.0 * scale;
        let text_col_w = main_w.max(sub_w);
        let w = (12.0 * scale + art_big + 10.0 * scale + text_col_w + 46.0 * scale)
            .clamp(224.0 * scale, 320.0 * scale);
        (w, 60.0 * scale)
    } else if mode == 1 {
        let art_sm = if has_art { 22.0 * scale } else { 10.0 * scale };
        let gap = if secondary.is_empty() { 0.0 } else { 8.0 * scale };
        let w = (12.0 * scale + art_sm + 9.0 * scale + main_w + gap + sub_w + 38.0 * scale)
            .max(154.0 * scale);
        (w, 30.0 * scale)
    } else {
        let w = (24.0 * scale + main_w + 10.0 * scale + sub_w + 14.0 * scale).max(142.0 * scale);
        (w, 28.0 * scale)
    };

    let k = 1.0 - (-13.5 * dt).exp();
    state.pill_w += (target_w - state.pill_w) * k;
    state.pill_h += (target_h - state.pill_h) * k;
    let pw = state.pill_w;
    let ph = state.pill_h;

    let x = (anchor[0] * uw - pw * 0.5).clamp(4.0, (uw - pw - 4.0).max(4.0));
    let y = (anchor[1] * uh).clamp(4.0, (uh - ph - 4.0).max(4.0));

    // iPhone Dynamic Island: pure deep OLED black capsule with ONE crisp subtle border (no overlapping double borders)
    let corner_r = if state.expand_t > 0.25 {
        let compact_r = 15.0 * scale;
        let card_r = 18.5 * scale;
        compact_r + (card_r - compact_r) * state.expand_t
    } else {
        ph * 0.5
    };
    let oled_alpha = (232.0 + bg_opacity.clamp(0.0, 1.0) * 20.0).round() as u8;
    ui.rounded(x, y, pw, ph, corner_r, hex(0x040406, oled_alpha));
    let border_col = if mode == 1 && expanded_music {
        hex(accent_rgb, 95)
    } else {
        hex(0xFFFFFF, 26)
    };
    ui.border(x, y, pw, ph, corner_r, border_col);

    let k_to_gui = ui.density / ui.batch.scale;
    let is_card = mode == 1 && state.expand_t > 0.45 && ph > 42.0 * scale;

    if is_card {
        // Expanded iPhone Live Activity Music Card
        let art_sz = 36.0 * scale;
        let art_x = x + 10.0 * scale;
        let art_y = y + 8.0 * scale;
        if has_art && let Some(rect) = ui.atlas.sprites.get(ALBUM_ART_SPRITE).copied() {
            ui.batch.rect_uv(
                art_x * k_to_gui,
                art_y * k_to_gui,
                art_sz * k_to_gui,
                art_sz * k_to_gui,
                rect,
                0xFFFF_FFFF,
            );
        } else {
            ui.rounded(art_x, art_y, art_sz, art_sz, 9.0 * scale, hex(accent_rgb, 48));
            ui.rounded(
                art_x + art_sz * 0.35,
                art_y + art_sz * 0.35,
                art_sz * 0.3,
                art_sz * 0.3,
                art_sz * 0.15,
                hex(accent_rgb, 240),
            );
        }

        let tx = art_x + art_sz + 10.0 * scale;
        ui.text(Face::SemiBold, f_main, tx, y + 7.5 * scale, hex(0xF8FAFC, 252), &primary);
        if !secondary.is_empty() {
            ui.text(Face::Regular, f_sub, tx, y + 24.5 * scale, hex(0x9CA3AF, 235), &secondary);
        }

        // 6-bar iPhone waveform on top-right
        draw_waveform(
            ui,
            x + pw - 34.0 * scale,
            y + 26.0 * scale,
            scale,
            accent_rgb,
            playing,
            now_secs,
        );

        // Sleek bottom accent progress shimmer bar
        let bar_x = x + 12.0 * scale;
        let bar_w = (pw - 24.0 * scale).max(20.0);
        let bar_y = y + ph - 7.5 * scale;
        ui.rounded(bar_x, bar_y, bar_w, 2.5 * scale, 1.25 * scale, hex(0xFFFFFF, 28));
        let prog = if playing {
            ((now_secs * 0.08).fract() as f32).clamp(0.12, 0.96)
        } else {
            0.35
        };
        ui.rounded(bar_x, bar_y, bar_w * prog, 2.5 * scale, 1.25 * scale, hex(accent_rgb, 230));
    } else {
        // Compact iPhone Dynamic Island Pill
        let mut text_x = x + 12.0 * scale;
        if mode == 1
            && has_art
            && let Some(rect) = ui.atlas.sprites.get(ALBUM_ART_SPRITE).copied()
        {
            let art_sz = 22.0 * scale;
            let art_x = x + 5.0 * scale;
            let art_y = y + (ph - art_sz) * 0.5;
            ui.batch.rect_uv(
                art_x * k_to_gui,
                art_y * k_to_gui,
                art_sz * k_to_gui,
                art_sz * k_to_gui,
                rect,
                0xFFFF_FFFF,
            );
            text_x = art_x + art_sz + 8.0 * scale;
        } else {
            let dot_r = 4.0 * scale;
            let dot_x = x + 12.0 * scale;
            let dot_y = y + ph * 0.5 - dot_r;
            ui.rounded(dot_x, dot_y, dot_r * 2.0, dot_r * 2.0, dot_r, hex(accent_rgb, 245));
            text_x = dot_x + dot_r * 2.0 + 8.0 * scale;
        }

        let ty_main = y + (ph - f_main * 1.42) * 0.5;
        ui.text(Face::SemiBold, f_main, text_x, ty_main, hex(0xF8FAFC, 252), &primary);

        if !secondary.is_empty() {
            let ty_sub = y + (ph - f_sub * 1.42) * 0.5;
            ui.text(Face::Regular, f_sub, text_x + main_w + 8.0 * scale, ty_sub, hex(0x9CA3AF, 220), &secondary);
        }

        if mode == 1 {
            draw_waveform(
                ui,
                x + pw - 32.0 * scale,
                y + ph * 0.5 + 5.5 * scale,
                scale,
                accent_rgb,
                playing,
                now_secs,
            );
        }
    }

    [x * k_to_gui, y * k_to_gui, pw * k_to_gui, ph * k_to_gui]
}

fn draw_waveform(
    ui: &mut Ui<'_>,
    start_x: f32,
    base_y: f32,
    scale: f32,
    accent_rgb: u32,
    playing: bool,
    now_secs: f64,
) {
    const SPEEDS: [f32; 6] = [6.4, 9.2, 7.6, 10.5, 8.1, 6.8];
    const WEIGHTS: [f32; 6] = [0.55, 0.95, 0.72, 1.0, 0.68, 0.85];
    for b in 0..6 {
        let phase = now_secs as f32 * SPEEDS[b] + b as f32 * 1.35;
        let bar_h = if playing {
            (3.0 + 9.0 * WEIGHTS[b] * (phase.sin() * 0.5 + 0.5)) * scale
        } else {
            3.0 * scale
        };
        let bx = start_x + b as f32 * 3.6 * scale;
        ui.rounded(
            bx,
            base_y - bar_h,
            2.1 * scale,
            bar_h,
            1.05 * scale,
            hex(accent_rgb, if playing { 242 } else { 115 }),
        );
    }
}
