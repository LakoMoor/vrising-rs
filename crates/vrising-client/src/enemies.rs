//! Real V Rising enemy 3D skeletal rig loader directly from `ContentArchives`.
//! Loads genuine `HYB_*` prefabs (`HYB_CreatureWolf_Cursed01`, `HYB_CreatureGhoul_SkeletonMage`,
//! `HYB_CreatureGhoul_BanditMugger`) with their original skinned meshes, BCn textures, and
//! animation clips.

use anyhow::{ensure, Context, Result};
use rrising_content::GameContent;
use rrising_render::{
    clip_pose::sample_bones,
    mesh::{self, build_vertices},
    skin::skin_static_pose,
    DrawCall, GpuMesh, GpuTexture, Instance, Renderer,
};
use unity_formats::{
    clip::{controller_clips, ClipData},
    scene::Scene,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimState {
    Idle,
    Run,
    #[allow(dead_code)]
    Cast,
    Death,
}

pub struct EnemyPartFrames {
    pub frames: Vec<GpuMesh>,
    pub idle_frame: usize,
    pub tex: GpuTexture,
    pub cutout: bool,
}

pub struct EnemyRig {
    pub name: String,
    pub parts: Vec<EnemyPartFrames>,
    pub clip_duration: f32,
}

impl EnemyRig {
    pub fn load_hybrid(
        renderer: &Renderer,
        content: &GameContent,
        file: &str,
        prefab_prefix: &str,
        sample_count: usize,
    ) -> Result<Self> {
        ensure!(sample_count > 0, "sample_count must be > 0");
        let scene = Scene::read(content.player(), file)?;

        // Try to find an animator + walk/run/idle clip for live skeletal animation.
        let clip_info = (|| -> Option<(i64, ClipData)> {
            let animator = scene
                .animators(content.player())
                .ok()?
                .into_iter()
                .find(|a| a.path.starts_with(prefab_prefix))?;
            let root = scene.transform_of(animator.game_object)?;
            let controller = animator.controller?;
            let data = content.player().decode(&controller).ok()?;
            let base = match data.get("m_Controller") {
                Some(ptr) => content.player().resolve(&controller.file, ptr).ok()??,
                None => controller,
            };
            let clips = controller_clips(content.player(), &base).ok()?;
            // Prefer a Walk/Run/Move clip, otherwise the first non-empty clip.
            let mut chosen: Option<ClipData> = None;
            for c_ref in &clips {
                if let Ok(cd) = ClipData::read(content.player(), c_ref) {
                    if cd.duration <= 0.05 {
                        continue;
                    }
                    let lname = cd.name.to_lowercase();
                    if lname.contains("walk") || lname.contains("run") || lname.contains("move") {
                        chosen = Some(cd);
                        break;
                    }
                    if chosen.is_none() {
                        chosen = Some(cd);
                    }
                }
            }
            chosen.map(|cd| (root, cd))
        })();

        let (renderers, _) = scene.renderers(content.player())?;
        let mut parts = Vec::new();
        let mut clip_duration = 1.0f32;
        if let Some((_, ref cd)) = clip_info {
            clip_duration = cd.duration.max(0.1);
        }

        for r in renderers
            .into_iter()
            .filter(|r| r.path.starts_with(prefab_prefix))
        {
            let Ok(um) = content.read_mesh(&r.mesh) else {
                continue;
            };
            let Some(mat_ref) = r.materials.first().and_then(|m| m.as_ref()) else {
                continue;
            };
            let Ok(mat) = content.read_material(mat_ref) else {
                continue;
            };
            if mat
                .keywords
                .iter()
                .any(|k| k == "_SURFACE_TYPE_TRANSPARENT")
                || mat.render_queue >= 3000
            {
                continue;
            }
            let cutout = mat.keywords.iter().any(|k| k == "_ALPHATEST_ON")
                || (2450..3000).contains(&mat.render_queue);
            let tex_ref = [
                "_BaseColorMap",
                "_BaseMap",
                "_MainTex",
                "_AlbedoMap",
                "_DiffuseMap",
            ]
            .iter()
            .find_map(|slot| {
                mat.textures
                    .iter()
                    .find(|(n, _)| n == slot)
                    .and_then(|(_, e)| e.texture.clone())
            })
            .or_else(|| mat.textures.iter().find_map(|(_, e)| e.texture.clone()));
            let Some(tex_ref) = tex_ref else {
                continue;
            };
            let Ok(ut) = content.read_texture(&tex_ref) else {
                continue;
            };
            let Ok(tex) = renderer.upload_texture(&ut) else {
                continue;
            };

            let mut frames = Vec::new();
            if let Some(skin) = r.skin {
                let bones: Vec<i64> = match skin
                    .bones
                    .iter()
                    .map(|id| id.context("missing bone"))
                    .collect::<Result<Vec<_>>>()
                {
                    Ok(b) => b,
                    Err(_) => continue,
                };
                if let Some((root, ref cd)) = clip_info {
                    for i in 0..sample_count {
                        let t = cd.duration * i as f32 / sample_count as f32;
                        let Ok(joints) = sample_bones(&scene, root, &bones, cd, t) else {
                            continue;
                        };
                        let Ok((verts, inds)) = skin_static_pose(&um, &joints) else {
                            continue;
                        };
                        let Ok(gpu) = mesh::upload_vertices(
                            renderer.device(),
                            &format!("{prefab_prefix}_{}_{i}", parts.len()),
                            &verts,
                            &inds,
                            1,
                            false,
                        ) else {
                            continue;
                        };
                        frames.push(gpu);
                    }
                }
                if frames.is_empty() {
                    if let Ok(joints) = bones
                        .iter()
                        .map(|&id| scene.world_of(id))
                        .collect::<std::result::Result<Vec<_>, _>>()
                    {
                        if let Ok((verts, inds)) = skin_static_pose(&um, &joints) {
                            if let Ok(gpu) = mesh::upload_vertices(
                                renderer.device(),
                                &format!("{prefab_prefix}_rest_{}", parts.len()),
                                &verts,
                                &inds,
                                1,
                                false,
                            ) {
                                frames.push(gpu);
                            }
                        }
                    }
                }
            } else if let Ok((verts, inds)) = build_vertices(&um) {
                if let Ok(gpu) = mesh::upload_vertices(
                    renderer.device(),
                    &format!("{prefab_prefix}_rigid_{}", parts.len()),
                    &verts,
                    &inds,
                    1,
                    false,
                ) {
                    frames.push(gpu);
                }
            }

            if !frames.is_empty() {
                parts.push(EnemyPartFrames {
                    frames,
                    idle_frame: 0,
                    tex,
                    cutout,
                });
            }
        }

        ensure!(
            !parts.is_empty(),
            "no renderable parts loaded for {prefab_prefix} in {file}"
        );
        Ok(Self {
            name: prefab_prefix.to_owned(),
            parts,
            clip_duration,
        })
    }

    #[allow(dead_code)]
    pub fn append_draws<'a>(
        &'a self,
        anim_time: f32,
        instance: &'a [Instance; 1],
        out: &mut Vec<DrawCall<'a>>,
    ) {
        self.append_draws_state(AnimState::Run, anim_time, instance, out);
    }

    pub fn append_draws_state<'a>(
        &'a self,
        state: AnimState,
        anim_time: f32,
        instance: &'a [Instance; 1],
        out: &mut Vec<DrawCall<'a>>,
    ) {
        let phase = (anim_time / self.clip_duration).rem_euclid(1.0);
        for part in &self.parts {
            let count = part.frames.len().max(1);
            let idx = match state {
                AnimState::Idle => part.idle_frame % count,
                AnimState::Run => ((phase * count as f32).floor() as usize) % count,
                AnimState::Cast => ((phase * 1.6 * count as f32).floor() as usize) % count,
                AnimState::Death => count - 1,
            };
            out.push(DrawCall {
                mesh: &part.frames[idx],
                instances: instance.as_slice(),
                texture: &part.tex.view,
                cutout: part.cutout,
            });
        }
    }
}
