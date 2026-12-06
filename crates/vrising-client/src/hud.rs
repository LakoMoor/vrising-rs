//! Complete 1:1 V Rising 2D HUD & Menu Renderer using original sprites extracted directly
//! from `26fae5e0b4c6a9c2db14710268c2d097` and `ContentArchives` via `ui_canvas::decode_sprite`.
//!
//! Includes:
//! - Iconic bottom-center Blood Pool Globe (`BloodOrb_Background03`, `BloodOrb`, `BloodOrb_Glass`, `BloodOrb_OrbFrame_04`, `BloodType_Scholar_Big`)
//! - Ornate Player Health Bar (`BloodOrb_HealthBar_Background`, `BloodOrb_HealthBar`, `BloodOrb_HealthBar_Icon`)
//! - 8-slot Gothic Ability Bar (`AbilityFrame02_Basic_Normal`, `AbilityFrame02_Travel_Normal`, `AbilityFrame02_Ulti_Normal`, `ActionBar_HotKeyDiamond_Normal`) + real ability icons + cooldown sweeps + Cast Bar
//! - Top-right Circular Minimap (`Map_Frame`, live player/enemy blips) + Day/Night Sun/Moon Dial (`DayNightClock_*`)
//! - 1:1 Overhead Enemy Nameplates (`CharacterHUD_HealthBar_*`, `CharacterHUD_LevelBox02_Background`, `BloodTypeIcon_Tiny_*`)
//! - 1:1 Interactive Inventory (`Tab`) & Castle Heart (`H`/`B`) Menus.

use std::collections::HashMap;

use anyhow::Result;
use rrising_content::GameContent;
use rrising_render::{texture::TextureData, GpuTexture, Renderer};
use unity_formats::player::ObjRef;

use crate::{
    shadow_renderer::{UiLayer, UiQuad},
    ui_canvas::decode_sprite,
    ui_font::UiFont,
};

#[derive(Clone, Copy)]
pub struct LoadedSprite {
    pub tex_idx: usize,
    pub uv: [f32; 4],
}

pub struct HudAssets {
    /// Cached GPU textures (index 0 = white 1×1, index 1 = font atlas, 2.. = V Rising UI textures).
    pub textures: Vec<GpuTexture>,
    pub font: UiFont,
    // Blood Orb & Health Bar
    pub blood_orb_bg03: Option<LoadedSprite>,
    pub blood_orb_bg: Option<LoadedSprite>,
    pub blood_orb_fill: Option<LoadedSprite>,
    pub blood_orb_glass: Option<LoadedSprite>,
    pub blood_orb_frame: Option<LoadedSprite>,
    pub blood_type_frame: Option<LoadedSprite>,
    pub blood_type_scholar: Option<LoadedSprite>,
    pub blood_type_beast: Option<LoadedSprite>,
    pub hp_bg: Option<LoadedSprite>,
    pub hp_fill: Option<LoadedSprite>,
    pub hp_icon: Option<LoadedSprite>,
    // Action Bar & Ability Frames
    pub action_bar_bg: Option<LoadedSprite>,
    pub ability_slot_bg: Option<LoadedSprite>,
    pub ability_frame_basic: Option<LoadedSprite>,
    pub ability_frame_travel: Option<LoadedSprite>,
    pub ability_frame_ulti: Option<LoadedSprite>,
    pub hotkey_diamond: Option<LoadedSprite>,
    pub item_frame_normal: Option<LoadedSprite>,
    pub ability_icons: [Option<LoadedSprite>; 8],
    // Minimap & Day/Night Clock
    pub map_frame: Option<LoadedSprite>,
    pub compass_east: Option<LoadedSprite>,
    pub clock_bg: Option<LoadedSprite>,
    pub clock_face: Option<LoadedSprite>,
    pub clock_sun: Option<LoadedSprite>,
    pub clock_moon: Option<LoadedSprite>,
    // Enemy Nameplates & Cast Bar
    pub unit_hp_bg: Option<LoadedSprite>,
    pub unit_hp_fill: Option<LoadedSprite>,
    pub unit_hp_frame: Option<LoadedSprite>,
    pub unit_level_box: Option<LoadedSprite>,
    pub cast_bg: Option<LoadedSprite>,
    pub cast_fill: Option<LoadedSprite>,
    pub blood_tiny_beast: Option<LoadedSprite>,
    pub blood_tiny_scholar: Option<LoadedSprite>,
    // Inventory & CastleHeart Menus
    pub menu_bg: Option<LoadedSprite>,
    pub inv_doll: Option<LoadedSprite>,
    pub inv_doll_frame: Option<LoadedSprite>,
    pub inv_slot: Option<LoadedSprite>,
    pub item_icons: [Option<LoadedSprite>; 4],
    pub castle_header: Option<LoadedSprite>,
    pub castle_line: Option<LoadedSprite>,
    pub castle_on: Option<LoadedSprite>,
    pub castle_upgrade: Option<LoadedSprite>,
    pub castle_capacity: Option<LoadedSprite>,
    // Tracker, Hover & Quick Links
    pub announcement_skull: Option<LoadedSprite>,
    pub announcement_sun: Option<LoadedSprite>,
    pub announcement_moon: Option<LoadedSprite>,
    pub ability_frame_hover: Option<LoadedSprite>,
    pub item_frame_hover: Option<LoadedSprite>,
    // Real V Blood Boss Head Portraits & Main Menu Sprites
    pub vblood_portraits: [Option<LoadedSprite>; 5],
    pub menu_button: Option<LoadedSprite>,
    pub banner_holder: Option<LoadedSprite>,
}

const WHITE_TEX_IDX: usize = 0;
const FONT_TEX_IDX: usize = 1;
const MINIMAP_TEX_IDX: usize = usize::MAX;

