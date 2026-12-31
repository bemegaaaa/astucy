//! Astucy Client curated Dances, Emotes & Cosmetics catalog.
//! Self-contained local catalog using `horizon-cosmetics` Item format.

use horizon_cosmetics::{Item, Slot};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct CosmeticEntry {
    pub id: String,
    pub name: String,
    pub desc: String,
    pub slot: Slot,
    pub accent_rgb: u32,
    pub item: Arc<Item>,
}

fn parse_entry(
    id: &str,
    name: &str,
    desc: &str,
    accent_rgb: u32,
    val: Value,
) -> Option<CosmeticEntry> {
    let bytes = serde_json::to_vec(&val).ok()?;
    match Item::parse(&bytes) {
        Ok(item) => Some(CosmeticEntry {
            id: id.to_string(),
            name: name.to_string(),
            desc: desc.to_string(),
            slot: item.slot,
            accent_rgb,
            item: Arc::new(item),
        }),
        Err(e) => {
            log::warn!("Astucy cosmetic '{id}' failed validation: {e}");
            None
        }
    }
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
        let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
        out.push(TABLE[b0 >> 2] as char);
        out.push(TABLE[((b0 & 0x03) << 4) | (b1 >> 4)] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((b1 & 0x0f) << 2) | (b2 >> 6)] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[b2 & 0x3f] as char
        } else {
            '='
        });
    }
    out
}

fn make_shades_png_b64() -> Option<String> {
    let mut rgba = vec![0u8; 32 * 32 * 4];
    for y in 0..32_usize {
        for x in 0..32_usize {
            let idx = (y * 32 + x) * 4;
            let px: [u8; 4] = if y == 0 || y == 31 || x == 0 || x == 31 {
                // Matte obsidian frame edge
                [8, 10, 14, 255]
            } else if (y == 3 && (4..=9).contains(&x)) || (x == 4 && (3..=7).contains(&y)) {
                // Subtle dark glossy diagonal sheen
                [38, 44, 56, 255]
            } else if y == 5 && (18..=22).contains(&x) {
                [22, 26, 34, 255]
            } else {
                // Deep full-black lens
                [2, 3, 5, 255]
            };
            rgba[idx..idx + 4].copy_from_slice(&px);
        }
    }
    let mut png_bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_bytes, 32, 32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(&rgba).ok()?;
    }
    Some(encode_base64(&png_bytes))
}

/// Scans a 64x64 Minecraft skin RGBA buffer for the face eye row and returns
/// the corresponding head-bone Y coordinate in model pixels (neck = 0, top = -8).
pub(super) fn detect_skin_eye_y(rgba: &[u8]) -> f32 {
    if rgba.len() < 64 * 64 * 4 {
        return -3.5;
    }

    let px_at = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 64 + x) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    };

    // Estimate dominant skin tone from lower/center face pixels (jaw/cheeks/nose) via median.
    let mut rs = Vec::with_capacity(12);
    let mut gs = Vec::with_capacity(12);
    let mut bs = Vec::with_capacity(12);
    for fy in 5..=7_usize {
        for fx in 2..=5_usize {
            let p = px_at(8 + fx, 8 + fy);
            if p[3] > 200 {
                rs.push(p[0]);
                gs.push(p[1]);
                bs.push(p[2]);
            }
        }
    }
    if rs.is_empty() {
        return -3.0;
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = rs.len() / 2;
    let skin_r = rs[mid] as f32;
    let skin_g = gs[mid] as f32;
    let skin_b = bs[mid] as f32;

    let dist_skin = |p: [u8; 4]| -> f32 {
        let dr = p[0] as f32 - skin_r;
        let dg = p[1] as f32 - skin_g;
        let db = p[2] as f32 - skin_b;
        (dr * dr + dg * dg + db * db).sqrt()
    };
    let color_dist = |a: [u8; 4], b: [u8; 4]| -> f32 {
        let dr = a[0] as f32 - b[0] as f32;
        let dg = a[1] as f32 - b[1] as f32;
        let db = a[2] as f32 - b[2] as f32;
        (dr * dr + dg * dg + db * db).sqrt()
    };

    // Check base face (8..16, 8..16); composite opaque overlay (40..48, 8..16) if present.
    let face_px = |fx: usize, fy: usize| -> [u8; 4] {
        let ov = px_at(40 + fx, 8 + fy);
        if ov[3] > 210 {
            ov
        } else {
            px_at(8 + fx, 8 + fy)
        }
    };

    // Score each candidate row `r` (3..=6 in 0..8 face space; row 4 = Steve eyes, row 5 = anime/low eyes).
    let mut row_scores = [0.0_f32; 8];
    for r in 3..=6_usize {
        let l_out = face_px(1, r);
        let l_in = face_px(2, r);
        let nose_l = face_px(3, r);
        let nose_r = face_px(4, r);
        let r_in = face_px(5, r);
        let r_out = face_px(6, r);

        let eye_contrast =
            (dist_skin(l_out) + dist_skin(l_in) + dist_skin(r_out) + dist_skin(r_in)) * 0.25;
        let internal_contrast = (color_dist(l_out, l_in) + color_dist(r_out, r_in)) * 0.5;
        let sym_in = (255.0 - color_dist(l_in, r_in)).max(0.0);
        let sym_out = (255.0 - color_dist(l_out, r_out)).max(0.0);
        let nose_sep = (color_dist(l_in, nose_l) + color_dist(r_in, nose_r)) * 0.5;
        // Prefer rows where the nose bridge resembles skin and eyes differ clearly from the nose.
        let nose_is_skin = (180.0 - (dist_skin(nose_l) + dist_skin(nose_r)) * 0.5).max(0.0);

        if eye_contrast > 14.0 && nose_sep > 12.0 {
            let row_bias = if r >= 4 { 1.12 } else { 0.85 };
            row_scores[r] = (eye_contrast * 1.15
                + internal_contrast * 0.75
                + nose_sep * 0.45
                + nose_is_skin * 0.35
                + (sym_in + sym_out) * 0.20)
                * row_bias;
        }
    }

    let mut best_r = 4_usize;
    let mut best_score = -1.0_f32;
    for (r, &sc) in row_scores.iter().enumerate() {
        if sc > best_score {
            best_score = sc;
            best_r = r;
        }
    }
    if best_score <= 0.0 {
        return -3.0;
    }

    // Support 2px-tall eyes (e.g. rows 4+5 or 5+6 both strong): blend toward their midpoint.
    let mut weighted_row = best_r as f32 * best_score;
    let mut total_w = best_score;
    for adj in [best_r.saturating_sub(1), (best_r + 1).min(6)] {
        if adj != best_r && row_scores[adj] > best_score * 0.62 {
            weighted_row += adj as f32 * row_scores[adj];
            total_w += row_scores[adj];
        }
    }
    let eye_row = weighted_row / total_w;
    // Face row `r` (0 at top of head y=-8, 7 at chin y=-1): center of row `r` is `-8.0 + (r + 0.5)`.
    (-8.0 + eye_row + 0.5).clamp(-4.8, -1.6)
}

