//! Unity Canvas & Sprite extractor for 1:1 V Rising UI directly from `ContentArchives`.
//! Reads real `UnityEngine.UI.Image` sprites, atlas sub-rects (`m_RD.textureRect`),
//! `RectTransform` sizes, and ability/item/HUD icons from the pinned game archives.

use std::collections::{BTreeMap, HashSet};

use anyhow::{Context, Result};
use rrising_content::GameContent;
use unity_formats::{
    player::{ObjRef, PPtr},
    scene::Scene,
    value::Value,
};

pub const HUD_CANVAS_FILE: &str = "26fae5e0b4c6a9c2db14710268c2d097";

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct SpriteInfo {
    pub name: String,
    pub sprite_ref: ObjRef,
    pub texture_ref: ObjRef,
    /// `[u0, v0, u1, v1]` in top-left-origin GPU UV space.
    pub uv: [f32; 4],
    pub rect_px: [f32; 4],
    pub tex_size: [u32; 2],
}

/// Decode any Unity `Sprite` (standalone or atlas sub-rect) into texture ref + GPU UVs.
pub fn decode_sprite(content: &GameContent, sprite_ref: &ObjRef) -> Result<SpriteInfo> {
    let player = content.player();
    let val = player.decode(sprite_ref)?;
    let name = val
        .get("m_Name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let tex_ptr = val
        .at(&["m_RD", "texture"])
        .context("missing m_RD.texture")?;
    let texture_ref = player
        .resolve(&sprite_ref.file, tex_ptr)?
        .context("null sprite texture")?;
    let tex = content.read_texture(&texture_ref)?;
    let tw = tex.width.max(1) as f32;
    let th = tex.height.max(1) as f32;

    let rect = val.at(&["m_RD", "textureRect"]);
    let (rx, ry, rw, rh) = if let Some(r) = rect {
        let rx = r.get("x").and_then(Value::as_f32).unwrap_or(0.0);
        let ry = r.get("y").and_then(Value::as_f32).unwrap_or(0.0);
        let rw = r.get("width").and_then(Value::as_f32).unwrap_or(tw);
        let rh = r.get("height").and_then(Value::as_f32).unwrap_or(th);
        if rw > 0.5 && rh > 0.5 {
            (rx, ry, rw, rh)
        } else {
            (0.0, 0.0, tw, th)
        }
    } else {
        (0.0, 0.0, tw, th)
    };

    // Unity textureRect origin is bottom-left; uploaded GPU texture rows are top-down (flipped by
    // TextureData/rrising-content or matching Unity UV). Let's compute both:
    // In rrising-render, Texture2D is uploaded directly as Unity rows (bottom-to-top -> v=0 is bottom),
    // and overlay shader uses top-left v=0 at top of quad, which means v=0..1 maps top-to-bottom.
    // For full-texture sprites: u0=0, v0=0, u1=1, v1=1.
    // For sub-rects in Unity: v_top = 1.0 - (ry + rh)/th, v_bot = 1.0 - ry/th.
    let u0 = (rx / tw).clamp(0.0, 1.0);
    let u1 = ((rx + rw) / tw).clamp(0.0, 1.0);
    let v0 = (1.0 - (ry + rh) / th).clamp(0.0, 1.0);
    let v1 = (1.0 - ry / th).clamp(0.0, 1.0);

    Ok(SpriteInfo {
        name,
        sprite_ref: sprite_ref.clone(),
        texture_ref,
        uv: [u0, v0, u1, v1],
        rect_px: [rx, ry, rw, rh],
        tex_size: [tex.width, tex.height],
    })
}

/// Extract the `Sprite` `ObjRef` and RGBA tint color from a `UnityEngine.UI.Image` MonoBehaviour.
pub fn image_sprite_and_color(
    content: &GameContent,
    r: &ObjRef,
) -> Result<Option<(ObjRef, [f32; 4])>> {
    let player = content.player();
    if player.class_name(r) != Some("MonoBehaviour") {
        return Ok(None);
    }
    if player.script_class(r)?.as_deref() != Some("UnityEngine.UI.Image") {
        return Ok(None);
    }
    let (_, bytes) = player.behaviour(r)?;
    if bytes.len() < 68 {
        return Ok(None);
    }
    // UnityEngine.UI.Graphic.m_Color is at offset 20..36 in Image payload (4x f32 RGBA).
    let color = if bytes.len() >= 36 {
        let c = [
            f32::from_le_bytes(bytes[20..24].try_into()?),
            f32::from_le_bytes(bytes[24..28].try_into()?),
            f32::from_le_bytes(bytes[28..32].try_into()?),
            f32::from_le_bytes(bytes[32..36].try_into()?),
        ];
        if c.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 2.0) {
            c
        } else {
            [1.0, 1.0, 1.0, 1.0]
        }
    } else {
        [1.0, 1.0, 1.0, 1.0]
    };

    let ptr = PPtr {
        file_id: i32::from_le_bytes(bytes[56..60].try_into()?),
        path_id: i64::from_le_bytes(bytes[60..68].try_into()?),
    };
    let Some(target) = player.resolve_pptr(&r.file, ptr)? else {
        return Ok(None);
    };
    if player.class_name(&target) != Some("Sprite") {
        return Ok(None);
    }
    Ok(Some((target, color)))
}