impl HudAssets {
    pub fn load(renderer: &Renderer, content: &GameContent) -> Result<Self> {
        let dev = renderer.device();
        let queue = renderer.queue();
        let feats = dev.features();

        let white =
            TextureData::flat("hud_white", [255, 255, 255, 255]).upload(dev, queue, feats)?;
        let font = UiFont::build(dev, queue)?;
        let font_tex = UiFont::build(dev, queue)?.atlas;

        let mut textures = vec![white, font_tex];
        let mut tex_cache: HashMap<ObjRef, usize> = HashMap::new();

        let mut load_sp = |file: &str, path_id: i64| -> Option<LoadedSprite> {
            let sp_ref = ObjRef {
                file: file.into(),
                path_id,
            };
            let info = decode_sprite(content, &sp_ref).ok()?;
            let tex_idx = if let Some(&idx) = tex_cache.get(&info.texture_ref) {
                idx
            } else {
                let ut = content.read_texture(&info.texture_ref).ok()?;
                let gpu = renderer.upload_texture(&ut).ok()?;
                let idx = textures.len();
                textures.push(gpu);
                tex_cache.insert(info.texture_ref, idx);
                idx
            };
            Some(LoadedSprite {
                tex_idx,
                uv: info.uv,
            })
        };

        const HUD: &str = "26fae5e0b4c6a9c2db14710268c2d097";
        const UI_A: &str = "a1620494a9d50bc243346b8d740f24fa";
        const UI_F: &str = "f8ecaae8abbf6f09a38797d62429d484";
        const UI_I: &str = "260221bf5bba8f5f8ca2c817d6780ba2";

        let blood_orb_fill = load_sp(HUD, 8589348809962686129);
        let ability_icons = [
            load_sp("0944d59690ccb34fb2c5028778913344", 4910674153182889293), // ClawSlash (LMB)
            load_sp("cfd8a1420e2cdfd1e4cd33499f23bbc7", 9151578699178189901), // Sword (Q)
            load_sp(UI_I, 5610436538342185459), // BloodWitch / Shadowbolt (E)
            blood_orb_fill,                     // Veil of Blood (Space)
            load_sp(UI_I, 7619830620489631307), // PrimalBloodSoul (R)
            load_sp(HUD, 8227709834677770852),  // BloodMend (C)
            load_sp(HUD, 8711241946194757110),  // Feed (F)
            load_sp(UI_I, 3228968759005893399), // BloodElemental / Ult (T)
        ];

        let item_icons = [
            load_sp(UI_I, 5979077664480859938), // BloodCrystal
            load_sp(UI_I, 6424599621327832176), // BloodBoneRing
            load_sp(UI_I, 461948975625672705),  // LesserBloodSoul
            load_sp("cfd8a1420e2cdfd1e4cd33499f23bbc7", 443717855858718564), // Sword (5)
        ];

        let vblood_portraits = [
            load_sp("cfd8a1420e2cdfd1e4cd33499f23bbc7", 7916436785595529160), // Keely (Bandit Stalker)
            load_sp("cfd8a1420e2cdfd1e4cd33499f23bbc7", 8719619945865534389), // Octavian (Militia Leader)
            load_sp("cfd8a1420e2cdfd1e4cd33499f23bbc7", 859810950423060602),  // Mairwyn (ArchMage)
            load_sp("cfd8a1420e2cdfd1e4cd33499f23bbc7", 5458300680584932189), // Lord Styx (BatVampire)
            load_sp(HUD, 2013142319031102956), // Solarus (Holy Paladin)
        ];

        Ok(Self {
            blood_orb_bg03: load_sp(HUD, 1964557176872702795),
            blood_orb_bg: load_sp(HUD, 4187360876831828637),
            blood_orb_fill,
            blood_orb_glass: load_sp("80339bb4cb0af4f5585b6812d20ab056", 1742232562820618923),
            blood_orb_frame: load_sp(HUD, 6353014464767545320),
            blood_type_frame: load_sp(HUD, 8696681198646477773),
            blood_type_scholar: load_sp(UI_I, 5625544688867059451),
            blood_type_beast: load_sp(UI_I, 2248349602449389524),
            hp_bg: load_sp(HUD, 6577519527269186059),
            hp_fill: load_sp(HUD, 680355289098622668),
            hp_icon: load_sp(HUD, 3639097755490854395),
            action_bar_bg: load_sp(HUD, 1094149543252047654),
            ability_slot_bg: load_sp(HUD, 3458019396487062507),
            ability_frame_basic: load_sp(UI_A, 2619889093985331897),
            ability_frame_travel: load_sp(UI_A, 2839716210198002732),
            ability_frame_ulti: load_sp(UI_A, 4864243898907847785),
            hotkey_diamond: load_sp(HUD, 2528060971112289229),
            item_frame_normal: load_sp(HUD, 1030669169480247575),
            ability_icons,
            map_frame: load_sp(HUD, 2313058272206624133),
            compass_east: load_sp(HUD, 2307008712136452151),
            clock_bg: load_sp(HUD, 663164854634962832),
            clock_face: load_sp(HUD, 4890925583936011628),
            clock_sun: load_sp(HUD, 6889667275126073125),
            clock_moon: load_sp(HUD, 7938872525331441464),
            unit_hp_bg: load_sp(UI_F, 2770550146587266734),
            unit_hp_fill: load_sp(UI_F, 2854721228682127769),
            unit_hp_frame: load_sp(UI_F, 7450020358769195045),
            unit_level_box: load_sp(UI_F, 88233889586727394),
            cast_bg: load_sp(UI_F, 8762249124746590984),
            cast_fill: load_sp(UI_F, 19003606489731942),
            blood_tiny_beast: load_sp(UI_I, 2604762960786165032),
            blood_tiny_scholar: load_sp(UI_I, 2317892322667266705),
            menu_bg: load_sp(UI_A, 5331053885261096890),
            inv_doll: load_sp(HUD, 5530154274524043392),
            inv_doll_frame: load_sp(HUD, 6406806783922698870),
            inv_slot: load_sp(HUD, 7477881802976907777),
            item_icons,
            castle_header: load_sp(HUD, 6176975507405280145),
            castle_line: load_sp(HUD, 6258337380105370518),
            castle_on: load_sp(UI_F, 4506107956041515462),
            castle_upgrade: load_sp(HUD, 773707284697755097),
            castle_capacity: load_sp(HUD, 6344342115405134173),
            announcement_skull: load_sp(HUD, 2277653814858918086),
            announcement_sun: load_sp(HUD, 7282479701007265434),
            announcement_moon: load_sp(HUD, 8363018227677647410),
            ability_frame_hover: load_sp(UI_A, 5099438647248321502),
            item_frame_hover: load_sp(HUD, 5572914237367360213),
            vblood_portraits,
            menu_button: load_sp(HUD, 4046842063803537129),
            banner_holder: load_sp(HUD, 5278863489369480450),
            textures,
            font,
        })
    }
}

#[derive(Clone, Debug)]
pub struct FloatingDamage {
    pub screen_x: f32,
    pub screen_y: f32,
    pub text: String,
    pub alpha: f32,
    pub is_crit: bool,
}

#[derive(Clone, Debug)]
pub struct EnemyNameplate {
    pub screen_x: f32,
    pub screen_y: f32,
    pub hp_frac: f32,
    pub name: String,
    pub level: u32,
    pub blood_quality: u32,
    pub is_beast: bool,
    /// Relative `(dx, dz)` from player for the circular minimap blip.
    pub rel_xz: [f32; 2],
}

pub struct HudFrameState {
    pub width: u32,
    pub height: u32,
    pub player_hp: f32,
    pub player_max_hp: f32,
    pub blood_frac: f32,
    pub blood_quality: u32,
    pub blood_is_beast: bool,
    pub sun_exposure: f32,
    pub sun_burning: bool,
    pub show_main_menu: bool,
    pub is_day: bool,
    pub day_progress: f32,
    pub time_label: String,
    pub cooldowns: [f32; 8],
    pub cooldown_secs: [f32; 8],
    /// `0.0` = not casting; `0.01..=1.0` = active cast bar fill.
    pub cast_progress: f32,
    pub cast_label: String,
    pub enemies: Vec<EnemyNameplate>,
    pub floating_damage: Vec<FloatingDamage>,
    pub show_inventory: bool,
    pub show_castle: bool,
    pub show_spellbook: bool,
    pub show_vblood: bool,
    pub show_world_map: bool,
    pub wolf_form: bool,
    pub castle_status: String,
    pub castle_essence: u32,
    pub gear_level: u32,
    pub phys_power: f32,
    pub spell_power: f32,
    pub cursor_pos: Option<[f32; 2]>,
    pub has_minimap_tex: bool,
}

impl Default for HudFrameState {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            player_hp: 350.0,
            player_max_hp: 350.0,
            blood_frac: 0.86,
            blood_quality: 92,
            blood_is_beast: false,
            sun_exposure: 0.0,
            sun_burning: false,
            show_main_menu: false,
            is_day: true,
            day_progress: 0.42,
            time_label: "14:20 DAY".into(),
            cooldowns: [0.0; 8],
            cooldown_secs: [0.0; 8],
            cast_progress: 0.0,
            cast_label: String::new(),
            enemies: Vec::new(),
            floating_damage: Vec::new(),
            show_inventory: false,
            show_castle: false,
            show_spellbook: false,
            show_vblood: false,
            show_world_map: false,
            wolf_form: false,
            castle_status: "CLAIMABLE (LVL 2)".into(),
            castle_essence: 250,
            gear_level: 34,
            phys_power: 28.5,
            spell_power: 36.0,
            cursor_pos: None,
            has_minimap_tex: false,
        }
    }
}

/// Ordered draw list (preserving painter's algorithm z-order across textures).
pub struct BuiltHud {
    batches: Vec<(usize, Vec<UiQuad>)>,
}

impl BuiltHud {
    fn new() -> Self {
        Self {
            batches: Vec::new(),
        }
    }

