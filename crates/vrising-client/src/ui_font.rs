//! High-DPI antialiased serif/gothic TrueType font atlas (`fontdue` + `georgiab.ttf` / `cambriab.ttf`)
//! for 1:1 V Rising HUD typography: crisp drop-shadowed headers, enemy nameplates, HP/Blood values,
//! keybinds, and cooldown timers.

use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;
use rrising_render::{texture::TextureData, GpuTexture};

use crate::shadow_renderer::UiQuad;

const ATLAS_W: u32 = 512;
const ATLAS_H: u32 = 512;
const BASE_PX: f32 = 28.0;

#[derive(Clone, Copy)]
struct GlyphEntry {
    uv: [f32; 4],
    width: f32,
    height: f32,
    xmin: f32,
    ymin: f32,
    advance: f32,
}

pub struct UiFont {
    pub atlas: GpuTexture,
    glyphs: HashMap<char, GlyphEntry>,
    ascent: f32,
}

fn load_system_serif_ttf() -> Option<Vec<u8>> {
    let candidates = [
        r"C:\Windows\Fonts\georgiab.ttf",
        r"C:\Windows\Fonts\georgia.ttf",
        r"C:\Windows\Fonts\cambriab.ttf",
        r"C:\Windows\Fonts\timesbd.ttf",
    ];
    for p in candidates {
        if Path::new(p).exists() {
            if let Ok(bytes) = std::fs::read(p) {
                return Some(bytes);
            }
        }
    }
    None
}

impl UiFont {
    pub fn build(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Self> {
        let mut rgba = vec![0u8; (ATLAS_W * ATLAS_H * 4) as usize];
        let mut glyphs = HashMap::new();
        let mut ascent = BASE_PX * 0.78;

        if let Some(ttf_bytes) = load_system_serif_ttf() {
            if let Ok(font) = fontdue::Font::from_bytes(ttf_bytes, fontdue::FontSettings::default())
            {
                if let Some(lm) = font.horizontal_line_metrics(BASE_PX) {
                    ascent = lm.ascent;
                }
                let pad = 2u32;
                let mut pen_x = pad;
                let mut pen_y = pad;
                let mut row_h = 0u32;

                for code in 32u32..127u32 {
                    let ch = code as u8 as char;
                    let (metrics, bitmap) = font.rasterize(ch, BASE_PX);
                    let gw = metrics.width as u32;
                    let gh = metrics.height as u32;
                    if pen_x + gw + pad >= ATLAS_W {
                        pen_x = pad;
                        pen_y += row_h + pad;
                        row_h = 0;
                    }
                    if pen_y + gh + pad >= ATLAS_H {
                        break;
                    }
                    for row in 0..gh {
                        for col in 0..gw {
                            let alpha = bitmap[(row * gw + col) as usize];
                            if alpha > 0 {
                                let px = pen_x + col;
                                // TextureData::upload flips rows for Unity bottom-up convention.
                                let py = ATLAS_H - 1 - (pen_y + row);
                                let off = ((py * ATLAS_W + px) * 4) as usize;
                                rgba[off] = 255;
                                rgba[off + 1] = 255;
                                rgba[off + 2] = 255;
                                rgba[off + 3] = alpha;
                            }
                        }
                    }
                    let u0 = pen_x as f32 / ATLAS_W as f32;
                    let u1 = (pen_x + gw) as f32 / ATLAS_W as f32;
                    let v0 = pen_y as f32 / ATLAS_H as f32;
                    let v1 = (pen_y + gh) as f32 / ATLAS_H as f32;
                    glyphs.insert(
                        ch,
                        GlyphEntry {
                            uv: [u0, v0, u1, v1],
                            width: gw as f32,
                            height: gh as f32,
                            xmin: metrics.xmin as f32,
                            ymin: metrics.ymin as f32,
                            advance: metrics.advance_width,
                        },
                    );
                    pen_x += gw + pad;
                    row_h = row_h.max(gh);
                }
            }
        }

        let td = TextureData {
            name: "ui_serif_font_atlas".into(),
            width: ATLAS_W,
            height: ATLAS_H,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            levels: vec![rgba],
        };
        let atlas = td.upload(device, queue, device.features())?;
        Ok(Self {
            atlas,
            glyphs,
            ascent,
        })
    }

    /// Map legacy `scale` (originally ~1.0..1.6 for 8px bitmap) to crisp serif pixel height.
    fn scale_factor(scale: f32) -> f32 {
        (scale * 11.5) / BASE_PX
    }

    pub fn measure_width(&self, text: &str, scale: f32) -> f32 {
        let s = Self::scale_factor(scale);
        text.chars()
            .map(|c| {
                self.glyphs
                    .get(&c)
                    .map(|g| g.advance * s)
                    .unwrap_or(BASE_PX * 0.45 * s)
            })
            .sum()
    }

    /// Push drop-shadowed antialiased serif text quads into `out`.
    pub fn push_text(
        &self,
        out: &mut Vec<UiQuad>,
        text: &str,
        x: f32,
        y: f32,
        scale: f32,
        color: [f32; 4],
    ) {
        let s = Self::scale_factor(scale);
        let baseline = y + self.ascent * s * 0.85;
        let shadow_off = (scale * 1.15).clamp(1.0, 2.2);
        let mut cx = x;
        for c in text.chars() {
            if let Some(g) = self.glyphs.get(&c) {
                if g.width > 0.5 && g.height > 0.5 {
                    let gx = cx + g.xmin * s;
                    let gy = baseline - (g.ymin + g.height) * s;
                    let gw = g.width * s;
                    let gh = g.height * s;
                    // Soft gothic dark outline / drop shadow for high contrast over terrain.
                    out.push(UiQuad::tinted(
                        [gx + shadow_off, gy + shadow_off, gw, gh],
                        g.uv,
                        [0.02, 0.02, 0.04, color[3] * 0.90],
                    ));
                    out.push(UiQuad::tinted([gx, gy, gw, gh], g.uv, color));
                }
                cx += g.advance * s;
            } else {
                cx += BASE_PX * 0.45 * s;
            }
        }
    }

    pub fn push_text_centered(
        &self,
        out: &mut Vec<UiQuad>,
        text: &str,
        center_x: f32,
        y: f32,
        scale: f32,
        color: [f32; 4],
    ) {
        let w = self.measure_width(text, scale);
        self.push_text(out, text, center_x - w * 0.5, y, scale, color);
    }
}
