//! Dynamic Island HUD pill: displays Spotify / media playback (Linux MPRIS &
//! Windows Spotify window title), live combat alerts (totem pops, low HP, low
//! armor, combo milestones), and compact client telemetry.

use horizon_client::{
    menu_style::hud_colour as hex,
    ui_theme::{Face, Ui},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaInfo {
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub source: String,
}

#[derive(Clone, Debug)]
pub struct IslandAlert {
    pub title: String,
    pub subtitle: String,
    pub accent_rgb: u32,
    pub created_at: Instant,
    pub duration_secs: f32,
}

pub struct DynamicIslandState {
    media: Arc<Mutex<MediaInfo>>,
    ram_mb: Arc<AtomicU64>,
    poller_started: bool,
    pub alert: Option<IslandAlert>,
    pub last_totem_count: Option<u32>,
    pub last_low_hp_alert: Option<Instant>,
    pub last_low_armor_alert: Option<Instant>,
    pub last_combo_milestone: u32,
    pub pill_w: f32,
    pub pill_h: f32,
}

impl Default for DynamicIslandState {
    fn default() -> Self {
        Self {
            media: Arc::new(Mutex::new(MediaInfo::default())),
            ram_mb: Arc::new(AtomicU64::new(0)),
            poller_started: false,
            alert: None,
            last_totem_count: None,
            last_low_hp_alert: None,
            last_low_armor_alert: None,
            last_combo_milestone: 0,
            pill_w: 170.0,
            pill_h: 28.0,
        }
    }
}

impl DynamicIslandState {
    pub fn ensure_started(&mut self) {
        if self.poller_started {
            return;
        }
        self.poller_started = true;
        let shared = Arc::clone(&self.media);
        let ram_shared = Arc::clone(&self.ram_mb);
        let _ = std::thread::Builder::new()
            .name("astucy-media".into())
            .spawn(move || loop {
                let next = poll_media();
                if let Ok(mut guard) = shared.lock() {
                    *guard = next;
                }
                let mb = poll_process_ram_mb();
                if mb > 0 {
                    ram_shared.store(mb, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(1500));
            });
    }

    pub fn current_ram_mb(&self) -> u64 {
        self.ram_mb.load(Ordering::Relaxed)
    }

    pub fn push_alert(
        &mut self,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        accent_rgb: u32,
        duration_secs: f32,
    ) {
        self.alert = Some(IslandAlert {
            title: title.into(),
            subtitle: subtitle.into(),
            accent_rgb,
            created_at: Instant::now(),
            duration_secs,
        });
    }

    pub fn snapshot_media(&self) -> MediaInfo {
        self.media.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn active_alert(&self) -> Option<&IslandAlert> {
        self.alert
            .as_ref()
            .filter(|a| a.created_at.elapsed().as_secs_f32() < a.duration_secs)
    }
}

#[cfg(target_os = "linux")]
fn poll_media() -> MediaInfo {
    use std::process::Command;

    // 1. Prefer Spotify via playerctl if installed.
    if let Ok(out) = Command::new("playerctl")
        .args(["-p", "spotify", "metadata", "--format", "{{status}}||{{title}}||{{artist}}"])
        .output()
        && out.status.success()
    {
        let s = String::from_utf8_lossy(&out.stdout);
        let parts: Vec<&str> = s.trim().splitn(3, "||").collect();
        if parts.len() == 3 && !parts[1].is_empty() {
            return MediaInfo {
                playing: parts[0].eq_ignore_ascii_case("Playing"),
                title: parts[1].to_owned(),
                artist: parts[2].to_owned(),
                source: "Spotify".to_owned(),
            };
        }
    }

    // 2. Any active MPRIS player via playerctl.
    if let Ok(out) = Command::new("playerctl")
        .args(["metadata", "--format", "{{playerName}}||{{status}}||{{title}}||{{artist}}"])
        .output()
        && out.status.success()
    {
        let s = String::from_utf8_lossy(&out.stdout);
        let parts: Vec<&str> = s.trim().splitn(4, "||").collect();
        if parts.len() == 4 && !parts[2].is_empty() {
            return MediaInfo {
                playing: parts[1].eq_ignore_ascii_case("Playing"),
                title: parts[2].to_owned(),
                artist: parts[3].to_owned(),
                source: parts[0].to_owned(),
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
        if !title.is_empty() {
            return MediaInfo {
                playing,
                title,
                artist,
                source: "Spotify".to_owned(),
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
        };
    }
    MediaInfo::default()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn poll_media() -> MediaInfo {
    MediaInfo::default()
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

/// Draws the Dynamic Island pill and returns its bounding box in GUI coordinates.
#[allow(clippy::too_many_arguments)]
pub fn draw_dynamic_island(
    ui: &mut Ui<'_>,
    state: &mut DynamicIslandState,
    anchor: [f32; 2],
    scale: f32,
    bg_opacity: f32,
    show_idle_telemetry: bool,
    fps_num: u32,
    ping_ms: u32,
    now_secs: f64,
    dt: f32,
    uw: f32,
    uh: f32,
) -> [f32; 4] {
    state.ensure_started();
    let media = state.snapshot_media();
    let alert = state.active_alert().cloned();

    let (mode, primary, secondary, accent_rgb, playing) = if let Some(al) = alert {
        (
            2u8,
            truncate_chars(&al.title, 26),
            truncate_chars(&al.subtitle, 24),
            al.accent_rgb,
            true,
        )
    } else if !media.title.is_empty() {
        let title = truncate_chars(&media.title, 26);
        let artist = if media.artist.is_empty() {
            media.source.clone()
        } else {
            truncate_chars(&media.artist, 20)
        };
        (1u8, title, artist, 0x1DB954, media.playing)
    } else if show_idle_telemetry {
        (
            0u8,
            "ASTUCY".to_owned(),
            format!("{fps_num} FPS  ·  {ping_ms} ms"),
            0x4ADE80,
            false,
        )
    } else {
        return [0.0; 4];
    };

    let f_main = 15.0 * scale;
    let f_sub = 13.5 * scale;
    let main_w = ui.measure(Face::SemiBold, f_main, &primary);
    let sub_w = if secondary.is_empty() {
        0.0
    } else {
        ui.measure(Face::Regular, f_sub, &secondary)
    };
    let left_pad = if mode == 1 { 34.0 * scale } else { 26.0 * scale };
    let eq_pad = if mode == 1 { 26.0 * scale } else { 0.0 };
    let mid_gap = if secondary.is_empty() { 0.0 } else { 10.0 * scale };
    let target_w = (left_pad + main_w + mid_gap + sub_w + eq_pad + 16.0 * scale).max(138.0 * scale);
    let target_h = if mode == 2 { 34.0 * scale } else { 30.0 * scale };

    let k = 1.0 - (-11.0 * dt.clamp(0.001, 0.05)).exp();
    state.pill_w += (target_w - state.pill_w) * k;
    state.pill_h += (target_h - state.pill_h) * k;
    let pw = state.pill_w;
    let ph = state.pill_h;

    let x = (anchor[0] * uw - pw * 0.5).clamp(4.0, (uw - pw - 4.0).max(4.0));
    let y = (anchor[1] * uh).clamp(4.0, (uh - ph - 4.0).max(4.0));

    let bg_alpha = (bg_opacity.clamp(0.35, 1.0) * 240.0) as u8;
    ui.rounded(
        x - 1.0,
        y - 1.0,
        pw + 2.0,
        ph + 2.0,
        (ph + 2.0) * 0.5,
        hex(accent_rgb, if mode == 2 { 130 } else { 42 }),
    );
    ui.rounded(x, y, pw, ph, ph * 0.5, hex(0x0A0C10, bg_alpha));

    // Left status dot
    let dot_r = 4.5 * scale;
    let dot_x = x + 13.0 * scale;
    let dot_y = y + ph * 0.5 - dot_r;
    ui.rounded(dot_x, dot_y, dot_r * 2.0, dot_r * 2.0, dot_r, hex(accent_rgb, 235));

    let text_x = x + if mode == 1 { 29.0 * scale } else { 27.0 * scale };
    let ty_main = y + (ph - f_main * 1.42) * 0.5;
    ui.text(Face::SemiBold, f_main, text_x, ty_main, hex(0xF8FAFC, 248), &primary);

    if !secondary.is_empty() {
        let ty_sub = y + (ph - f_sub * 1.42) * 0.5;
        let sub_col = if mode == 2 { hex(accent_rgb, 225) } else { hex(0x9CA3AF, 220) };
        ui.text(Face::Regular, f_sub, text_x + main_w + mid_gap, ty_sub, sub_col, &secondary);
    }

    // Animated 3-bar equalizer for Spotify / media playback
    if mode == 1 {
        let eq_x = x + pw - 22.0 * scale;
        let base_y = y + ph * 0.5 + 5.5 * scale;
        for b in 0..3 {
            let phase = now_secs as f32 * 7.5 + b as f32 * 1.9;
            let bar_h = if playing {
                (4.0 + 7.5 * (phase.sin() * 0.5 + 0.5)) * scale
            } else {
                3.0 * scale
            };
            let bx = eq_x + b as f32 * 4.2 * scale;
            ui.rounded(
                bx,
                base_y - bar_h,
                2.5 * scale,
                bar_h,
                1.2 * scale,
                hex(0x1DB954, if playing { 235 } else { 110 }),
            );
        }
    }

    let k_to_gui = ui.density / ui.batch.scale;
    [x * k_to_gui, y * k_to_gui, pw * k_to_gui, ph * k_to_gui]
}