    fn push(&mut self, tex_idx: usize, quad: UiQuad) {
        if let Some((last_idx, vec)) = self.batches.last_mut() {
            if *last_idx == tex_idx {
                vec.push(quad);
                return;
            }
        }
        self.batches.push((tex_idx, vec![quad]));
    }

    fn push_sprite(&mut self, sp: Option<LoadedSprite>, rect: [f32; 4], color: [f32; 4]) {
        if let Some(s) = sp {
            self.push(s.tex_idx, UiQuad::tinted(rect, s.uv, color));
        }
    }

    pub fn layers_with_minimap<'a>(
        &'a self,
        assets: &'a HudAssets,
        minimap_view: Option<&'a wgpu::TextureView>,
    ) -> Vec<UiLayer<'a>> {
        self.batches
            .iter()
            .filter_map(|(idx, quads)| {
                if *idx == MINIMAP_TEX_IDX {
                    minimap_view.map(|view| UiLayer {
                        texture: view,
                        quads: quads.as_slice(),
                    })
                } else {
                    assets.textures.get(*idx).map(|tex| UiLayer {
                        texture: &tex.view,
                        quads: quads.as_slice(),
                    })
                }
            })
            .collect()
    }
}

impl HudAssets {
    pub fn build(&self, s: &HudFrameState) -> BuiltHud {
        let mut out = BuiltHud::new();
        let w = s.width as f32;
        let h = s.height as f32;
        let cx = w * 0.5;
        let hp_frac = (s.player_hp / s.player_max_hp.max(1.0)).clamp(0.0, 1.0);
        let full_uv = [0.0, 0.0, 1.0, 1.0];

        // -----------------------------------------------------------------
        // 0. 1:1 GOTHIC MAIN MENU (over live 3D Silverlight Valley camera)
        // -----------------------------------------------------------------
        if s.show_main_menu {
            // Subtle dark gothic vignette backdrop
            out.push(
                WHITE_TEX_IDX,
                UiQuad::tinted([0.0, 0.0, w, h], full_uv, [0.03, 0.02, 0.05, 0.46]),
            );
            let panel_w = 390.0;
            let panel_h = 460.0;
            let px = 64.0;
            let py = (h - panel_h) * 0.5;
            self.push_sprite_or_flat(
                &mut out,
                self.menu_bg,
                [px, py, panel_w, panel_h],
                [0.09, 0.07, 0.11, 0.94],
            );
            out.push_sprite(
                self.banner_holder,
                [px + panel_w * 0.5 - 88.0, py - 24.0, 176.0, 56.0],
                [1.0, 1.0, 1.0, 0.96],
            );
            // Iconic Blood Orb emblem at top of menu
            let ox = px + panel_w * 0.5 - 38.0;
            let oy = py + 34.0;
            out.push_sprite(
                self.blood_orb_bg,
                [ox, oy, 76.0, 76.0],
                [0.22, 0.05, 0.07, 0.96],
            );
            if let Some(bf) = self.blood_orb_fill {
                out.push(
                    bf.tex_idx,
                    UiQuad::tinted(
                        [ox + 3.0, oy + 3.0, 70.0, 70.0],
                        bf.uv,
                        [0.95, 0.12, 0.16, 0.98],
                    )
                    .with_circle_mask(0.47)
                    .with_vertical_fill(0.88),
                );
            }
            out.push_sprite(
                self.blood_orb_glass,
                [ox + 2.0, oy + 2.0, 72.0, 72.0],
                [1.0, 1.0, 1.0, 0.72],
            );
            out.push_sprite(
                self.blood_orb_frame,
                [ox - 6.0, oy - 6.0, 88.0, 88.0],
                [1.0, 1.0, 1.0, 1.0],
            );
            out.push_sprite(
                self.castle_line,
                [px + 34.0, py + 158.0, panel_w - 68.0, 6.0],
                [0.92, 0.75, 0.52, 0.92],
            );

            let buttons = [
                "PLAY — SILVERLIGHT VALLEY",
                "WOLF FORM PREVIEW",
                "V BLOOD CARRIERS",
                "EXIT TO DESKTOP",
            ];
            let mut txt = Vec::new();
            self.font.push_text_centered(
                &mut txt,
                "V RISING",
                px + panel_w * 0.5,
                py + 118.0,
                2.25,
                [0.98, 0.86, 0.62, 1.0],
            );
            self.font.push_text_centered(
                &mut txt,
                "1:1 RUST EDITION  •  v1.1.13.0",
                px + panel_w * 0.5,
                py + 144.0,
                0.92,
                [0.88, 0.42, 0.44, 0.96],
            );
            for (bi, label) in buttons.iter().enumerate() {
                let bx = px + 36.0;
                let by = py + 180.0 + bi as f32 * 58.0;
                let bw = panel_w - 72.0;
                let bh = 44.0;
                let hovered = s
                    .cursor_pos
                    .is_some_and(|[mx, my]| mx >= bx && mx <= bx + bw && my >= by && my <= by + bh);
                let tint = if hovered || bi == 0 {
                    [1.0, 0.82, 0.80, 0.98]
                } else {
                    [0.78, 0.76, 0.82, 0.92]
                };
                self.push_sprite_or_flat(&mut out, self.menu_button, [bx, by, bw, bh], tint);
                self.font.push_text_centered(
                    &mut txt,
                    label,
                    bx + bw * 0.5,
                    by + 15.0,
                    1.15,
                    if bi == 0 {
                        [1.0, 0.94, 0.78, 1.0]
                    } else {
                        [0.92, 0.88, 0.84, 0.96]
                    },
                );
            }
            self.font.push_text_centered(
                &mut txt,
                "wgpu 30 PBR • ACES • 2048x2048 PCF • Ghidra 12.2",
                px + panel_w * 0.5,
                py + panel_h - 26.0,
                0.86,
                [0.72, 0.68, 0.76, 0.90],
            );
            for q in txt {
                out.push(FONT_TEX_IDX, q);
            }
            return out;
        }

        // -----------------------------------------------------------------
        // 0B. SUNBURN WARNING VIGNETTE (when standing in daytime sunlight)
        // -----------------------------------------------------------------
        if s.sun_exposure > 0.15 {
            let a = (s.sun_exposure * 0.42).clamp(0.0, 0.48);
            let border = 26.0 + s.sun_exposure * 24.0;
            let gold = [1.0, 0.68, 0.14, a];
            out.push(
                WHITE_TEX_IDX,
                UiQuad::tinted([0.0, 0.0, w, border], full_uv, gold),
            );
            out.push(
                WHITE_TEX_IDX,
                UiQuad::tinted([0.0, h - border, w, border], full_uv, gold),
            );
            out.push(
                WHITE_TEX_IDX,
                UiQuad::tinted([0.0, border, border, h - 2.0 * border], full_uv, gold),
            );
            out.push(
                WHITE_TEX_IDX,
                UiQuad::tinted(
                    [w - border, border, border, h - 2.0 * border],
                    full_uv,
                    gold,
                ),
            );
            if s.sun_burning {
                let mut txt = Vec::new();
                self.font.push_text_centered(
                    &mut txt,
                    "BURNING IN SUNLIGHT — SEEK SHADOW!",
                    cx,
                    44.0,
                    1.55,
                    [1.0, 0.82, 0.28, 1.0],
                );
                for q in txt {
                    out.push(FONT_TEX_IDX, q);
                }
            }
        }

        // -----------------------------------------------------------------
        // 1. OVERHEAD 1:1 ENEMY NAMEPLATES (behind HUD panels)
        // -----------------------------------------------------------------
        for e in &s.enemies {
            let bw = 96.0;
            let bh = 11.0;
            let bx = e.screen_x - bw * 0.5;
            let by = e.screen_y - 16.0;

            // Level box to the left of the bar (dark obsidian tint so golden level digits pop)
            let lbox = [bx - 22.0, by - 5.0, 20.0, 20.0];
            self.push_sprite_or_flat(
                &mut out,
                self.unit_level_box,
                lbox,
                [0.22, 0.20, 0.26, 0.96],
            );

            // Health bar background, crimson fill, and ornate highlight frame
            self.push_sprite_or_flat(
                &mut out,
                self.unit_hp_bg,
                [bx, by, bw, bh],
                [0.15, 0.12, 0.14, 0.92],
            );
            if let Some(fill) = self.unit_hp_fill {
                let f = e.hp_frac.clamp(0.0, 1.0);
                let u1 = fill.uv[0] + (fill.uv[2] - fill.uv[0]) * f;
                out.push(
                    fill.tex_idx,
                    UiQuad::tinted(
                        [bx + 2.0, by + 2.0, (bw - 4.0) * f, bh - 4.0],
                        [fill.uv[0], fill.uv[1], u1, fill.uv[3]],
                        [0.92, 0.16, 0.18, 0.98],
                    ),
                );
            }
            out.push_sprite(
                self.unit_hp_frame,
                [bx - 2.0, by - 2.0, bw + 4.0, bh + 4.0],
                [1.0, 1.0, 1.0, 0.9],
            );

            // Tiny Blood Type icon + % to the right
            let bicon = if e.is_beast {
                self.blood_tiny_beast
            } else {
                self.blood_tiny_scholar
            };
            out.push_sprite(
                bicon,
                [bx + bw + 3.0, by - 3.0, 16.0, 16.0],
                [1.0, 1.0, 1.0, 0.95],
            );

            // Text: Level, Name, Blood %
            let mut txt = Vec::new();
            let lv_s = format!("{}", e.level);
            self.font.push_text_centered(
                &mut txt,
                &lv_s,
                lbox[0] + 10.0,
                lbox[1] + 5.0,
                1.25,
                [0.98, 0.86, 0.45, 1.0],
            );
            self.font.push_text_centered(
                &mut txt,
                &e.name,
                e.screen_x,
                by - 14.0,
                1.2,
                [0.96, 0.94, 0.90, 0.98],
            );
            let bp = format!("{}%", e.blood_quality);
            self.font.push_text(
                &mut txt,
                &bp,
                bx + bw + 21.0,
                by + 1.0,
                1.1,
                [0.95, 0.35, 0.38, 0.98],
            );
            // 1:1 V Rising Blood Feed execution prompt when enemy drops below 45% HP!
            if e.hp_frac <= 0.45 && e.hp_frac > 0.0 {
                let feed_txt = format!(
                    "[F] FEED — {}% {}",
                    e.blood_quality,
                    if e.is_beast { "BEAST" } else { "SCHOLAR" }
                );
                self.font.push_text_centered(
                    &mut txt,
                    &feed_txt,
                    e.screen_x,
                    by - 30.0,
                    1.15,
                    [1.0, 0.26, 0.30, 1.0],
                );
            }
            for q in txt {
                out.push(FONT_TEX_IDX, q);
            }
        }

        // 1B. FLOATING 1:1 COMBAT DAMAGE NUMBERS (-120, CRIT!)
        for fd in &s.floating_damage {
            let mut txt = Vec::new();
            let col = if fd.is_crit {
                [1.0, 0.84, 0.24, fd.alpha]
            } else {
                [1.0, 0.28, 0.32, fd.alpha]
            };
            let sc = if fd.is_crit { 1.95 } else { 1.6 };
            self.font
                .push_text_centered(&mut txt, &fd.text, fd.screen_x, fd.screen_y, sc, col);
            for q in txt {
                out.push(FONT_TEX_IDX, q);
            }
        }

        // -----------------------------------------------------------------
        // 2. BOTTOM-CENTER V RISING ABILITY BAR + BLOOD ORB + HEALTH BAR
        // -----------------------------------------------------------------
        let slot_sz = 48.0;
        let gap = 6.0;
        let orb_sz = 104.0;
        let bar_y = h - 76.0;

        // Backing gothic banner behind the entire bottom ability bar
        out.push_sprite(
            self.action_bar_bg,
            [cx - 318.0, bar_y - 16.0, 636.0, 82.0],
            [0.92, 0.92, 0.95, 0.92],
        );

        // Player Health Bar above the ability bar (original BloodOrb_HealthBar sprites)
        let hp_w = 360.0;
        let hp_h = 20.0;
        let hp_x = cx - hp_w * 0.5;
        let hp_y = bar_y - 34.0;
        self.push_sprite_or_flat(
            &mut out,
            self.hp_bg,
            [hp_x - 6.0, hp_y - 3.0, hp_w + 12.0, hp_h + 6.0],
            [1.0, 1.0, 1.0, 0.95],
        );
        if let Some(hf) = self.hp_fill {
            let u1 = hf.uv[0] + (hf.uv[2] - hf.uv[0]) * hp_frac;
            out.push(
                hf.tex_idx,
                UiQuad::tinted(
                    [hp_x, hp_y, hp_w * hp_frac, hp_h],
                    [hf.uv[0], hf.uv[1], u1, hf.uv[3]],
                    [0.92, 0.14, 0.18, 0.98],
                ),
            );
        }
        out.push_sprite(
            self.hp_icon,
            [hp_x - 18.0, hp_y - 4.0, 26.0, 26.0],
            [1.0, 1.0, 1.0, 0.95],
        );
        {
            let mut txt = Vec::new();
            let hp_label = format!("{:.0} / {:.0}", s.player_hp.max(0.0), s.player_max_hp);
            self.font.push_text_centered(
                &mut txt,
                &hp_label,
                cx,
                hp_y - 11.0,
                1.35,
                [0.98, 0.96, 0.94, 1.0],
            );
            for q in txt {
                out.push(FONT_TEX_IDX, q);
            }
        }

        // Active Cast Bar above HP bar (driven by AbilityCastTimeData 0x187bf8b00)
        if s.cast_progress > 0.005 {
            let cw = 230.0;
            let ch = 18.0;
            let cast_x = cx - cw * 0.5;
            let cast_y = hp_y - 32.0;
            self.push_sprite_or_flat(
                &mut out,
                self.cast_bg,
                [cast_x - 4.0, cast_y - 2.0, cw + 8.0, ch + 4.0],
                [0.95, 0.95, 0.98, 0.94],
            );
            if let Some(cf) = self.cast_fill {
                let p = s.cast_progress.clamp(0.0, 1.0);
                let u1 = cf.uv[0] + (cf.uv[2] - cf.uv[0]) * p;
                out.push(
                    cf.tex_idx,
                    UiQuad::tinted(
                        [cast_x, cast_y + 1.0, cw * p, ch - 2.0],
                        [cf.uv[0], cf.uv[1], u1, cf.uv[3]],
                        [0.82, 0.24, 0.96, 0.96],
                    ),
                );
            }
            let mut txt = Vec::new();
            self.font.push_text_centered(
                &mut txt,
                &s.cast_label,
                cx,
                cast_y + 4.0,
                1.25,
                [0.98, 0.92, 1.0, 1.0],
            );
            for q in txt {
                out.push(FONT_TEX_IDX, q);
            }
        }

        // 8 Ability Slots: 4 left of the Blood Orb + 4 right of the Blood Orb
        let keys = ["LMB", "Q", "E", "SPC", "R", "C", "F", "T"];
        let left_start = cx - orb_sz * 0.5 - 14.0 - 4.0 * slot_sz - 3.0 * gap;
        let right_start = cx + orb_sz * 0.5 + 14.0;

        for (i, key_label) in keys.iter().enumerate() {
            let sx = if i < 4 {
                left_start + i as f32 * (slot_sz + gap)
            } else {
                right_start + (i - 4) as f32 * (slot_sz + gap)
            };
            let sy = bar_y;

            // Slot dark backing
            out.push_sprite(
                self.ability_slot_bg,
                [sx, sy, slot_sz, slot_sz],
                [0.85, 0.85, 0.9, 0.95],
            );
            // Real V Rising ability icon inside slot
            let icon_tint = if s.cooldowns[i] > 0.01 {
                [0.45, 0.45, 0.52, 0.95]
            } else {
                [1.0, 1.0, 1.0, 1.0]
            };
            out.push_sprite(
                self.ability_icons[i],
                [sx + 4.0, sy + 4.0, slot_sz - 8.0, slot_sz - 8.0],
                icon_tint,
            );
            // Cooldown sweep veil
            let cd = s.cooldowns[i].clamp(0.0, 1.0);
            if cd > 0.01 {
                let ch = (slot_sz - 8.0) * cd;
                out.push(
                    WHITE_TEX_IDX,
                    UiQuad::tinted(
                        [sx + 4.0, sy + 4.0 + (slot_sz - 8.0 - ch), slot_sz - 8.0, ch],
                        full_uv,
                        [0.05, 0.06, 0.12, 0.68],
                    ),
                );
            }
            // Gothic frame (Travel for Space, Ulti for T, Hover/Basic for others)
            let slot_hovered = s.cursor_pos.is_some_and(|[mx, my]| {
                mx >= sx && mx <= sx + slot_sz && my >= sy && my <= sy + slot_sz
            });
            let frame_sp = if slot_hovered {
                self.ability_frame_hover.or(self.ability_frame_basic)
            } else {
                match i {
                    3 => self.ability_frame_travel,
                    7 => self.ability_frame_ulti,
                    _ => self.ability_frame_basic,
                }
            };
            out.push_sprite(
                frame_sp,
                [sx - 5.0, sy - 5.0, slot_sz + 10.0, slot_sz + 10.0],
                [1.0, 1.0, 1.0, 1.0],
            );
            // Hotkey diamond badge at bottom of slot
            out.push_sprite(
                self.hotkey_diamond,
                [sx + slot_sz * 0.5 - 12.0, sy + slot_sz - 8.0, 24.0, 18.0],
                [0.95, 0.95, 0.98, 0.95],
            );
            let mut txt = Vec::new();
            self.font.push_text_centered(
                &mut txt,
                key_label,
                sx + slot_sz * 0.5,
                sy + slot_sz - 3.0,
                1.0,
                [0.96, 0.90, 0.72, 1.0],
            );
            if s.cooldown_secs[i] > 0.05 {
                let cd_txt = format!("{:.1}", s.cooldown_secs[i]);
                self.font.push_text_centered(
                    &mut txt,
                    &cd_txt,
                    sx + slot_sz * 0.5,
                    sy + slot_sz * 0.5 - 6.0,
                    1.5,
                    [1.0, 0.96, 0.85, 1.0],
                );
            }
            for q in txt {
                out.push(FONT_TEX_IDX, q);
            }
        }

        // Centerpiece: Iconic V Rising Blood Pool Globe
        let orb_x = cx - orb_sz * 0.5;
        let orb_y = bar_y - 26.0;
        out.push_sprite(
            self.blood_orb_bg03,
            [orb_x - 8.0, orb_y - 8.0, orb_sz + 16.0, orb_sz + 16.0],
            [1.0, 1.0, 1.0, 0.96],
        );
        out.push_sprite(
            self.blood_orb_bg,
            [orb_x + 8.0, orb_y + 8.0, orb_sz - 16.0, orb_sz - 16.0],
            [0.22, 0.06, 0.08, 0.96],
        );
        if let Some(bf) = self.blood_orb_fill {
            out.push(
                bf.tex_idx,
                UiQuad::tinted(
                    [orb_x + 9.0, orb_y + 9.0, orb_sz - 18.0, orb_sz - 18.0],
                    bf.uv,
                    [0.95, 0.12, 0.16, 0.98],
                )
                .with_circle_mask(0.47)
                .with_vertical_fill(s.blood_frac.clamp(0.05, 1.0)),
            );
        }
        out.push_sprite(
            self.blood_orb_glass,
            [orb_x + 8.0, orb_y + 8.0, orb_sz - 16.0, orb_sz - 16.0],
            [1.0, 1.0, 1.0, 0.72],
        );
        out.push_sprite(
            self.blood_orb_frame,
            [orb_x - 4.0, orb_y - 4.0, orb_sz + 8.0, orb_sz + 8.0],
            [1.0, 1.0, 1.0, 1.0],
        );
        // Blood type badge at bottom of the Blood Orb
        out.push_sprite(
            self.blood_type_frame,
            [cx - 17.0, orb_y + orb_sz - 24.0, 34.0, 34.0],
            [1.0, 1.0, 1.0, 0.98],
        );
        let orb_badge = if s.blood_is_beast {
            self.blood_type_beast
        } else {
            self.blood_type_scholar
        };
        out.push_sprite(
            orb_badge,
            [cx - 11.0, orb_y + orb_sz - 18.0, 22.0, 22.0],
            [1.0, 1.0, 1.0, 0.98],
        );
        {
            let mut txt = Vec::new();
            let bq = format!("{}%", s.blood_quality);
            self.font.push_text_centered(
                &mut txt,
                &bq,
                cx,
                orb_y + orb_sz * 0.44,
                1.45,
                [1.0, 0.92, 0.92, 0.98],
            );
            for q in txt {
                out.push(FONT_TEX_IDX, q);
            }
        }

        // -----------------------------------------------------------------
        // 3. TOP-RIGHT CIRCULAR MINIMAP + SUN/MOON DAY-NIGHT DIAL
        // -----------------------------------------------------------------
        let map_sz = 148.0;
        let map_x = w - map_sz - 20.0;
        let map_y = 20.0;
        let map_cx = map_x + map_sz * 0.5;
        let map_cy = map_y + map_sz * 0.5;

        // Circular radar ground disk (live top-down orthographic terrain render when provided!)
        if s.has_minimap_tex {
            out.push(
                MINIMAP_TEX_IDX,
                UiQuad::tinted(
                    [map_x + 10.0, map_y + 10.0, map_sz - 20.0, map_sz - 20.0],
                    full_uv,
                    [0.92, 0.94, 0.96, 0.95],
                )
                .with_circle_mask(0.49),
            );
        } else {
            out.push(
                WHITE_TEX_IDX,
                UiQuad::tinted(
                    [map_x + 10.0, map_y + 10.0, map_sz - 20.0, map_sz - 20.0],
                    full_uv,
                    [0.10, 0.14, 0.12, 0.86],
                )
                .with_circle_mask(0.5),
            );
        }
        // Subtle inner compass ring on minimap
        out.push(
            WHITE_TEX_IDX,
            UiQuad::tinted(
                [map_cx - 32.0, map_cy - 32.0, 64.0, 64.0],
                full_uv,
                [0.85, 0.80, 0.68, 0.12],
            )
            .with_circle_mask(0.5),
        );
        // Enemy red blips on minimap
        for e in &s.enemies {
            let bx = map_cx + (e.rel_xz[0] * 2.4).clamp(-46.0, 46.0);
            let by = map_cy + (e.rel_xz[1] * 2.4).clamp(-46.0, 46.0);
            out.push(
                WHITE_TEX_IDX,
                UiQuad::tinted(
                    [bx - 4.0, by - 4.0, 8.0, 8.0],
                    full_uv,
                    [0.95, 0.20, 0.22, 0.98],
                )
                .with_circle_mask(0.5),
            );
        }
        // Vampire player gold blip at center
        out.push(
            WHITE_TEX_IDX,
            UiQuad::tinted(
                [map_cx - 4.5, map_cy - 4.5, 9.0, 9.0],
                full_uv,
                [0.98, 0.88, 0.42, 1.0],
            )
            .with_circle_mask(0.5),
        );
        // Original gothic Map_Frame & East compass mark
        out.push_sprite(
            self.map_frame,
            [map_x, map_y, map_sz, map_sz],
            [1.0, 1.0, 1.0, 1.0],
        );
        out.push_sprite(
            self.compass_east,
            [map_x + map_sz - 14.0, map_cy - 8.0, 16.0, 16.0],
            [0.95, 0.88, 0.65, 0.95],
        );

        // Day/Night Sun/Moon Dial mounted to the left of the Minimap
        let clk_sz = 58.0;
        let clk_x = map_x - clk_sz + 8.0;
        let clk_y = map_y + 10.0;
        out.push_sprite(
            self.clock_bg,
            [clk_x + 4.0, clk_y + 4.0, clk_sz - 8.0, clk_sz - 8.0],
            [1.0, 1.0, 1.0, 0.95],
        );
        let cel_sp = if s.is_day {
            self.clock_sun
        } else {
            self.clock_moon
        };
        if let Some(sp) = cel_sp {
            let angle = (s.day_progress - 0.5) * std::f32::consts::PI;
            out.push(
                sp.tex_idx,
                UiQuad::tinted(
                    [clk_x + 12.0, clk_y + 12.0, clk_sz - 24.0, clk_sz - 24.0],
                    sp.uv,
                    [1.0, 1.0, 1.0, 1.0],
                )
                .with_rotation(angle),
            );
        }
        out.push_sprite(
            self.clock_face,
            [clk_x, clk_y, clk_sz, clk_sz],
            [1.0, 1.0, 1.0, 1.0],
        );

        // Biome & time text below Minimap
        {
            let mut txt = Vec::new();
            self.font.push_text_centered(
                &mut txt,
                "SILVERLIGHT HILLS",
                map_cx,
                map_y + map_sz + 6.0,
                1.2,
                [0.92, 0.88, 0.78, 0.96],
            );
            self.font.push_text_centered(
                &mut txt,
                &s.time_label,
                map_cx,
                map_y + map_sz + 20.0,
                1.15,
                if s.is_day {
                    [0.98, 0.84, 0.42, 0.98]
                } else {
                    [0.64, 0.78, 1.0, 0.98]
                },
            );
            for q in txt {
                out.push(FONT_TEX_IDX, q);
            }
        }

        // -----------------------------------------------------------------
        // 3B. TOP-LEFT V BLOOD / OBJECTIVE TRACKER + BOTTOM-LEFT HOTBAR 1..8
        // -----------------------------------------------------------------
        let tr_x = 18.0;
        let tr_y = 18.0;
        self.push_sprite_or_flat(
            &mut out,
            self.menu_bg,
            [tr_x, tr_y, 316.0, 68.0],
            [0.09, 0.08, 0.11, 0.80],
        );
        out.push_sprite(
            self.announcement_skull,
            [tr_x + 10.0, tr_y + 12.0, 34.0, 34.0],
            [0.95, 0.28, 0.30, 0.96],
        );
        let env_icon = if s.is_day {
            self.announcement_sun
        } else {
            self.announcement_moon
        };
        out.push_sprite(
            env_icon,
            [tr_x + 280.0, tr_y + 10.0, 26.0, 26.0],
            if s.is_day {
                [0.98, 0.82, 0.36, 0.95]
            } else {
                [0.64, 0.80, 1.0, 0.95]
            },
        );
        {
            let mut txt = Vec::new();
            self.font.push_text(
                &mut txt,
                "HUNT: SILVERLIGHT VALLEY",
                tr_x + 52.0,
                tr_y + 11.0,
                1.18,
                [0.96, 0.86, 0.62, 0.98],
            );
            let alive = s.enemies.len();
            let obj = format!("Targets remaining: {alive} / 2");
            self.font.push_text(
                &mut txt,
                &obj,
                tr_x + 52.0,
                tr_y + 30.0,
                1.05,
                [0.88, 0.86, 0.84, 0.94],
            );
            let env_str = if s.is_day {
                "Sun Exposure: Seek Shadow"
            } else {
                "Nightfall: Vampire Ascendant"
            };
            self.font.push_text(
                &mut txt,
                env_str,
                tr_x + 52.0,
                tr_y + 47.0,
                0.95,
                if s.is_day {
                    [0.98, 0.72, 0.34, 0.95]
                } else {
                    [0.65, 0.80, 1.0, 0.95]
                },
            );
            for q in txt {
                out.push(FONT_TEX_IDX, q);
            }
        }

        // Bottom-left compact 4-slot Quick Item Hotbar (1..4) with original ItemFrame_Normal/Hover
        let hb_sz = 36.0;
        let hb_x0 = 20.0;
        let hb_y0 = h - hb_sz - 18.0;
        let hotbar_keys = ["1", "2", "3", "4"];
        for (idx, hk) in hotbar_keys.iter().enumerate() {
            let hx = hb_x0 + idx as f32 * (hb_sz + 5.0);
            let hovered = s.cursor_pos.is_some_and(|[mx, my]| {
                mx >= hx && mx <= hx + hb_sz && my >= hb_y0 && my <= hb_y0 + hb_sz
            });
            out.push_sprite(
                self.inv_slot,
                [hx, hb_y0, hb_sz, hb_sz],
                [0.85, 0.85, 0.90, 0.92],
            );
            if idx < self.item_icons.len() {
                out.push_sprite(
                    self.item_icons[idx],
                    [hx + 4.0, hb_y0 + 4.0, hb_sz - 8.0, hb_sz - 8.0],
                    [1.0, 1.0, 1.0, 0.98],
                );
            }
            let fr = if hovered {
                self.item_frame_hover.or(self.item_frame_normal)
            } else {
                self.item_frame_normal
            };
            out.push_sprite(
                fr,
                [hx - 2.0, hb_y0 - 2.0, hb_sz + 4.0, hb_sz + 4.0],
                [1.0, 1.0, 1.0, 0.95],
            );
            let mut txt = Vec::new();
            self.font.push_text(
                &mut txt,
                hk,
                hx + 4.0,
                hb_y0 + 2.0,
                0.88,
                [0.96, 0.90, 0.72, 0.96],
            );
            for q in txt {
                out.push(FONT_TEX_IDX, q);
            }
        }

        // Bottom-right subtle keybind hints ([TAB] Inv [J] Spells [K] V Blood [M] Map [V] Wolf [B] Build)
        {
            let mut txt = Vec::new();
            let hint = if s.wolf_form {
                "WOLF FORM ACTIVE (1.45x SPD)   [V] Human   [K] V Blood   [M] Map"
            } else {
                "[TAB] Inv  [J] Spells  [K] V Blood  [M] Map  [V] Wolf  [B] Build"
            };
            self.font.push_text(
                &mut txt,
                hint,
                w - 438.0,
                h - 24.0,
                0.92,
                if s.wolf_form {
                    [0.98, 0.78, 0.36, 0.96]
                } else {
                    [0.82, 0.78, 0.70, 0.88]
                },
            );
            for q in txt {
                out.push(FONT_TEX_IDX, q);
            }
        }

        // -----------------------------------------------------------------
        // 4. 1:1 INTERACTIVE INVENTORY MENU (Tab)
        // -----------------------------------------------------------------
        if s.show_inventory {
            let mw = 390.0;
            let mh = 340.0;
            let mx = 36.0;
            let my = 96.0;
            self.push_sprite_or_flat(
                &mut out,
                self.menu_bg,
                [mx, my, mw, mh],
                [0.12, 0.11, 0.14, 0.94],
            );
            out.push_sprite(
                self.inv_doll_frame,
                [mx + 18.0, my + 44.0, 128.0, 180.0],
                [1.0, 1.0, 1.0, 0.95],
            );
            out.push_sprite(
                self.inv_doll,
                [mx + 30.0, my + 56.0, 104.0, 156.0],
                [0.85, 0.82, 0.88, 0.9],
            );

            // 4x4 Inventory grid using real InventorySlot & ItemFrame_Normal + real item icons
            let gx0 = mx + 164.0;
            let gy0 = my + 46.0;
            let gsz = 46.0;
            for row in 0..4 {
                for col in 0..4 {
                    let idx = row * 4 + col;
                    let sx = gx0 + col as f32 * (gsz + 6.0);
                    let sy = gy0 + row as f32 * (gsz + 6.0);
                    out.push_sprite(self.inv_slot, [sx, sy, gsz, gsz], [0.9, 0.9, 0.95, 0.95]);
                    if idx < self.item_icons.len() {
                        out.push_sprite(
                            self.item_icons[idx],
                            [sx + 5.0, sy + 5.0, gsz - 10.0, gsz - 10.0],
                            [1.0, 1.0, 1.0, 1.0],
                        );
                    }
                    out.push_sprite(
                        self.item_frame_normal,
                        [sx - 2.0, sy - 2.0, gsz + 4.0, gsz + 4.0],
                        [1.0, 1.0, 1.0, 0.9],
                    );
                }
            }

            let mut txt = Vec::new();
            self.font.push_text(
                &mut txt,
                "VAMPIRE INVENTORY [TAB]",
                mx + 18.0,
                my + 16.0,
                1.45,
                [0.96, 0.86, 0.62, 1.0],
            );
            let st1 = format!(
                "GEAR LVL: {}   MAX HP: {:.0}",
                s.gear_level, s.player_max_hp
            );
            let st2 = format!("PHYS: {:.1}   SPELL: {:.1}", s.phys_power, s.spell_power);
            self.font.push_text(
                &mut txt,
                &st1,
                mx + 18.0,
                my + 244.0,
                1.25,
                [0.92, 0.92, 0.95, 0.96],
            );
            self.font.push_text(
                &mut txt,
                &st2,
                mx + 18.0,
                my + 266.0,
                1.25,
                [0.85, 0.78, 0.96, 0.96],
            );
            self.font.push_text(
                &mut txt,
                "BLOOD: 92% SCHOLAR",
                mx + 18.0,
                my + 292.0,
                1.25,
                [0.96, 0.34, 0.38, 0.98],
            );
            for q in txt {
                out.push(FONT_TEX_IDX, q);
            }
        }

        // -----------------------------------------------------------------
        // 5. 1:1 CASTLE HEART MENU (H / B)
        // -----------------------------------------------------------------
        if s.show_castle {
            let cw = 320.0;
            let ch = 260.0;
            let chx = w - cw - 36.0;
            let chy = 210.0;
            self.push_sprite_or_flat(
                &mut out,
                self.menu_bg,
                [chx, chy, cw, ch],
                [0.13, 0.10, 0.12, 0.94],
            );
            out.push_sprite(
                self.castle_header,
                [chx + cw * 0.5 - 32.0, chy + 10.0, 64.0, 48.0],
                [1.0, 1.0, 1.0, 0.96],
            );
            out.push_sprite(
                self.castle_line,
                [chx + 20.0, chy + 66.0, cw - 40.0, 6.0],
                [0.9, 0.75, 0.55, 0.9],
            );
            out.push_sprite(
                self.castle_on,
                [chx + 24.0, chy + 84.0, 52.0, 52.0],
                [1.0, 1.0, 1.0, 1.0],
            );
            out.push_sprite(
                self.castle_capacity,
                [chx + 88.0, chy + 86.0, 206.0, 46.0],
                [1.0, 1.0, 1.0, 0.95],
            );
            out.push_sprite(
                self.castle_upgrade,
                [chx + 24.0, chy + 154.0, 38.0, 38.0],
                [1.0, 1.0, 1.0, 0.98],
            );

            let mut txt = Vec::new();
            self.font.push_text_centered(
                &mut txt,
                "CASTLE HEART [H]",
                chx + cw * 0.5,
                chy + 50.0,
                1.35,
                [0.98, 0.86, 0.58, 1.0],
            );
            self.font.push_text(
                &mut txt,
                &s.castle_status,
                chx + 98.0,
                chy + 96.0,
                1.2,
                [0.95, 0.92, 0.90, 1.0],
            );
            let ess_str = format!("ESSENCE: {} / 500", s.castle_essence);
            self.font.push_text(
                &mut txt,
                &ess_str,
                chx + 98.0,
                chy + 114.0,
                1.15,
                [0.96, 0.36, 0.40, 1.0],
            );
            self.font.push_text(
                &mut txt,
                "UPGRADE CASTLE HEART",
                chx + 72.0,
                chy + 166.0,
                1.2,
                [0.94, 0.88, 0.72, 0.98],
            );
            self.font.push_text(
                &mut txt,
                "TILES: 42 / 150   DECAY: 4D 12H",
                chx + 24.0,
                chy + 212.0,
                1.15,
                [0.80, 0.82, 0.88, 0.95],
            );
            for q in txt {
                out.push(FONT_TEX_IDX, q);
            }
        }

        // -----------------------------------------------------------------
        // 6. 1:1 SPELLBOOK MENU (J) — BLOOD MAGIC SCHOOL
        // -----------------------------------------------------------------
        if s.show_spellbook {
            let sw = 360.0;
            let sh = 310.0;
            let sx0 = cx - sw * 0.5;
            let sy0 = 96.0;
            self.push_sprite_or_flat(
                &mut out,
                self.menu_bg,
                [sx0, sy0, sw, sh],
                [0.11, 0.09, 0.14, 0.95],
            );
            let spells = [
                (2usize, "SHADOWBOLT [E]", "180% Spell Power • 3.5s CD"),
                (3usize, "VEIL OF BLOOD [SPC]", "Dash + Illusion • 8.0s CD"),
                (4usize, "BLOOD RITE [R]", "Counter + Leech • 9.0s CD"),
                (5usize, "BLOOD MEND [C]", "Recoverable HP Channel"),
                (7usize, "CRIMSON BEAM [T]", "Ultimate • 600% Spell Power"),
            ];
            let mut txt = Vec::new();
            self.font.push_text_centered(
                &mut txt,
                "BLOOD SPELLBOOK [J]",
                sx0 + sw * 0.5,
                sy0 + 16.0,
                1.42,
                [0.98, 0.84, 0.62, 1.0],
            );
            for (row, &(icon_idx, title, desc)) in spells.iter().enumerate() {
                let ry = sy0 + 48.0 + row as f32 * 50.0;
                out.push_sprite(
                    self.ability_slot_bg,
                    [sx0 + 18.0, ry, 40.0, 40.0],
                    [0.9, 0.9, 0.95, 0.96],
                );
                out.push_sprite(
                    self.ability_icons[icon_idx],
                    [sx0 + 21.0, ry + 3.0, 34.0, 34.0],
                    [1.0, 1.0, 1.0, 1.0],
                );
                let fr = if icon_idx == 7 {
                    self.ability_frame_ulti
                } else if icon_idx == 3 {
                    self.ability_frame_travel
                } else {
                    self.ability_frame_basic
                };
                out.push_sprite(fr, [sx0 + 14.0, ry - 4.0, 48.0, 48.0], [1.0, 1.0, 1.0, 1.0]);
                self.font.push_text(
                    &mut txt,
                    title,
                    sx0 + 70.0,
                    ry + 4.0,
                    1.15,
                    [0.96, 0.90, 0.82, 1.0],
                );
                self.font.push_text(
                    &mut txt,
                    desc,
                    sx0 + 70.0,
                    ry + 22.0,
                    0.95,
                    [0.82, 0.72, 0.86, 0.94],
                );
            }
            for q in txt {
                out.push(FONT_TEX_IDX, q);
            }
        }

        // -----------------------------------------------------------------
        // 7. 1:1 V BLOOD BOSS TRACKER (K) — REAL BOSS HEAD PORTRAITS
        // -----------------------------------------------------------------
        if s.show_vblood {
            let vw = 430.0;
            let vh = 370.0;
            let vx = 34.0;
            let vy = 96.0;
            self.push_sprite_or_flat(
                &mut out,
                self.menu_bg,
                [vx, vy, vw, vh],
                [0.10, 0.08, 0.12, 0.95],
            );
            let bosses = [
                ("KEELY THE FROST ARCHER", 20u32, "Frost Bat • Tannery"),
                ("OCTAVIAN MILITIA CAPTAIN", 58u32, "Mirror Strike • Anvil"),
                ("MAIRWYN ELEMENTALIST", 70u32, "Crystal Lance • Imperial"),
                ("LORD STYX NIGHT CHAMPION", 84u32, "Bat Form • Dark Silver"),
                ("SOLARUS THE IMMACULATE", 86u32, "Soul Shard of Solarus"),
            ];
            let mut txt = Vec::new();
            self.font.push_text_centered(
                &mut txt,
                "V BLOOD CARRIERS [K]",
                vx + vw * 0.5,
                vy + 14.0,
                1.42,
                [0.98, 0.34, 0.36, 1.0],
            );
            for (idx, &(bname, lv, reward)) in bosses.iter().enumerate() {
                let ry = vy + 46.0 + idx as f32 * 60.0;
                out.push_sprite(
                    self.inv_slot,
                    [vx + 18.0, ry, 48.0, 48.0],
                    [0.9, 0.9, 0.95, 0.95],
                );
                out.push_sprite(
                    self.vblood_portraits[idx],
                    [vx + 20.0, ry + 2.0, 44.0, 44.0],
                    [1.0, 1.0, 1.0, 1.0],
                );
                out.push_sprite(
                    self.item_frame_normal,
                    [vx + 16.0, ry - 2.0, 52.0, 52.0],
                    [0.95, 0.80, 0.72, 0.98],
                );
                let title = format!("Lv.{lv}  {bname}");
                self.font.push_text(
                    &mut txt,
                    &title,
                    vx + 78.0,
                    ry + 6.0,
                    1.08,
                    [0.98, 0.90, 0.76, 1.0],
                );
                self.font.push_text(
                    &mut txt,
                    reward,
                    vx + 78.0,
                    ry + 25.0,
                    0.92,
                    [0.84, 0.74, 0.88, 0.94],
                );
            }
            for q in txt {
                out.push(FONT_TEX_IDX, q);
            }
        }

        // -----------------------------------------------------------------
        // 8. 1:1 FULL-SCREEN WORLD MAP (M)
        // -----------------------------------------------------------------
        if s.show_world_map {
            let mw = 420.0;
            let mh = 420.0;
            let mx = w - mw - 42.0;
            let my = 96.0;
            let mcx = mx + mw * 0.5;
            let mcy = my + mh * 0.5;
            self.push_sprite_or_flat(
                &mut out,
                self.menu_bg,
                [mx - 14.0, my - 34.0, mw + 28.0, mh + 56.0],
                [0.09, 0.08, 0.11, 0.95],
            );
            if s.has_minimap_tex {
                out.push(
                    MINIMAP_TEX_IDX,
                    UiQuad::tinted(
                        [mx + 14.0, my + 14.0, mw - 28.0, mh - 28.0],
                        full_uv,
                        [0.95, 0.96, 0.98, 0.98],
                    )
                    .with_circle_mask(0.49),
                );
            }
            // Enemy markers + Player marker on World Map
            for e in &s.enemies {
                let bx = mcx + (e.rel_xz[0] * 7.5).clamp(-150.0, 150.0);
                let by = mcy + (e.rel_xz[1] * 7.5).clamp(-150.0, 150.0);
                out.push(
                    WHITE_TEX_IDX,
                    UiQuad::tinted(
                        [bx - 6.0, by - 6.0, 12.0, 12.0],
                        full_uv,
                        [0.96, 0.22, 0.24, 0.98],
                    )
                    .with_circle_mask(0.5),
                );
            }
            out.push(
                WHITE_TEX_IDX,
                UiQuad::tinted(
                    [mcx - 7.0, mcy - 7.0, 14.0, 14.0],
                    full_uv,
                    [1.0, 0.88, 0.36, 1.0],
                )
                .with_circle_mask(0.5),
            );
            out.push_sprite(self.map_frame, [mx, my, mw, mh], [1.0, 1.0, 1.0, 1.0]);
            let mut txt = Vec::new();
            self.font.push_text_centered(
                &mut txt,
                "VARDORAN — SILVERLIGHT HILLS [M]",
                mcx,
                my - 22.0,
                1.35,
                [0.98, 0.88, 0.64, 1.0],
            );
            for q in txt {
                out.push(FONT_TEX_IDX, q);
            }
        }

        out
    }