/// Inspect the HUD Canvas scene (`26fae5e0b4c6a9c2db14710268c2d097`) and search `ContentArchives`
/// for real V Rising HUD sprites, Blood Pool globes, Minimap frames, Health bars, and Ability icons.
pub fn dump_ui_catalog(content: &GameContent) -> Result<()> {
    let player = content.player();
    println!("=== HUD Canvas Scene ({HUD_CANVAS_FILE}) ===");
    if let Ok(scene) = Scene::read(player, HUD_CANVAS_FILE) {
        println!("GameObjects in HUD scene: {}", scene.game_objects.len());
        let mut by_sprite: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (&go_id, go) in &scene.game_objects {
            for &comp_id in &go.components {
                let r = ObjRef {
                    file: HUD_CANVAS_FILE.into(),
                    path_id: comp_id,
                };
                if let Ok(Some((sp_ref, _color))) = image_sprite_and_color(content, &r) {
                    if let Ok(sp_val) = player.decode(&sp_ref) {
                        let sp_name = sp_val
                            .get("m_Name")
                            .and_then(Value::as_str)
                            .unwrap_or("<unnamed>")
                            .to_owned();
                        let key = format!("{sp_name} ({}:{})", sp_ref.file, sp_ref.path_id);
                        let entry = by_sprite.entry(key).or_default();
                        if entry.len() < 3 {
                            entry.push(format!("{} (go={})", go.name, go_id));
                        }
                    }
                }
            }
        }
        println!(
            "Unique Sprites referenced by HUD Canvas Images: {}",
            by_sprite.len()
        );
        for (sp, gos) in by_sprite.iter().take(120) {
            println!("  [HUD Sprite] {sp}  <- {:?}", gos);
        }
    }

    println!("\n=== Scanning ContentArchives for Ability/HUD/Minimap/Blood/Menu Sprites ===");
    let keywords = [
        "blood",
        "health",
        "minimap",
        "compass",
        "sun",
        "moon",
        "daynight",
        "shadowbolt",
        "veil",
        "wolf",
        "feed",
        "claw",
        "sword",
        "ability",
        "castbar",
        "frame",
        "inventory",
        "castleheart",
        "orb",
        "globe",
        "skull",
    ];
    let mut seen = HashSet::new();
    let mut matches: Vec<(String, String, i64)> = Vec::new();
    for (file_name, file_data) in &player.files {
        for obj in &file_data.objects {
            let r = ObjRef {
                file: file_name.clone(),
                path_id: obj.path_id,
            };
            if player.class_name(&r) != Some("Sprite") {
                continue;
            }
            let Ok(val) = player.decode(&r) else {
                continue;
            };
            let Some(name) = val.get("m_Name").and_then(Value::as_str) else {
                continue;
            };
            let lower = name.to_lowercase();
            if keywords.iter().any(|k| lower.contains(k)) && seen.insert(name.to_owned()) {
                matches.push((name.to_owned(), file_name.clone(), obj.path_id));
            }
        }
    }
    matches.sort_by(|a, b| a.0.cmp(&b.0));
    println!("Matched {} unique UI/Ability Sprites:", matches.len());
    for (name, file, pid) in matches.iter().take(180) {
        println!("  [Sprite] {name}  ({file}:{pid})");
    }
    Ok(())
}