pub(super) fn build_shades_entry() -> Option<CosmeticEntry> {
    let png_b64 = make_shades_png_b64()?;
    parse_entry(
        "astucy_shades",
        "Óculos Astucy",
        "Full-black shades with auto eye-detect & bounce",
        0x111827,
        json!({
            "format": 1,
            "id": "astucy_shades",
            "slot": "head",
            "bone": "head",
            "texture": { "png": png_b64 },
            "parts": [
                {
                    "name": "frame",
                    "bone": "head",
                    "pivot": [0, 0, 0],
                    "cubes": [
                        // Left & right full-black lenses (clear base head +-4.0 & 3D hat +-4.5)
                        { "origin": [-4.35, -0.92, -4.82], "size": [3.55, 1.85, 0.48], "uv": [0, 0] },
                        { "origin": [0.80,  -0.92, -4.82], "size": [3.55, 1.85, 0.48], "uv": [0, 0] },
                        // Sleek top brow bar & nose bridge
                        { "origin": [-4.52, -1.06, -4.88], "size": [9.04, 0.34, 0.54], "uv": [0, 0] },
                        { "origin": [-0.88, -0.68, -4.78], "size": [1.76, 0.64, 0.44], "uv": [0, 0] },
                        // Side temple arms & ear hooks
                        { "origin": [-4.72, -0.84, -4.64], "size": [0.36, 0.44, 6.12], "uv": [0, 0] },
                        { "origin": [4.36,  -0.84, -4.64], "size": [0.36, 0.44, 6.12], "uv": [0, 0] },
                        { "origin": [-4.72, -0.42,  1.06], "size": [0.36, 0.78, 0.42], "uv": [0, 0] },
                        { "origin": [4.36,  -0.42,  1.06], "size": [0.36, 0.78, 0.42], "uv": [0, 0] }
                    ]
                }
            ]
        }),
    )
}

