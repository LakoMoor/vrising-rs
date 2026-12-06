//! 1:1 2D HUD renderer using original V Rising action-bar frame art (`rrising-content::hud`)
//! + screen-space projected enemy health bars & vampire vitals over `rrising-render::overlay`.

use anyhow::Result;
use rrising_content::GameContent;
use rrising_render::{
    overlay::{ActionBarLayout, OverlayDraw},
    texture::TextureData,
    GpuTexture, Renderer,
};

pub struct HudAssets {
    pub action_bar_tex: Option<(GpuTexture, [f32; 4], ActionBarLayout)>,
    pub bg_dark: GpuTexture,
    pub hp_crimson: GpuTexture,
    pub enemy_hp_red: GpuTexture,
    pub blood_ruby: GpuTexture,
    pub cooldown_veil: GpuTexture,
    pub day_gold: GpuTexture,
    pub night_indigo: GpuTexture,
}

impl HudAssets {
    pub fn load(renderer: &Renderer, content: &GameContent) -> Result<Self> {
        let dev = renderer.device();
        let queue = renderer.queue();
        let feats = dev.features();

        let action_bar_tex = rrising_content::hud::candidate_action_bar(content)
            .ok()
            .and_then(|frame| {
                let ut = content.read_texture(&frame.texture).ok()?;
                let gpu = renderer.upload_texture(&ut).ok()?;
                let layout = ActionBarLayout {
                    slot_size: frame.slot_size,
                    frame_extra: frame.frame_extra,
                    anchor_position: frame.anchor_position,
                    spacing: frame.spacing,
                    count: frame.count,
                };
                Some((gpu, [0.0, 0.0, 1.0, 1.0], layout))
            });

        let flat = |label: &str, rgba: [u8; 4]| -> Result<GpuTexture> {
            TextureData::flat(label, rgba).upload(dev, queue, feats)
        };

        Ok(Self {
            action_bar_tex,
            bg_dark: flat("hud_bg", [14, 14, 18, 215])?,
            hp_crimson: flat("hud_hp", [185, 28, 36, 245])?,
            enemy_hp_red: flat("enemy_hp", [215, 42, 42, 240])?,
            blood_ruby: flat("hud_blood", [145, 16, 48, 245])?,
            cooldown_veil: flat("hud_cd", [12, 16, 26, 170])?,
            day_gold: flat("hud_day", [235, 185, 70, 235])?,
            night_indigo: flat("hud_night", [75, 105, 210, 235])?,
        })
    }
}

pub struct HudFrameState {
    pub width: u32,
    pub height: u32,
    pub player_hp_frac: f32,
    pub blood_frac: f32,
    pub is_day: bool,
    pub day_progress: f32,
    pub cooldowns: [f32; 8],
    /// `(screen_x, screen_y, hp_fraction)` for each visible living enemy.
    pub enemy_bars: Vec<(f32, f32, f32)>,
}

pub struct HudRects {
    pub bar_slots: Vec<[f32; 4]>,
    pub cd_rects: Vec<[f32; 4]>,
    pub bg_rects: Vec<[f32; 4]>,
    pub player_hp_rects: Vec<[f32; 4]>,
    pub blood_rects: Vec<[f32; 4]>,
    pub enemy_hp_rects: Vec<[f32; 4]>,
    pub clock_rects: Vec<[f32; 4]>,
}

impl HudAssets {
    pub fn build_rects(&self, state: &HudFrameState) -> HudRects {
        let w = state.width as f32;
        let h = state.height as f32;
        let mut bg_rects = Vec::new();
        let mut player_hp_rects = Vec::new();
        let mut blood_rects = Vec::new();
        let mut enemy_hp_rects = Vec::new();
        let mut clock_rects = Vec::new();

        // Player HP & Blood vitals above the bottom-center action bar (V Rising layout).
        let bar_w = 240.0;
        let bar_x = w * 0.5 - bar_w * 0.5;
        let hp_y = h - 108.0;
        bg_rects.push([bar_x - 2.0, hp_y - 2.0, bar_w + 4.0, 16.0]);
        player_hp_rects.push([
            bar_x,
            hp_y,
            bar_w * state.player_hp_frac.clamp(0.0, 1.0),
            12.0,
        ]);

        let blood_y = h - 88.0;
        bg_rects.push([bar_x + 28.0, blood_y - 2.0, bar_w - 56.0, 12.0]);
        blood_rects.push([
            bar_x + 30.0,
            blood_y,
            (bar_w - 60.0) * state.blood_frac.clamp(0.0, 1.0),
            8.0,
        ]);

        // Top-right Day/Night cycle indicator bar.
        let cw = 150.0;
        let cx = w - cw - 24.0;
        let cy = 22.0;
        bg_rects.push([cx - 2.0, cy - 2.0, cw + 4.0, 14.0]);
        clock_rects.push([cx, cy, cw * state.day_progress.clamp(0.02, 1.0), 10.0]);

        // Screen-space projected enemy HP bars.
        for &(sx, sy, frac) in &state.enemy_bars {
            let ew = 68.0;
            let ex = sx - ew * 0.5;
            let ey = sy - 10.0;
            bg_rects.push([ex - 1.5, ey - 1.5, ew + 3.0, 10.0]);
            enemy_hp_rects.push([ex, ey, ew * frac.clamp(0.0, 1.0), 7.0]);
        }

        let (bar_slots, cd_rects) = if let Some((_, _, layout)) = &self.action_bar_tex {
            (
                layout.rects(state.width, state.height),
                layout.cooldown_rects(state.width, state.height, &state.cooldowns),
            )
        } else {
            (Vec::new(), Vec::new())
        };

        HudRects {
            bar_slots,
            cd_rects,
            bg_rects,
            player_hp_rects,
            blood_rects,
            enemy_hp_rects,
            clock_rects,
        }
    }

    pub fn overlay_draws<'a>(&'a self, rects: &'a HudRects, is_day: bool) -> Vec<OverlayDraw<'a>> {
        let mut out = Vec::new();
        let full_uv = [0.0, 0.0, 1.0, 1.0];
        if !rects.bg_rects.is_empty() {
            out.push(OverlayDraw {
                texture: &self.bg_dark.view,
                rects: &rects.bg_rects,
                uv: full_uv,
            });
        }
        if !rects.player_hp_rects.is_empty() {
            out.push(OverlayDraw {
                texture: &self.hp_crimson.view,
                rects: &rects.player_hp_rects,
                uv: full_uv,
            });
        }
        if !rects.blood_rects.is_empty() {
            out.push(OverlayDraw {
                texture: &self.blood_ruby.view,
                rects: &rects.blood_rects,
                uv: full_uv,
            });
        }
        if !rects.enemy_hp_rects.is_empty() {
            out.push(OverlayDraw {
                texture: &self.enemy_hp_red.view,
                rects: &rects.enemy_hp_rects,
                uv: full_uv,
            });
        }
        if !rects.clock_rects.is_empty() {
            out.push(OverlayDraw {
                texture: if is_day {
                    &self.day_gold.view
                } else {
                    &self.night_indigo.view
                },
                rects: &rects.clock_rects,
                uv: full_uv,
            });
        }
        if let Some((tex, uv, _)) = &self.action_bar_tex {
            if !rects.bar_slots.is_empty() {
                out.push(OverlayDraw {
                    texture: &tex.view,
                    rects: &rects.bar_slots,
                    uv: *uv,
                });
            }
        }
        if !rects.cd_rects.is_empty() {
            out.push(OverlayDraw {
                texture: &self.cooldown_veil.view,
                rects: &rects.cd_rects,
                uv: full_uv,
            });
        }
        out
    }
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