    fn push_sprite_or_flat(
        &self,
        out: &mut BuiltHud,
        sp: Option<LoadedSprite>,
        rect: [f32; 4],
        color: [f32; 4],
    ) {
        if let Some(s) = sp {
            out.push(s.tex_idx, UiQuad::tinted(rect, s.uv, color));
        } else {
            out.push(
                WHITE_TEX_IDX,
                UiQuad::tinted(rect, [0.0, 0.0, 1.0, 1.0], color),
            );
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudAction {
    CastAbility(usize),
    UpgradeCastleHeart,
}

/// Hit-test a left mouse click against interactive 1:1 HUD elements (Ability Bar slots &
/// Castle Heart Upgrade button).
pub fn hit_test_click(
    width: u32,
    height: u32,
    show_castle: bool,
    cursor: [f32; 2],
) -> Option<HudAction> {
    let w = width as f32;
    let h = height as f32;
    let cx = w * 0.5;
    let [mx, my] = cursor;

    // 1. Check 8 Ability Bar slots.
    let slot_sz = 48.0;
    let gap = 6.0;
    let orb_sz = 104.0;
    let bar_y = h - 76.0;
    let left_start = cx - orb_sz * 0.5 - 14.0 - 4.0 * slot_sz - 3.0 * gap;
    let right_start = cx + orb_sz * 0.5 + 14.0;
    for i in 0..8 {
        let sx = if i < 4 {
            left_start + i as f32 * (slot_sz + gap)
        } else {
            right_start + (i - 4) as f32 * (slot_sz + gap)
        };
        if mx >= sx && mx <= sx + slot_sz && my >= bar_y && my <= bar_y + slot_sz {
            return Some(HudAction::CastAbility(i));
        }
    }

    // 2. Check Castle Heart Upgrade button when Castle Heart menu is open.
    if show_castle {
        let cw = 320.0;
        let chx = w - cw - 36.0;
        let chy = 210.0;
        if mx >= chx + 20.0 && mx <= chx + cw - 20.0 && my >= chy + 150.0 && my <= chy + 196.0 {
            return Some(HudAction::UpgradeCastleHeart);
        }
    }
    None
}

/// Project a world-space 3D point through `view_proj` into viewport pixel `(x, y)`.
pub fn project_world_to_screen(
    vp: &[[f32; 4]; 4],
    world: [f32; 3],
    width: u32,
    height: u32,
) -> Option<(f32, f32)> {
    let x = vp[0][0] * world[0] + vp[1][0] * world[1] + vp[2][0] * world[2] + vp[3][0];
    let y = vp[0][1] * world[0] + vp[1][1] * world[1] + vp[2][1] * world[2] + vp[3][1];
    let w = vp[0][3] * world[0] + vp[1][3] * world[1] + vp[2][3] * world[2] + vp[3][3];
    if w <= 0.1 {
        return None;
    }
    let ndc_x = x / w;
    let ndc_y = y / w;
    if !(-1.1..=1.1).contains(&ndc_x) || !(-1.1..=1.1).contains(&ndc_y) {
        return None;
    }
    let sx = (ndc_x * 0.5 + 0.5) * width as f32;
    let sy = (1.0 - (ndc_y * 0.5 + 0.5)) * height as f32;
    Some((sx, sy))
}
