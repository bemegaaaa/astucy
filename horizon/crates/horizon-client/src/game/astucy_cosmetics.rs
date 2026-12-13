//! Astucy Client curated Dances & Emotes catalog (`Slot::Emote`).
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
            log::warn!("Astucy emote '{id}' failed validation: {e}");
            None
        }
    }
}

pub(super) fn load_catalog() -> Vec<CosmeticEntry> {
    let mut list = Vec::with_capacity(16);

    // Top 8 appear on the [B] radial wheel in order:
    // 1. Floss Dance, 2. The Griddy, 3. Shuffle, 4. Hype Dance,
    // 5. Breakdance, 6. Clap, 7. Backflip, 8. Wave.

    if let Some(e) = parse_entry(
        "astucy_dance_floss",
        "Floss Dance",
        "Classic looping floss dance",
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
                            { "t": 0, "offset": [-1.2, 0, 0] },
                            { "t": 8, "offset": [1.2, 0, 0] },
                            { "t": 16, "offset": [-1.2, 0, 0] },
                            { "t": 24, "offset": [1.2, 0, 0] },
                            { "t": 32, "offset": [-1.2, 0, 0] }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0, "rotation": [-35, 0, 35] },
                            { "t": 8, "rotation": [35, 0, -25] },
                            { "t": 16, "rotation": [-35, 0, 35] },
                            { "t": 24, "rotation": [35, 0, -25] },
                            { "t": 32, "rotation": [-35, 0, 35] }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0, "rotation": [35, 0, 25] },
                            { "t": 8, "rotation": [-35, 0, -35] },
                            { "t": 16, "rotation": [35, 0, 25] },
                            { "t": 24, "rotation": [-35, 0, -35] },
                            { "t": 32, "rotation": [35, 0, 25] }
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
        "Rhythmic stepping & arm swing dance",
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
                            { "t": 0, "offset": [0, 0, 0] },
                            { "t": 9, "offset": [0, -1.8, 0] },
                            { "t": 18, "offset": [0, 0, 0] },
                            { "t": 27, "offset": [0, -1.8, 0] },
                            { "t": 36, "offset": [0, 0, 0] }
                        ]
                    },
                    {
                        "part": "right_leg",
                        "keys": [
                            { "t": 0, "rotation": [-25, 0, 0] },
                            { "t": 9, "rotation": [25, 0, 0] },
                            { "t": 18, "rotation": [-25, 0, 0] },
                            { "t": 27, "rotation": [25, 0, 0] },
                            { "t": 36, "rotation": [-25, 0, 0] }
                        ]
                    },
                    {
                        "part": "left_leg",
                        "keys": [
                            { "t": 0, "rotation": [25, 0, 0] },
                            { "t": 9, "rotation": [-25, 0, 0] },
                            { "t": 18, "rotation": [25, 0, 0] },
                            { "t": 27, "rotation": [-25, 0, 0] },
                            { "t": 36, "rotation": [25, 0, 0] }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0, "rotation": [-60, 0, -25] },
                            { "t": 9, "rotation": [40, 0, 15] },
                            { "t": 18, "rotation": [-60, 0, -25] },
                            { "t": 27, "rotation": [40, 0, 15] },
                            { "t": 36, "rotation": [-60, 0, -25] }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0, "rotation": [40, 0, -15] },
                            { "t": 9, "rotation": [-60, 0, 25] },
                            { "t": 18, "rotation": [40, 0, -15] },
                            { "t": 27, "rotation": [-60, 0, 25] },
                            { "t": 36, "rotation": [40, 0, -15] }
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
        "Fast footwork shuffle loop",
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
                            { "t": 0, "offset": [0, 0, 0] },
                            { "t": 7, "offset": [0, -2.5, 0] },
                            { "t": 14, "offset": [0, 0, 0] },
                            { "t": 21, "offset": [0, -2.5, 0] },
                            { "t": 28, "offset": [0, 0, 0] }
                        ]
                    },
                    {
                        "part": "right_leg",
                        "keys": [
                            { "t": 0, "rotation": [35, 0, 12] },
                            { "t": 14, "rotation": [-35, 0, -6] },
                            { "t": 28, "rotation": [35, 0, 12] }
                        ]
                    },
                    {
                        "part": "left_leg",
                        "keys": [
                            { "t": 0, "rotation": [-35, 0, 6] },
                            { "t": 14, "rotation": [35, 0, -12] },
                            { "t": 28, "rotation": [-35, 0, 6] }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0, "rotation": [-30, 0, 20] },
                            { "t": 14, "rotation": [30, 0, 10] },
                            { "t": 28, "rotation": [-30, 0, 20] }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0, "rotation": [30, 0, -10] },
                            { "t": 14, "rotation": [-30, 0, -20] },
                            { "t": 28, "rotation": [30, 0, -10] }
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
        "Energetic leg kicks & arm pumps",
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
                            { "t": 0, "offset": [0, 0, 0] },
                            { "t": 8, "offset": [0, -2.5, 0] },
                            { "t": 16, "offset": [0, 0, 0] },
                            { "t": 24, "offset": [0, -2.5, 0] },
                            { "t": 32, "offset": [0, 0, 0] }
                        ]
                    },
                    {
                        "part": "right_leg",
                        "keys": [
                            { "t": 0, "rotation": [-40, 0, 10] },
                            { "t": 16, "rotation": [20, 0, 0] },
                            { "t": 32, "rotation": [-40, 0, 10] }
                        ]
                    },
                    {
                        "part": "left_leg",
                        "keys": [
                            { "t": 0, "rotation": [20, 0, 0] },
                            { "t": 16, "rotation": [-40, 0, -10] },
                            { "t": 32, "rotation": [20, 0, 0] }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0, "rotation": [-145, 0, 22] },
                            { "t": 16, "rotation": [-35, 0, -10] },
                            { "t": 32, "rotation": [-145, 0, 22] }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0, "rotation": [-35, 0, 10] },
                            { "t": 16, "rotation": [-145, 0, -22] },
                            { "t": 32, "rotation": [-35, 0, 10] }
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
        "360 spinning dance move",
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
                            { "t": 0, "offset": [0, -1.5, 0], "rotation": [0, 0, 0] },
                            { "t": 18, "offset": [0, -3.5, 0], "rotation": [0, 180, 0] },
                            { "t": 36, "offset": [0, -1.5, 0], "rotation": [0, 360, 0] }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0, "rotation": [0, 0, 105] },
                            { "t": 36, "rotation": [0, 0, 105] }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0, "rotation": [0, 0, -105] },
                            { "t": 36, "rotation": [0, 0, -105] }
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
        "Rhythmic applause loop",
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
                        "part": "head",
                        "keys": [
                            { "t": 0, "rotation": [5, 0, 0] },
                            { "t": 12, "rotation": [-4, 0, 0] },
                            { "t": 24, "rotation": [5, 0, 0] }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0, "rotation": [-68, -28, 8] },
                            { "t": 12, "rotation": [-62, -6, 16] },
                            { "t": 24, "rotation": [-68, -28, 8] }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0, "rotation": [-68, 28, -8] },
                            { "t": 12, "rotation": [-62, 6, -16] },
                            { "t": 24, "rotation": [-68, 28, -8] }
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
        "Full 360 acrobatic backflip",
        0xF97316,
        json!({
            "format": 1,
            "id": "astucy_emote_backflip",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 36,
                "loop": false,
                "blend": 4,
                "tracks": [
                    {
                        "part": "root",
                        "keys": [
                            { "t": 0 },
                            { "t": 6, "offset": [0, 2, 0], "rotation": [20, 0, 0] },
                            { "t": 18, "offset": [0, -12, 0], "rotation": [-180, 0, 0] },
                            { "t": 30, "offset": [0, 0, 0], "rotation": [-360, 0, 0] },
                            { "t": 36, "offset": [0, 0, 0], "rotation": [-360, 0, 0] }
                        ]
                    },
                    {
                        "part": "right_leg",
                        "keys": [
                            { "t": 0 },
                            { "t": 14, "rotation": [-45, 0, 0] },
                            { "t": 28, "rotation": [0, 0, 0] },
                            { "t": 36 }
                        ]
                    },
                    {
                        "part": "left_leg",
                        "keys": [
                            { "t": 0 },
                            { "t": 14, "rotation": [-45, 0, 0] },
                            { "t": 28, "rotation": [0, 0, 0] },
                            { "t": 36 }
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
        "Friendly wave with right arm",
        0x38BDF8,
        json!({
            "format": 1,
            "id": "astucy_emote_wave",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 44,
                "loop": false,
                "blend": 4,
                "tracks": [
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0 },
                            { "t": 8, "rotation": [0, 0, 150] },
                            { "t": 16, "rotation": [0, 0, 120] },
                            { "t": 24, "rotation": [0, 0, 155] },
                            { "t": 32, "rotation": [0, 0, 125] },
                            { "t": 44 }
                        ]
                    },
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0 },
                            { "t": 12, "rotation": [0, 0, -10] },
                            { "t": 32, "rotation": [0, 0, 10] },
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
        "astucy_emote_dab",
        "Dab",
        "Sharp classic dab pose",
        0xF472B6,
        json!({
            "format": 1,
            "id": "astucy_emote_dab",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 36,
                "loop": false,
                "blend": 4,
                "tracks": [
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0 },
                            { "t": 9, "rotation": [28, 35, 18] },
                            { "t": 26, "rotation": [28, 35, 18] },
                            { "t": 36 }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0 },
                            { "t": 9, "rotation": [-85, 42, -28] },
                            { "t": 26, "rotation": [-85, 42, -28] },
                            { "t": 36 }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0 },
                            { "t": 9, "rotation": [-135, -18, -32] },
                            { "t": 26, "rotation": [-135, -18, -32] },
                            { "t": 36 }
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
                "blend": 4,
                "tracks": [
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0 },
                            { "t": 10, "rotation": [-4, 0, 0] },
                            { "t": 32, "rotation": [-4, 0, 0] },
                            { "t": 42 }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0 },
                            { "t": 10, "rotation": [-118, -28, 12] },
                            { "t": 32, "rotation": [-118, -28, 12] },
                            { "t": 42 }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0 },
                            { "t": 10, "rotation": [0, 0, -4] },
                            { "t": 32, "rotation": [0, 0, -4] },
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
        "Celebration jump with raised arms",
        0xA855F7,
        json!({
            "format": 1,
            "id": "astucy_emote_victory",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 40,
                "loop": false,
                "blend": 4,
                "tracks": [
                    {
                        "part": "root",
                        "keys": [
                            { "t": 0 },
                            { "t": 10, "offset": [0, -8, 0], "rotation": [0, 180, 0] },
                            { "t": 20, "offset": [0, 0, 0], "rotation": [0, 360, 0] },
                            { "t": 30, "offset": [0, -5, 0], "rotation": [0, 360, 0] },
                            { "t": 40, "offset": [0, 0, 0], "rotation": [0, 360, 0] }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0 },
                            { "t": 8, "rotation": [0, 0, 160] },
                            { "t": 32, "rotation": [0, 0, 150] },
                            { "t": 40 }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0 },
                            { "t": 8, "rotation": [0, 0, -160] },
                            { "t": 32, "rotation": [0, 0, -150] },
                            { "t": 40 }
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
        "Polite duel bow",
        0x60A5FA,
        json!({
            "format": 1,
            "id": "astucy_emote_bow",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 42,
                "loop": false,
                "blend": 5,
                "tracks": [
                    {
                        "part": "root",
                        "keys": [
                            { "t": 0 },
                            { "t": 14, "rotation": [14, 0, 0] },
                            { "t": 28, "rotation": [14, 0, 0] },
                            { "t": 42 }
                        ]
                    },
                    {
                        "part": "head",
                        "keys": [
                            { "t": 0 },
                            { "t": 14, "rotation": [22, 0, 0] },
                            { "t": 28, "rotation": [22, 0, 0] },
                            { "t": 42 }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0 },
                            { "t": 14, "rotation": [-35, 0, -22] },
                            { "t": 28, "rotation": [-35, 0, -22] },
                            { "t": 42 }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0 },
                            { "t": 14, "rotation": [-18, 0, 12] },
                            { "t": 28, "rotation": [-18, 0, 12] },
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
        "astucy_emote_tpose",
        "T-Pose",
        "Assert dominance (looping)",
        0xEAB308,
        json!({
            "format": 1,
            "id": "astucy_emote_tpose",
            "slot": "emote",
            "parts": [],
            "emote": {
                "length": 40,
                "loop": true,
                "blend": 4,
                "tracks": [
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0, "rotation": [0, 0, 90] },
                            { "t": 20, "rotation": [0, 0, 92] },
                            { "t": 40, "rotation": [0, 0, 90] }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0, "rotation": [0, 0, -90] },
                            { "t": 20, "rotation": [0, 0, -92] },
                            { "t": 40, "rotation": [0, 0, -90] }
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
                            { "t": 0, "offset": [0, -5, 0] },
                            { "t": 30, "offset": [0, -8, 0] },
                            { "t": 60, "offset": [0, -5, 0] }
                        ]
                    },
                    {
                        "part": "right_leg",
                        "keys": [
                            { "t": 0, "rotation": [-60, -25, 0] },
                            { "t": 60, "rotation": [-60, -25, 0] }
                        ]
                    },
                    {
                        "part": "left_leg",
                        "keys": [
                            { "t": 0, "rotation": [-60, 25, 0] },
                            { "t": 60, "rotation": [-60, 25, 0] }
                        ]
                    },
                    {
                        "part": "right_arm",
                        "keys": [
                            { "t": 0, "rotation": [-35, 0, 25] },
                            { "t": 30, "rotation": [-30, 0, 30] },
                            { "t": 60, "rotation": [-35, 0, 25] }
                        ]
                    },
                    {
                        "part": "left_arm",
                        "keys": [
                            { "t": 0, "rotation": [-35, 0, -25] },
                            { "t": 30, "rotation": [-30, 0, -30] },
                            { "t": 60, "rotation": [-35, 0, -25] }
                        ]
                    }
                ]
            }
        }),
    ) {
        list.push(e);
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

    #[test]
    fn all_builtin_cosmetics_parse_and_validate() {
        let catalog = load_catalog();
        assert!(catalog.len() >= 14, "expected at least 14 built-in emotes/dances, got {}", catalog.len());
        assert!(catalog.iter().all(|c| c.slot == Slot::Emote), "all built-in entries must be emotes");
    }
}
