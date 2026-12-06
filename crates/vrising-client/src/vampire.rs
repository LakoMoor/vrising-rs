//! Original skinned `HYB_VampireMale_Prefab` + `VampireMale_Unarmed_Walk_Forward` clip loader
//! directly from V Rising's UnityFS `ContentArchives`.

use anyhow::{ensure, Context, Result};
use rrising_content::GameContent;
use rrising_render::{
    clip_pose::sample_bones, mesh, skin::skin_static_pose, DrawCall, GpuMesh, GpuTexture, Instance,
    Renderer,
};
use unity_formats::{
    clip::{controller_clips, ClipData},
    scene::Scene,
};

pub struct SkinnedPartFrames {
    pub frames: Vec<GpuMesh>,
    pub tex: GpuTexture,
}

pub struct VampireRig {
    pub parts: Vec<SkinnedPartFrames>,
    pub clip_duration: f32,
}

impl VampireRig {
    pub fn load(renderer: &Renderer, content: &GameContent, sample_count: usize) -> Result<Self> {
        ensure!(sample_count > 0, "sample_count must be > 0");
        let scene = Scene::read(content.player(), "ae19a255904fd765632aa97a2d7c670c")?;
        let animator = scene
            .animators(content.player())?
            .into_iter()
            .find(|a| a.path.starts_with("HYB_VampireMale_Prefab/"))
            .context("HYB_VampireMale_Prefab animator not found")?;
        let root = scene
            .transform_of(animator.game_object)
            .context("animator root")?;
        let controller = animator.controller.context("animator controller")?;
        let data = content.player().decode(&controller)?;
        let base = match data.get("m_Controller") {
            Some(ptr) => content
                .player()
                .resolve(&controller.file, ptr)?
                .context("base controller")?,
            None => controller,
        };
        let clips = controller_clips(content.player(), &base)?;
        let clip = ClipData::read(content.player(), clips.first().context("no clip")?)?;

        let (renderers, _) = scene.renderers(content.player())?;
        let mut parts = Vec::new();
        for r in renderers
            .into_iter()
            .filter(|r| r.path.starts_with("HYB_VampireMale_Prefab/") && r.skin.is_some())
        {
            let skin = r.skin.context("skin")?;
            let bones = skin
                .bones
                .iter()
                .map(|id| id.context("missing bone"))
                .collect::<Result<Vec<_>>>()?;
            let um = content.read_mesh(&r.mesh)?;
            let mat_ref = r.materials[0].as_ref().context("vampire material")?;
            let mat = content.read_material(mat_ref)?;
            let tex_ref = mat
                .textures
                .iter()
                .find(|(n, _)| n == "_BaseColorMap")
                .and_then(|(_, e)| e.texture.clone())
                .context("vampire _BaseColorMap")?;
            let ut = content.read_texture(&tex_ref)?;
            let tex = renderer.upload_texture(&ut)?;

            let mut frames = Vec::with_capacity(sample_count);
            for i in 0..sample_count {
                let t = clip.duration * i as f32 / sample_count as f32;
                let joints = sample_bones(&scene, root, &bones, &clip, t)?;
                let (verts, inds) = skin_static_pose(&um, &joints)?;
                let gpu = mesh::upload_vertices(
                    renderer.device(),
                    &format!("vampire_part_{}_{i}", parts.len()),
                    &verts,
                    &inds,
                    1,
                    false,
                )?;
                frames.push(gpu);
            }
            parts.push(SkinnedPartFrames { frames, tex });
        }
        ensure!(!parts.is_empty(), "no skinned vampire parts loaded");
        Ok(Self {
            parts,
            clip_duration: clip.duration.max(0.1),
        })
    }

    pub fn append_draws<'a>(
        &'a self,
        anim_time: f32,
        instance: &'a [Instance; 1],
        out: &mut Vec<DrawCall<'a>>,
    ) {
        let count = self.parts[0].frames.len();
        let phase = (anim_time / self.clip_duration).rem_euclid(1.0);
        let idx = ((phase * count as f32).floor() as usize) % count;
        for part in &self.parts {
            out.push(DrawCall {
                mesh: &part.frames[idx],
                instances: instance.as_slice(),
                texture: &part.tex.view,
                cutout: false,
            });
        }
    }
}