pub(super) fn load_catalog() -> Vec<CosmeticEntry> {
    let mut list = Vec::with_capacity(18);

    // Top 8 appear on the [B] radial wheel in order:
    // 1. Rebolando, 2. Floss Dance, 3. The Griddy, 4. Shuffle,
    // 5. Hype Dance, 6. Breakdance, 7. Backflip, 8. Wave.

    if let Some(e) = parse_entry(
        "astucy_dance_rebolando",
        "Rebolando",
        "Articulated hip-roll groove loop",
        0xF43F5E,
        json!({
            "format": 1,
            "id": "astucy_dance_rebolando",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 28,
                "loop": true,
                "blend": 4,
                "tracks": [
                    {
                        "part": "root",
                        "keys": [
                            { "t": 0,  "offset": [-2.2, 0.2, -0.8] },
                            { "t": 7,  "offset": [0.0, -1.6, 1.0] },
                            { "t": 14, "offset": [2.2, 0.2, -0.8] },
                            { "t": 21, "offset": [0.0, -1.6, 1.0] },
                            { "t": 28, "offset": [-2.2, 0.2, -0.8] }
                        ]
                    },
                    {
                        "part": "body",
                        "keys": [
                            { "t": 0,  "rotation": [26, -15, -14] },
                            { "t": 7,  "rotation": [32, 0, 0] },
                            { "t": 14, "rotation": [26, 15, 14] },
                            { "t": 21, "rotation": [22, 0, 0] },
                            { "t": 28, "rotation": [26, -15, -14] }
                        ]
                    },
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0,  "offset": [-1.2, 0.9, 4.6], "rotation": [-16, 10, 8] },
                            { "t": 7,  "offset": [0.0, 1.4, 5.4],  "rotation": [-20, 0, 0] },
                            { "t": 14, "offset": [1.2, 0.9, 4.6],  "rotation": [-16, -10, -8] },
                            { "t": 21, "offset": [0.0, 0.6, 4.0],  "rotation": [-12, 0, 0] },
                            { "t": 28, "offset": [-1.2, 0.9, 4.6], "rotation": [-16, 10, 8] }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0,  "offset": [-0.8, 0.5, 4.0], "rotation": [-42, -14, 24] },
                            { "t": 7,  "offset": [-0.4, 1.1, 4.8], "rotation": [-52, -8, 30] },
                            { "t": 14, "offset": [0.4, 0.5, 3.8],  "rotation": [-36, -18, 20] },
                            { "t": 21, "offset": [-0.2, 0.3, 3.5], "rotation": [-40, -10, 22] },
                            { "t": 28, "offset": [-0.8, 0.5, 4.0], "rotation": [-42, -14, 24] }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0,  "offset": [-0.4, 0.5, 3.8], "rotation": [-36, 18, -20] },
                            { "t": 7,  "offset": [0.4, 1.1, 4.8],  "rotation": [-52, 8, -30] },
                            { "t": 14, "offset": [0.8, 0.5, 4.0],  "rotation": [-42, 14, -24] },
                            { "t": 21, "offset": [0.2, 0.3, 3.5],  "rotation": [-40, 10, -22] },
                            { "t": 28, "offset": [-0.4, 0.5, 3.8], "rotation": [-36, 18, -20] }
                        ]
                    },
                    {
                        "part": "right_leg",
                        "keys": [
                            { "t": 0,  "offset": [-0.5, 0.0, 0.0], "rotation": [-34, 0, 12] },
                            { "t": 7,  "offset": [0.0, -0.8, 0.0], "rotation": [-44, 0, 8] },
                            { "t": 14, "offset": [0.5, 0.0, 0.0],  "rotation": [-24, 0, 4] },
                            { "t": 21, "offset": [0.0, -0.6, 0.0], "rotation": [-40, 0, 10] },
                            { "t": 28, "offset": [-0.5, 0.0, 0.0], "rotation": [-34, 0, 12] }
                        ]
                    },
                    {
                        "part": "left_leg",
                        "keys": [
                            { "t": 0,  "offset": [-0.5, 0.0, 0.0], "rotation": [-24, 0, -4] },
                            { "t": 7,  "offset": [0.0, -0.8, 0.0], "rotation": [-44, 0, -8] },
                            { "t": 14, "offset": [0.5, 0.0, 0.0],  "rotation": [-34, 0, -12] },
                            { "t": 21, "offset": [0.0, -0.6, 0.0], "rotation": [-40, 0, -10] },
                            { "t": 28, "offset": [-0.5, 0.0, 0.0], "rotation": [-24, 0, -4] }
                        ]
                    }
                ]
            }
        }),
    ) {
        list.push(e);
    }

    if let Some(e) = parse_entry(
        "astucy_dance_floss",
        "Floss Dance",
        "Fluid hip-sway & arm-swing floss",
        0xEC4899,
        json!({
            "format": 1,
            "id": "astucy_dance_floss",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 32,
                "loop": true,
                "blend": 4,
                "tracks": [
                    {
                        "part": "root",
                        "keys": [
                            { "t": 0,  "offset": [-2.2, 0.0, 0.0] },
                            { "t": 8,  "offset": [0.0, -1.2, 0.0] },
                            { "t": 16, "offset": [2.2, 0.0, 0.0] },
                            { "t": 24, "offset": [0.0, -1.2, 0.0] },
                            { "t": 32, "offset": [-2.2, 0.0, 0.0] }
                        ]
                    },
                    {
                        "part": "body",
                        "keys": [
                            { "t": 0,  "rotation": [4, -14, -9] },
                            { "t": 16, "rotation": [4, 14, 9] },
                            { "t": 32, "rotation": [4, -14, -9] }
                        ]
                    },
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0,  "offset": [-1.0, 0.1, 0.8], "rotation": [4, 10, 5] },
                            { "t": 16, "offset": [1.0, 0.1, 0.8],  "rotation": [4, -10, -5] },
                            { "t": 32, "offset": [-1.0, 0.1, 0.8], "rotation": [4, 10, 5] }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0,  "offset": [-0.5, 0.2, 0.8], "rotation": [-42, -26, 20] },
                            { "t": 8,  "offset": [0.0, 0.0, 0.0],  "rotation": [0, 0, 32] },
                            { "t": 16, "offset": [0.5, 0.2, -0.8], "rotation": [42, 22, -16] },
                            { "t": 24, "offset": [0.0, 0.0, 0.0],  "rotation": [0, 0, 32] },
                            { "t": 32, "offset": [-0.5, 0.2, 0.8], "rotation": [-42, -26, 20] }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0,  "offset": [-0.5, 0.2, -0.8], "rotation": [42, -22, 16] },
                            { "t": 8,  "offset": [0.0, 0.0, 0.0],   "rotation": [0, 0, -32] },
                            { "t": 16, "offset": [0.5, 0.2, 0.8],   "rotation": [-42, 26, -20] },
                            { "t": 24, "offset": [0.0, 0.0, 0.0],   "rotation": [0, 0, -32] },
                            { "t": 32, "offset": [-0.5, 0.2, -0.8], "rotation": [42, -22, 16] }
                        ]
                    },
                    {
                        "part": "right_leg",
                        "keys": [
                            { "t": 0,  "rotation": [6, 0, 8] },
                            { "t": 16, "rotation": [-6, 0, -4] },
                            { "t": 32, "rotation": [6, 0, 8] }
                        ]
                    },
                    {
                        "part": "left_leg",
                        "keys": [
                            { "t": 0,  "rotation": [-6, 0, 4] },
                            { "t": 16, "rotation": [6, 0, -8] },
                            { "t": 32, "rotation": [-6, 0, 4] }
                        ]
                    }
                ]
            }
        }),
    ) {
        list.push(e);
    }

    if let Some(e) = parse_entry(
        "astucy_dance_griddy",
        "The Griddy",
        "Articulated heel-toe & arm swing",
        0x22D3EE,
        json!({
            "format": 1,
            "id": "astucy_dance_griddy",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 36,
                "loop": true,
                "blend": 4,
                "tracks": [
                    {
                        "part": "root",
                        "keys": [
                            { "t": 0,  "offset": [-0.8, 0.0, 0.0] },
                            { "t": 9,  "offset": [0.0, -2.8, 0.0] },
                            { "t": 18, "offset": [0.8, 0.0, 0.0] },
                            { "t": 27, "offset": [0.0, -2.8, 0.0] },
                            { "t": 36, "offset": [-0.8, 0.0, 0.0] }
                        ]
                    },
                    {
                        "part": "body",
                        "keys": [
                            { "t": 0,  "rotation": [12, -12, -6] },
                            { "t": 9,  "rotation": [16, 0, 0] },
                            { "t": 18, "rotation": [12, 12, 6] },
                            { "t": 27, "rotation": [16, 0, 0] },
                            { "t": 36, "rotation": [12, -12, -6] }
                        ]
                    },
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0,  "offset": [-0.6, 0.3, 2.2], "rotation": [-8, 10, 4] },
                            { "t": 9,  "offset": [0.0, 0.5, 3.0],  "rotation": [6, 0, 0] },
                            { "t": 18, "offset": [0.6, 0.3, 2.2],  "rotation": [-8, -10, -4] },
                            { "t": 27, "offset": [0.0, 0.5, 3.0],  "rotation": [6, 0, 0] },
                            { "t": 36, "offset": [-0.6, 0.3, 2.2], "rotation": [-8, 10, 4] }
                        ]
                    },
                    {
                        "part": "right_leg",
                        "keys": [
                            { "t": 0,  "rotation": [-34, 0, 6] },
                            { "t": 9,  "rotation": [10, 0, 2] },
                            { "t": 18, "rotation": [32, 0, 0] },
                            { "t": 27, "rotation": [10, 0, 2] },
                            { "t": 36, "rotation": [-34, 0, 6] }
                        ]
                    },
                    {
                        "part": "left_leg",
                        "keys": [
                            { "t": 0,  "rotation": [32, 0, 0] },
                            { "t": 9,  "rotation": [10, 0, -2] },
                            { "t": 18, "rotation": [-34, 0, -6] },
                            { "t": 27, "rotation": [10, 0, -2] },
                            { "t": 36, "rotation": [32, 0, 0] }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0,  "offset": [0.0, 0.3, 2.0], "rotation": [-66, 16, 18] },
                            { "t": 9,  "offset": [0.0, 0.4, 2.6], "rotation": [-16, 0, 14] },
                            { "t": 18, "offset": [0.0, 0.2, 1.8], "rotation": [44, -10, 12] },
                            { "t": 27, "offset": [0.0, 0.4, 2.6], "rotation": [-16, 0, 14] },
                            { "t": 36, "offset": [0.0, 0.3, 2.0], "rotation": [-66, 16, 18] }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0,  "offset": [0.0, 0.2, 1.8], "rotation": [44, 10, -12] },
                            { "t": 9,  "offset": [0.0, 0.4, 2.6], "rotation": [-16, 0, -14] },
                            { "t": 18, "offset": [0.0, 0.3, 2.0], "rotation": [-66, -16, -18] },
                            { "t": 27, "offset": [0.0, 0.4, 2.6], "rotation": [-16, 0, -14] },
                            { "t": 36, "offset": [0.0, 0.2, 1.8], "rotation": [44, 10, -12] }
                        ]
                    }
                ]
            }
        }),
    ) {
        list.push(e);
    }

    if let Some(e) = parse_entry(
        "astucy_dance_shuffle",
        "Shuffle",
        "Crisp footwork shuffle with bounce",
        0xFACC15,
        json!({
            "format": 1,
            "id": "astucy_dance_shuffle",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 28,
                "loop": true,
                "blend": 4,
                "tracks": [
                    {
                        "part": "root",
                        "keys": [
                            { "t": 0,  "offset": [-1.2, 0.0, 0.0] },
                            { "t": 7,  "offset": [0.0, -3.0, 0.0] },
                            { "t": 14, "offset": [1.2, 0.0, 0.0] },
                            { "t": 21, "offset": [0.0, -3.0, 0.0] },
                            { "t": 28, "offset": [-1.2, 0.0, 0.0] }
                        ]
                    },
                    {
                        "part": "body",
                        "keys": [
                            { "t": 0,  "rotation": [8, 16, -5] },
                            { "t": 14, "rotation": [8, -16, 5] },
                            { "t": 28, "rotation": [8, 16, -5] }
                        ]
                    },
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0,  "offset": [-0.5, 0.2, 1.5], "rotation": [-5, -12, 4] },
                            { "t": 7,  "offset": [0.0, 0.2, 1.5],  "rotation": [5, 0, 0] },
                            { "t": 14, "offset": [0.5, 0.2, 1.5],  "rotation": [-5, 12, -4] },
                            { "t": 21, "offset": [0.0, 0.2, 1.5],  "rotation": [5, 0, 0] },
                            { "t": 28, "offset": [-0.5, 0.2, 1.5], "rotation": [-5, -12, 4] }
                        ]
                    },
                    {
                        "part": "right_leg",
                        "keys": [
                            { "t": 0,  "rotation": [38, 0, 12] },
                            { "t": 7,  "rotation": [-8, 0, 4] },
                            { "t": 14, "rotation": [-40, 0, -4] },
                            { "t": 21, "rotation": [6, 0, 4] },
                            { "t": 28, "rotation": [38, 0, 12] }
                        ]
                    },
                    {
                        "part": "left_leg",
                        "keys": [
                            { "t": 0,  "rotation": [-40, 0, 4] },
                            { "t": 7,  "rotation": [6, 0, -4] },
                            { "t": 14, "rotation": [38, 0, -12] },
                            { "t": 21, "rotation": [-8, 0, -4] },
                            { "t": 28, "rotation": [-40, 0, 4] }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0,  "offset": [0.0, 0.2, 1.4], "rotation": [-40, 0, 22] },
                            { "t": 14, "offset": [0.0, 0.2, 1.4], "rotation": [34, 0, 14] },
                            { "t": 28, "offset": [0.0, 0.2, 1.4], "rotation": [-40, 0, 22] }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0,  "offset": [0.0, 0.2, 1.4], "rotation": [34, 0, -14] },
                            { "t": 14, "offset": [0.0, 0.2, 1.4], "rotation": [-40, 0, -22] },
                            { "t": 28, "offset": [0.0, 0.2, 1.4], "rotation": [34, 0, -14] }
                        ]
                    }
                ]
            }
        }),
    ) {
        list.push(e);
    }

    if let Some(e) = parse_entry(
        "astucy_dance_hype",
        "Hype Dance",
        "Energetic kicks, torso groove & pumps",
        0xEF4444,
        json!({
            "format": 1,
            "id": "astucy_dance_hype",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 32,
                "loop": true,
                "blend": 4,
                "tracks": [
                    {
                        "part": "root",
                        "keys": [
                            { "t": 0,  "offset": [0.0, 0.0, 0.0] },
                            { "t": 8,  "offset": [0.0, -3.2, 0.0] },
                            { "t": 16, "offset": [0.0, 0.0, 0.0] },
                            { "t": 24, "offset": [0.0, -3.2, 0.0] },
                            { "t": 32, "offset": [0.0, 0.0, 0.0] }
                        ]
                    },
                    {
                        "part": "body",
                        "keys": [
                            { "t": 0,  "rotation": [-8, -14, -10] },
                            { "t": 8,  "rotation": [8, 0, 0] },
                            { "t": 16, "rotation": [-8, 14, 10] },
                            { "t": 24, "rotation": [8, 0, 0] },
                            { "t": 32, "rotation": [-8, -14, -10] }
                        ]
                    },
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0,  "offset": [-0.8, 0.2, -1.2], "rotation": [6, 12, 7] },
                            { "t": 8,  "offset": [0.0, 0.2, 1.4],   "rotation": [-10, 0, 0] },
                            { "t": 16, "offset": [0.8, 0.2, -1.2],  "rotation": [6, -12, -7] },
                            { "t": 24, "offset": [0.0, 0.2, 1.4],   "rotation": [-10, 0, 0] },
                            { "t": 32, "offset": [-0.8, 0.2, -1.2], "rotation": [6, 12, 7] }
                        ]
                    },
                    {
                        "part": "right_leg",
                        "keys": [
                            { "t": 0,  "rotation": [-48, 0, 12] },
                            { "t": 16, "rotation": [26, 0, 4] },
                            { "t": 32, "rotation": [-48, 0, 12] }
                        ]
                    },
                    {
                        "part": "left_leg",
                        "keys": [
                            { "t": 0,  "rotation": [26, 0, -4] },
                            { "t": 16, "rotation": [-48, 0, -12] },
                            { "t": 32, "rotation": [26, 0, -4] }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0,  "offset": [-0.6, 0.0, -1.0], "rotation": [-142, 12, 28] },
                            { "t": 16, "offset": [0.6, 0.0, -1.0],  "rotation": [-34, -10, 14] },
                            { "t": 32, "offset": [-0.6, 0.0, -1.0], "rotation": [-142, 12, 28] }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0,  "offset": [-0.6, 0.0, -1.0], "rotation": [-34, 10, -14] },
                            { "t": 16, "offset": [0.6, 0.0, -1.0],  "rotation": [-142, -12, -28] },
                            { "t": 32, "offset": [-0.6, 0.0, -1.0], "rotation": [-34, 10, -14] }
                        ]
                    }
                ]
            }
        }),
    ) {
        list.push(e);
    }

    if let Some(e) = parse_entry(
        "astucy_dance_spin",
        "Breakdance",
        "Dynamic 360 flare spin",
        0xF97316,
        json!({
            "format": 1,
            "id": "astucy_dance_spin",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 36,
                "loop": true,
                "blend": 4,
                "tracks": [
                    {
                        "part": "root",
                        "keys": [
                            { "t": 0,  "offset": [0.0, -6.5, 0.0], "rotation": [14, 0, 0] },
                            { "t": 18, "offset": [0.0, -9.5, 0.0], "rotation": [14, 180, 0] },
                            { "t": 36, "offset": [0.0, -6.5, 0.0], "rotation": [14, 360, 0] }
                        ]
                    },
                    {
                        "part": "body",
                        "keys": [
                            { "t": 0,  "rotation": [14, 0, 10] },
                            { "t": 18, "rotation": [14, 0, -10] },
                            { "t": 36, "rotation": [14, 0, 10] }
                        ]
                    },
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0,  "offset": [0.6, 0.4, 2.4],  "rotation": [-16, 0, -8] },
                            { "t": 18, "offset": [-0.6, 0.4, 2.4], "rotation": [-16, 0, 8] },
                            { "t": 36, "offset": [0.6, 0.4, 2.4],  "rotation": [-16, 0, -8] }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0,  "offset": [0.0, 0.4, 2.2], "rotation": [-30, 0, 88] },
                            { "t": 18, "offset": [0.0, 0.4, 2.2], "rotation": [-52, 0, 102] },
                            { "t": 36, "offset": [0.0, 0.4, 2.2], "rotation": [-30, 0, 88] }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0,  "offset": [0.0, 0.4, 2.2], "rotation": [-52, 0, -102] },
                            { "t": 18, "offset": [0.0, 0.4, 2.2], "rotation": [-30, 0, -88] },
                            { "t": 36, "offset": [0.0, 0.4, 2.2], "rotation": [-52, 0, -102] }
                        ]
                    },
                    {
                        "part": "right_leg",
                        "keys": [
                            { "t": 0,  "rotation": [-42, 0, 28] },
                            { "t": 18, "rotation": [22, 0, 14] },
                            { "t": 36, "rotation": [-42, 0, 28] }
                        ]
                    },
                    {
                        "part": "left_leg",
                        "keys": [
                            { "t": 0,  "rotation": [22, 0, -14] },
                            { "t": 18, "rotation": [-42, 0, -28] },
                            { "t": 36, "rotation": [22, 0, -14] }
                        ]
                    }
                ]
            }
        }),
    ) {
        list.push(e);
    }

    if let Some(e) = parse_entry(
        "astucy_emote_backflip",
        "Backflip",
        "High-jump acrobatic 360 backflip",
        0xF97316,
        json!({
            "format": 1,
            "id": "astucy_emote_backflip",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 42,
                "loop": false,
                "blend": 4,
                "tracks": [
                    {
                        "part": "root",
                        "keys": [
                            { "t": 0,  "offset": [0.0, 0.0, 0.0],   "rotation": [0, 0, 0],    "ease": "in_out" },
                            { "t": 6,  "offset": [0.0, 3.8, 0.0],   "rotation": [12, 0, 0],   "ease": "in_out" },
                            { "t": 19, "offset": [0.0, -18.5, 0.0], "rotation": [-180, 0, 0], "ease": "smooth" },
                            { "t": 31, "offset": [0.0, 3.2, 0.0],   "rotation": [-360, 0, 0], "ease": "in_out" },
                            { "t": 42, "offset": [0.0, 0.0, 0.0],   "rotation": [-360, 0, 0], "ease": "in_out" }
                        ]
                    },
                    {
                        "part": "body",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 6,  "rotation": [22, 0, 0],  "ease": "in_out" },
                            { "t": 19, "rotation": [-14, 0, 0], "ease": "smooth" },
                            { "t": 31, "rotation": [18, 0, 0],  "ease": "in_out" },
                            { "t": 42 }
                        ]
                    },
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 6,  "offset": [0.0, 0.9, 4.0],  "rotation": [-12, 0, 0], "ease": "in_out" },
                            { "t": 19, "offset": [0.0, 0.4, -2.2], "rotation": [-22, 0, 0], "ease": "smooth" },
                            { "t": 31, "offset": [0.0, 0.7, 3.2],  "rotation": [10, 0, 0],  "ease": "in_out" },
                            { "t": 42 }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 6,  "offset": [0.0, 0.8, 3.6],  "rotation": [58, 0, 14],   "ease": "in_out" },
                            { "t": 12, "offset": [0.0, 0.0, 0.0],  "rotation": [-165, 0, 22], "ease": "smooth" },
                            { "t": 19, "offset": [0.0, 0.2, -1.8], "rotation": [-78, 0, 32],  "ease": "smooth" },
                            { "t": 31, "offset": [0.0, 0.6, 2.8],  "rotation": [-24, 0, 38],  "ease": "in_out" },
                            { "t": 42 }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 6,  "offset": [0.0, 0.8, 3.6],  "rotation": [58, 0, -14],   "ease": "in_out" },
                            { "t": 12, "offset": [0.0, 0.0, 0.0],  "rotation": [-165, 0, -22], "ease": "smooth" },
                            { "t": 19, "offset": [0.0, 0.2, -1.8], "rotation": [-78, 0, -32],  "ease": "smooth" },
                            { "t": 31, "offset": [0.0, 0.6, 2.8],  "rotation": [-24, 0, -38],  "ease": "in_out" },
                            { "t": 42 }
                        ]
                    },
                    {
                        "part": "right_leg",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 6,  "rotation": [-36, 0, 6], "ease": "in_out" },
                            { "t": 19, "rotation": [-78, 0, 8], "ease": "smooth" },
                            { "t": 31, "rotation": [-28, 0, 6], "ease": "in_out" },
                            { "t": 42 }
                        ]
                    },
                    {
                        "part": "left_leg",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 6,  "rotation": [-36, 0, -6], "ease": "in_out" },
                            { "t": 19, "rotation": [-78, 0, -8], "ease": "smooth" },
                            { "t": 31, "rotation": [-28, 0, -6], "ease": "in_out" },
                            { "t": 42 }
                        ]
                    }
                ]
            }
        }),
    ) {
        list.push(e);
    }

    if let Some(e) = parse_entry(
        "astucy_emote_wave",
        "Wave",
        "Natural friendly wave",
        0x38BDF8,
        json!({
            "format": 1,
            "id": "astucy_emote_wave",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 44,
                "loop": false,
                "blend": 5,
                "tracks": [
                    {
                        "part": "body",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 10, "rotation": [0, -10, -6], "ease": "smooth" },
                            { "t": 34, "rotation": [0, -8, -4],  "ease": "in_out" },
                            { "t": 44 }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 9,  "offset": [-0.8, 0.2, -0.4], "rotation": [-18, 0, 152], "ease": "smooth" },
                            { "t": 17, "offset": [-0.8, 0.2, -0.4], "rotation": [-18, 0, 118], "ease": "smooth" },
                            { "t": 25, "offset": [-0.8, 0.2, -0.4], "rotation": [-18, 0, 154], "ease": "smooth" },
                            { "t": 33, "offset": [-0.8, 0.2, -0.4], "rotation": [-18, 0, 122], "ease": "in_out" },
                            { "t": 44 }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 10, "offset": [0.8, 0.2, 0.4], "rotation": [8, 0, -10], "ease": "in_out" },
                            { "t": 34, "offset": [0.8, 0.2, 0.4], "rotation": [8, 0, -10], "ease": "in_out" },
                            { "t": 44 }
                        ]
                    },
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 12, "offset": [-0.9, 0.1, 0.0], "rotation": [-5, -10, -8], "ease": "smooth" },
                            { "t": 32, "offset": [-0.7, 0.1, 0.0], "rotation": [-5, -4, 6],   "ease": "in_out" },
                            { "t": 44 }
                        ]
                    }
                ]
            }
        }),
    ) {
        list.push(e);
    }

    if let Some(e) = parse_entry(
        "astucy_dance_clap",
        "Clap",
        "Warm rhythmic applause",
        0x38BDF8,
        json!({
            "format": 1,
            "id": "astucy_dance_clap",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 24,
                "loop": true,
                "blend": 4,
                "tracks": [
                    {
                        "part": "body",
                        "keys": [
                            { "t": 0,  "rotation": [6, -6, 0] },
                            { "t": 12, "rotation": [2, 6, 0] },
                            { "t": 24, "rotation": [6, -6, 0] }
                        ]
                    },
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0,  "offset": [0.0, 0.1, 1.0], "rotation": [6, 6, 0] },
                            { "t": 12, "offset": [0.0, 0.0, 0.4], "rotation": [-4, -6, 0] },
                            { "t": 24, "offset": [0.0, 0.1, 1.0], "rotation": [6, 6, 0] }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0,  "offset": [0.0, 0.2, 1.0], "rotation": [-68, -26, 14] },
                            { "t": 12, "offset": [0.0, 0.1, 0.4], "rotation": [-60, -2, 24] },
                            { "t": 24, "offset": [0.0, 0.2, 1.0], "rotation": [-68, -26, 14] }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0,  "offset": [0.0, 0.2, 1.0], "rotation": [-68, 26, -14] },
                            { "t": 12, "offset": [0.0, 0.1, 0.4], "rotation": [-60, 2, -24] },
                            { "t": 24, "offset": [0.0, 0.2, 1.0], "rotation": [-68, 26, -14] }
                        ]
                    }
                ]
            }
        }),
    ) {
        list.push(e);
    }

    if let Some(e) = parse_entry(
        "astucy_emote_dab",
        "Dab",
        "Clean dynamic dab pose",
        0xF472B6,
        json!({
            "format": 1,
            "id": "astucy_emote_dab",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 38,
                "loop": false,
                "blend": 4,
                "tracks": [
                    {
                        "part": "root",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 8,  "offset": [0.0, 1.8, 0.0], "ease": "in_out" },
                            { "t": 27, "offset": [0.0, 1.8, 0.0], "ease": "in_out" },
                            { "t": 38 }
                        ]
                    },
                    {
                        "part": "body",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 8,  "rotation": [12, 24, -10], "ease": "in_out" },
                            { "t": 27, "rotation": [12, 24, -10], "ease": "in_out" },
                            { "t": 38 }
                        ]
                    },
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 8,  "offset": [-1.2, 0.3, 2.2], "rotation": [28, 34, 16], "ease": "in_out" },
                            { "t": 27, "offset": [-1.2, 0.3, 2.2], "rotation": [28, 34, 16], "ease": "in_out" },
                            { "t": 38 }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 8,  "offset": [-1.2, 0.4, 1.4], "rotation": [-82, 42, -24], "ease": "in_out" },
                            { "t": 27, "offset": [-1.2, 0.4, 1.4], "rotation": [-82, 42, -24], "ease": "in_out" },
                            { "t": 38 }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 8,  "offset": [-0.6, 0.2, 2.8], "rotation": [-128, -16, -34], "ease": "in_out" },
                            { "t": 27, "offset": [-0.6, 0.2, 2.8], "rotation": [-128, -16, -34], "ease": "in_out" },
                            { "t": 38 }
                        ]
                    },
                    {
                        "part": "right_leg",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 8,  "rotation": [-16, 0, 12], "ease": "in_out" },
                            { "t": 27, "rotation": [-16, 0, 12], "ease": "in_out" },
                            { "t": 38 }
                        ]
                    },
                    {
                        "part": "left_leg",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 8,  "rotation": [12, 0, -10], "ease": "in_out" },
                            { "t": 27, "rotation": [12, 0, -10], "ease": "in_out" },
                            { "t": 38 }
                        ]
                    }
                ]
            }
        }),
    ) {
        list.push(e);
    }

    if let Some(e) = parse_entry(
        "astucy_emote_salute",
        "Salute",
        "Crisp respectful salute",
        0x22C55E,
        json!({
            "format": 1,
            "id": "astucy_emote_salute",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 42,
                "loop": false,
                "blend": 5,
                "tracks": [
                    {
                        "part": "body",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 10, "rotation": [-3, 0, 0], "ease": "in_out" },
                            { "t": 32, "rotation": [-3, 0, 0], "ease": "in_out" },
                            { "t": 42 }
                        ]
                    },
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 10, "offset": [0.0, 0.0, -0.5], "rotation": [-6, 0, 0], "ease": "in_out" },
                            { "t": 32, "offset": [0.0, 0.0, -0.5], "rotation": [-6, 0, 0], "ease": "in_out" },
                            { "t": 42 }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 10, "offset": [0.0, 0.0, -0.5], "rotation": [-116, -26, 14], "ease": "in_out" },
                            { "t": 32, "offset": [0.0, 0.0, -0.5], "rotation": [-116, -26, 14], "ease": "in_out" },
                            { "t": 42 }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 10, "offset": [0.0, 0.0, -0.5], "rotation": [8, 0, -6], "ease": "in_out" },
                            { "t": 32, "offset": [0.0, 0.0, -0.5], "rotation": [8, 0, -6], "ease": "in_out" },
                            { "t": 42 }
                        ]
                    }
                ]
            }
        }),
    ) {
        list.push(e);
    }

    if let Some(e) = parse_entry(
        "astucy_emote_victory",
        "Victory Hop",
        "Smooth celebration spin & cheer",
        0xA855F7,
        json!({
            "format": 1,
            "id": "astucy_emote_victory",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 44,
                "loop": false,
                "blend": 5,
                "tracks": [
                    {
                        "part": "root",
                        "keys": [
                            { "t": 0,  "offset": [0.0, 0.0, 0.0],   "rotation": [0, 0, 0],   "ease": "in_out" },
                            { "t": 5,  "offset": [0.0, 2.2, 0.0],   "rotation": [0, 0, 0],   "ease": "in_out" },
                            { "t": 14, "offset": [0.0, -11.0, 0.0], "rotation": [0, 180, 0], "ease": "smooth" },
                            { "t": 24, "offset": [0.0, 2.0, 0.0],   "rotation": [0, 360, 0], "ease": "in_out" },
                            { "t": 32, "offset": [0.0, -5.5, 0.0],  "rotation": [0, 360, 0], "ease": "in_out" },
                            { "t": 44, "offset": [0.0, 0.0, 0.0],   "rotation": [0, 360, 0], "ease": "in_out" }
                        ]
                    },
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 14, "rotation": [-16, 0, 0], "ease": "in_out" },
                            { "t": 32, "rotation": [-12, 0, 0], "ease": "in_out" },
                            { "t": 44 }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 10, "rotation": [-22, 0, 158], "ease": "in_out" },
                            { "t": 34, "rotation": [-18, 0, 148], "ease": "in_out" },
                            { "t": 44 }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 10, "rotation": [-22, 0, -158], "ease": "in_out" },
                            { "t": 34, "rotation": [-18, 0, -148], "ease": "in_out" },
                            { "t": 44 }
                        ]
                    },
                    {
                        "part": "right_leg",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 14, "rotation": [-32, 0, 10], "ease": "in_out" },
                            { "t": 24, "rotation": [0, 0, 0],    "ease": "in_out" },
                            { "t": 44 }
                        ]
                    },
                    {
                        "part": "left_leg",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 14, "rotation": [-32, 0, -10], "ease": "in_out" },
                            { "t": 24, "rotation": [0, 0, 0],     "ease": "in_out" },
                            { "t": 44 }
                        ]
                    }
                ]
            }
        }),
    ) {
        list.push(e);
    }

    if let Some(e) = parse_entry(
        "astucy_emote_bow",
        "Respect Bow",
        "Graceful polite duel bow",
        0x60A5FA,
        json!({
            "format": 1,
            "id": "astucy_emote_bow",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 44,
                "loop": false,
                "blend": 6,
                "tracks": [
                    {
                        "part": "body",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 14, "rotation": [28, 0, 0], "ease": "in_out" },
                            { "t": 30, "rotation": [28, 0, 0], "ease": "in_out" },
                            { "t": 44 }
                        ]
                    },
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 14, "offset": [0.0, 1.2, 5.2], "rotation": [20, 0, 0], "ease": "in_out" },
                            { "t": 30, "offset": [0.0, 1.2, 5.2], "rotation": [20, 0, 0], "ease": "in_out" },
                            { "t": 44 }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 14, "offset": [0.0, 1.0, 4.4], "rotation": [-42, -24, -14], "ease": "in_out" },
                            { "t": 30, "offset": [0.0, 1.0, 4.4], "rotation": [-42, -24, -14], "ease": "in_out" },
                            { "t": 44 }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0,  "ease": "in_out" },
                            { "t": 14, "offset": [0.0, 1.0, 4.4], "rotation": [16, 0, -10], "ease": "in_out" },
                            { "t": 30, "offset": [0.0, 1.0, 4.4], "rotation": [16, 0, -10], "ease": "in_out" },
                            { "t": 44 }
                        ]
                    }
                ]
            }
        }),
    ) {
        list.push(e);
    }

    if let Some(e) = parse_entry(
        "astucy_emote_tpose",
        "T-Pose",
        "Assert dominance with subtle hover",
        0xEAB308,
        json!({
            "format": 1,
            "id": "astucy_emote_tpose",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 44,
                "loop": true,
                "blend": 5,
                "tracks": [
                    {
                        "part": "root",
                        "keys": [
                            { "t": 0,  "offset": [0.0, -0.6, 0.0] },
                            { "t": 22, "offset": [0.0, -1.8, 0.0] },
                            { "t": 44, "offset": [0.0, -0.6, 0.0] }
                        ]
                    },
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0,  "rotation": [-4, 0, 0] },
                            { "t": 22, "rotation": [-7, 0, 0] },
                            { "t": 44, "rotation": [-4, 0, 0] }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0,  "rotation": [0, 0, 90] },
                            { "t": 22, "rotation": [0, 0, 94] },
                            { "t": 44, "rotation": [0, 0, 90] }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0,  "rotation": [0, 0, -90] },
                            { "t": 22, "rotation": [0, 0, -94] },
                            { "t": 44, "rotation": [0, 0, -90] }
                        ]
                    }
                ]
            }
        }),
    ) {
        list.push(e);
    }

    if let Some(e) = parse_entry(
        "astucy_emote_meditate",
        "Meditate",
        "Levitating zen meditation (looping)",
        0xA855F7,
        json!({
            "format": 1,
            "id": "astucy_emote_meditate",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 60,
                "loop": true,
                "blend": 6,
                "tracks": [
                    {
                        "part": "root",
                        "keys": [
                            { "t": 0,  "offset": [0.0, -5.0, 0.0] },
                            { "t": 30, "offset": [0.0, -8.8, 0.0] },
                            { "t": 60, "offset": [0.0, -5.0, 0.0] }
                        ]
                    },
                    {
                        "part": "body",
                        "keys": [
                            { "t": 0,  "rotation": [-2, 0, 0] },
                            { "t": 30, "rotation": [2, 0, 0] },
                            { "t": 60, "rotation": [-2, 0, 0] }
                        ]
                    },
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0,  "rotation": [10, 0, 0] },
                            { "t": 30, "rotation": [6, 0, 0] },
                            { "t": 60, "rotation": [10, 0, 0] }
                        ]
                    },
                    {
                        "part": "right_leg",
                        "keys": [
                            { "t": 0,  "rotation": [-60, -28, 6] },
                            { "t": 30, "rotation": [-64, -28, 8] },
                            { "t": 60, "rotation": [-60, -28, 6] }
                        ]
                    },
                    {
                        "part": "left_leg",
                        "keys": [
                            { "t": 0,  "rotation": [-60, 28, -6] },
                            { "t": 30, "rotation": [-64, 28, -8] },
                            { "t": 60, "rotation": [-60, 28, -6] }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0,  "rotation": [-36, -12, 22] },
                            { "t": 30, "rotation": [-30, -12, 28] },
                            { "t": 60, "rotation": [-36, -12, 22] }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0,  "rotation": [-36, 12, -22] },
                            { "t": 30, "rotation": [-30, 12, -28] },
                            { "t": 60, "rotation": [-36, 12, -22] }
                        ]
                    }
                ]
            }
        }),
    ) {
        list.push(e);
    }

    if let Some(shades) = build_shades_entry() {
        list.push(shades);
    }

    load_custom_dir(Path::new("astucy-cosmetics"), &mut list);
    list
}

fn load_custom_dir(dir: &Path, out: &mut Vec<CosmeticEntry>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    paths.sort();

    for path in paths {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        match Item::parse(&bytes) {
            Ok(item) if item.slot == Slot::Emote => {
                let id = item.id.clone();
                let pretty = id.replace('_', " ");
                let mut chars = pretty.chars();
                let name = chars
                    .next()
                    .map_or_else(|| id.clone(), |c| c.to_uppercase().chain(chars).collect());
                if let Some(pos) = out.iter().position(|x| x.id == id) {
                    out.remove(pos);
                }
                out.push(CosmeticEntry {
                    id,
                    name,
                    desc: format!(
                        "Custom EMOTE ({})",
                        path.file_name().and_then(|s| s.to_str()).unwrap_or("json")
                    ),
                    slot: Slot::Emote,
                    accent_rgb: 0x38BDF8,
                    item: Arc::new(item),
                });
            }
            Ok(_) => {}
            Err(e) => {
                log::warn!("Astucy custom emote '{}' ignored: {e}", path.display());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_test_skin(eye_rows: &[usize]) -> Vec<u8> {
        let mut rgba = vec![0u8; 64 * 64 * 4];
        // Fill 8x8 face with warm peach skin tone
        for fy in 0..8_usize {
            for fx in 0..8_usize {
                let i = ((8 + fy) * 64 + (8 + fx)) * 4;
                rgba[i..i + 4].copy_from_slice(&[228, 182, 148, 255]);
            }
        }
        // Paint symmetric 2px eyes (sclera + dark pupil) on requested rows
        for &r in eye_rows {
            for (fx, px) in [
                (1, [250, 250, 255, 255]),
                (2, [35, 55, 130, 255]),
                (5, [35, 55, 130, 255]),
                (6, [250, 250, 255, 255]),
            ] {
                let i = ((8 + r) * 64 + (8 + fx)) * 4;
                rgba[i..i + 4].copy_from_slice(&px);
            }
        }
        rgba
    }

    #[test]
    fn all_builtin_cosmetics_parse_and_validate() {
        let catalog = load_catalog();
        let emotes = catalog.iter().filter(|c| c.slot == Slot::Emote).count();
        assert!(
            emotes >= 15,
            "expected at least 15 built-in emotes/dances, got {emotes}"
        );
        assert!(
            catalog.iter().any(|c| c.id == "astucy_dance_rebolando"),
            "expected Rebolando dance in catalog"
        );
        assert!(
            catalog
                .iter()
                .any(|c| c.id == "astucy_shades" && c.slot == Slot::Head),
            "expected astucy_shades head cosmetic in catalog"
        );
    }

    #[test]
    fn eye_detector_finds_steve_low_and_tall_eyes() {
        let steve_y = detect_skin_eye_y(&make_test_skin(&[4]));
        assert!((steve_y - (-3.5)).abs() < 0.2, "steve_y={steve_y}");

        let low_y = detect_skin_eye_y(&make_test_skin(&[5]));
        assert!((low_y - (-2.5)).abs() < 0.2, "low_y={low_y}");

        let tall_y = detect_skin_eye_y(&make_test_skin(&[4, 5]));
        assert!((tall_y - (-3.0)).abs() < 0.2, "tall_y={tall_y}");
    }
}
