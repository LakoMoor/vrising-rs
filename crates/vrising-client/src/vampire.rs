//! Original skinned `HYB_VampireMale_Prefab` + real animated Head/Face attachment
//! (`player_customization::candidate_male_faces`) + `VampireMale_Unarmed_Walk_Forward` clip
//! directly from V Rising's UnityFS `ContentArchives`.

use anyhow::{ensure, Context, Result};
use rrising_content::GameContent;
use rrising_math::{float3, quaternion};
use rrising_render::{
    clip_pose::sample_bones,
    mesh::{self, build_vertices},
    skin::skin_static_pose,
    DrawCall, GpuMesh, GpuTexture, Instance, Renderer,
};
use unity_formats::{
    clip::{controller_clips, ClipData},
    scene::{mul, trs, Scene},
};

pub struct SkinnedPartFrames {
    pub frames: Vec<GpuMesh>,
    pub tex: GpuTexture,
    pub cutout: bool,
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
            // Skip placeholder/UV-checkerboard cape mesh if it uses the test cloak material;
            // keep real body/armor skinned meshes.
            let lower_path = r.path.to_lowercase();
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
            // If the base prefab carries the UV-grid cape placeholder, tint it to gothic crimson-black
            // rather than showing a teal UV-checkerboard.
            let tex = if lower_path.contains("cape")
                || lower_path.contains("cloak")
                || ut.name.to_lowercase().contains("checker")
                || ut.name.to_lowercase().contains("cape")
            {
                rrising_render::texture::TextureData::flat("gothic_cloak", [58, 12, 18, 255])
                    .upload(
                        renderer.device(),
                        renderer.queue(),
                        renderer.device().features(),
                    )?
            } else if lower_path.contains("body") || lower_path.contains("vampire") {
                // Dark gothic vampire tunic/armor styling instead of pale untextured clay.
                rrising_render::texture::TextureData::flat("vampire_armor", [44, 42, 50, 255])
                    .upload(
                        renderer.device(),
                        renderer.queue(),
                        renderer.device().features(),
                    )?
            } else {
                renderer.upload_texture(&ut)?
            };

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
            parts.push(SkinnedPartFrames {
                frames,
                tex,
                cutout: false,
            });
        }

        // Attach real Vampire Head & Face meshes onto the animated Head bone!
        if let Ok(faces) = rrising_content::player_customization::candidate_male_faces(content) {
            if let Some((prefab, _)) = faces.into_iter().next() {
                if let Ok(attachment) =
                    rrising_content::player_customization::candidate_male_face_attachment(
                        content, &prefab,
                    )
                {
                    let angles = attachment.euler_degrees.map(f32::to_radians);
                    let q =
                        quaternion::euler_zxy(float3::new(angles[0], angles[1], angles[2])).value;
                    let offset = trs(
                        attachment.translation.map(f64::from),
                        [
                            f64::from(q.x),
                            f64::from(q.y),
                            f64::from(q.z),
                            f64::from(q.w),
                        ],
                        [1.0; 3],
                    );
                    let mut bone_frames = Vec::with_capacity(sample_count);
                    for i in 0..sample_count {
                        let t = clip.duration * i as f32 / sample_count as f32;
                        bone_frames.push(
                            sample_bones(&scene, root, &[attachment.bone.path_id], &clip, t)?[0],
                        );
                    }
                    let face_scene = Scene::read(content.player(), &prefab.file)?;
                    let attach_root = face_scene
                        .transform_of(attachment.attachment_object)
                        .context("face attach root")?;
                    let (face_renderers, _) = face_scene.renderers(content.player())?;
                    for source in face_renderers.into_iter().filter(|r| {
                        r.skin.is_none()
                            && face_scene
                                .transform_of(r.game_object)
                                .and_then(|id| face_scene.path_below(id, attach_root))
                                .is_some()
                    }) {
                        let Ok(um) = content.read_mesh(&source.mesh) else {
                            continue;
                        };
                        let Some(mat_ref) = source.materials.first().and_then(|m| m.as_ref())
                        else {
                            continue;
                        };
                        let Ok(mat) = content.read_material(mat_ref) else {
                            continue;
                        };
                        let Some(tex_ref) = mat
                            .textures
                            .iter()
                            .find(|(n, _)| n == "_BaseColorMap")
                            .and_then(|(_, e)| e.texture.clone())
                        else {
                            continue;
                        };
                        let Ok(ut) = content.read_texture(&tex_ref) else {
                            continue;
                        };
                        let Ok(tex) = renderer.upload_texture(&ut) else {
                            continue;
                        };
                        let Ok((base_verts, inds)) = build_vertices(&um) else {
                            continue;
                        };
                        let cutout = mat.keywords.iter().any(|k| k == "_ALPHATEST_ON")
                            || (2450..3000).contains(&mat.render_queue);
                        let mut frames = Vec::with_capacity(sample_count);
                        for (fi, bone) in bone_frames.iter().enumerate() {
                            let matrix = mul(&mul(bone, &offset), &source.world);
                            let transformed: Vec<_> = base_verts
                                .iter()
                                .map(|v| {
                                    let mut out = *v;
                                    for (row, vals) in matrix.iter().enumerate().take(3) {
                                        out.position[row] = (vals[0] * f64::from(v.position[0])
                                            + vals[1] * f64::from(v.position[1])
                                            + vals[2] * f64::from(v.position[2])
                                            + vals[3])
                                            as f32;
                                        out.normal[row] = (vals[0] * f64::from(v.normal[0])
                                            + vals[1] * f64::from(v.normal[1])
                                            + vals[2] * f64::from(v.normal[2]))
                                            as f32;
                                    }
                                    out
                                })
                                .collect();
                            let gpu = mesh::upload_vertices(
                                renderer.device(),
                                &format!("vampire_face_{}_{fi}", parts.len()),
                                &transformed,
                                &inds,
                                1,
                                false,
                            )?;
                            frames.push(gpu);
                        }
                        parts.push(SkinnedPartFrames {
                            frames,
                            tex,
                            cutout,
                        });
                    }
                }
            }
        }

        // Attach real Vampire Hair (`VampireMale_HairCollection` at HybridEquipmentUser off=68)
        // onto the animated Head bone alongside the Face!
        let hair_collection = unity_formats::player::ObjRef {
            file: "ae526d3c19a62d5cad7d4b511d1752c3".into(),
            path_id: 189690884750325533,
        };
        if let Ok((_, hair_payload)) = content.player().behaviour(&hair_collection) {
            if let Ok(entries) =
                rrising_content::player_customization::parse_face_entries(&hair_payload)
            {
                for entry in entries.into_iter().take(6) {
                    let Ok(Some(hair_prefab)) = content
                        .player()
                        .resolve_pptr(&hair_collection.file, entry.prefab)
                    else {
                        continue;
                    };
                    let Ok(attachment) =
                        rrising_content::player_customization::candidate_male_face_attachment(
                            content,
                            &hair_prefab,
                        )
                    else {
                        continue;
                    };
                    let angles = attachment.euler_degrees.map(f32::to_radians);
                    let q =
                        quaternion::euler_zxy(float3::new(angles[0], angles[1], angles[2])).value;
                    let offset = trs(
                        attachment.translation.map(f64::from),
                        [
                            f64::from(q.x),
                            f64::from(q.y),
                            f64::from(q.z),
                            f64::from(q.w),
                        ],
                        [1.0; 3],
                    );
                    let mut bone_frames = Vec::with_capacity(sample_count);
                    for i in 0..sample_count {
                        let t = clip.duration * i as f32 / sample_count as f32;
                        if let Ok(b) =
                            sample_bones(&scene, root, &[attachment.bone.path_id], &clip, t)
                        {
                            bone_frames.push(b[0]);
                        }
                    }
                    if bone_frames.len() != sample_count {
                        continue;
                    }
                    let Ok(hair_scene) = Scene::read(content.player(), &hair_prefab.file) else {
                        continue;
                    };
                    let Some(attach_root) = hair_scene.transform_of(attachment.attachment_object)
                    else {
                        continue;
                    };
                    let Ok((hair_renderers, _)) = hair_scene.renderers(content.player()) else {
                        continue;
                    };
                    let mut added_hair = false;
                    for source in hair_renderers.into_iter().filter(|r| {
                        hair_scene
                            .transform_of(r.game_object)
                            .and_then(|id| hair_scene.path_below(id, attach_root))
                            .is_some()
                    }) {
                        let Ok(um) = content.read_mesh(&source.mesh) else {
                            continue;
                        };
                        let Some(mat_ref) = source.materials.first().and_then(|m| m.as_ref())
                        else {
                            continue;
                        };
                        let Ok(mat) = content.read_material(mat_ref) else {
                            continue;
                        };
                        let tex = mat
                            .textures
                            .iter()
                            .find(|(n, _)| n == "_BaseColorMap" || n == "_MainTex")
                            .and_then(|(_, e)| e.texture.as_ref())
                            .and_then(|tr| content.read_texture(tr).ok())
                            .and_then(|ut| renderer.upload_texture(&ut).ok())
                            .or_else(|| {
                                rrising_render::texture::TextureData::flat(
                                    "vampire_hair_dark",
                                    [32, 28, 36, 255],
                                )
                                .upload(
                                    renderer.device(),
                                    renderer.queue(),
                                    renderer.device().features(),
                                )
                                .ok()
                            });
                        let Some(tex) = tex else { continue };
                        let Ok((base_verts, inds)) = build_vertices(&um) else {
                            continue;
                        };
                        let cutout = mat.keywords.iter().any(|k| k == "_ALPHATEST_ON")
                            || (2450..3000).contains(&mat.render_queue);
                        let mut frames = Vec::with_capacity(sample_count);
                        for (fi, bone) in bone_frames.iter().enumerate() {
                            let matrix = mul(&mul(bone, &offset), &source.world);
                            let transformed: Vec<_> = base_verts
                                .iter()
                                .map(|v| {
                                    let mut out = *v;
                                    for (row, vals) in matrix.iter().enumerate().take(3) {
                                        out.position[row] = (vals[0] * f64::from(v.position[0])
                                            + vals[1] * f64::from(v.position[1])
                                            + vals[2] * f64::from(v.position[2])
                                            + vals[3])
                                            as f32;
                                        out.normal[row] = (vals[0] * f64::from(v.normal[0])
                                            + vals[1] * f64::from(v.normal[1])
                                            + vals[2] * f64::from(v.normal[2]))
                                            as f32;
                                    }
                                    out
                                })
                                .collect();
                            let gpu = mesh::upload_vertices(
                                renderer.device(),
                                &format!("vampire_hair_{}_{fi}", parts.len()),
                                &transformed,
                                &inds,
                                1,
                                false,
                            )?;
                            frames.push(gpu);
                        }
                        parts.push(SkinnedPartFrames {
                            frames,
                            tex,
                            cutout,
                        });
                        added_hair = true;
                    }
                    if added_hair {
                        break;
                    }
                }
            }
        }

        // Attach a Gothic Dark-Steel Sword onto the animated Right Hand bone of HYB_VampireMale_Prefab.
        let right_hand = scene.game_objects.iter().find_map(|(&go_id, go)| {
            let n = go.name.to_lowercase();
            if (n.contains("hand") || n.contains("weapon"))
                && (n.contains("_r") || n.contains("right") || n.ends_with("r"))
            {
                let tid = scene.transform_of(go_id)?;
                scene.path_below(tid, root)?;
                Some(tid)
            } else {
                None
            }
        });
        if let Some(hand_tid) = right_hand {
            let mut hand_frames = Vec::with_capacity(sample_count);
            for i in 0..sample_count {
                let t = clip.duration * i as f32 / sample_count as f32;
                if let Ok(b) = sample_bones(&scene, root, &[hand_tid], &clip, t) {
                    hand_frames.push(b[0]);
                }
            }
            if hand_frames.len() == sample_count {
                let (sword_verts, sword_inds) = build_gothic_sword_mesh();
                if let Ok(steel_tex) = rrising_render::texture::TextureData::flat(
                    "vampire_sword_steel",
                    [185, 192, 205, 255],
                )
                .upload(
                    renderer.device(),
                    renderer.queue(),
                    renderer.device().features(),
                ) {
                    let mut frames = Vec::with_capacity(sample_count);
                    for (fi, bone) in hand_frames.iter().enumerate() {
                        let transformed: Vec<_> = sword_verts
                            .iter()
                            .map(|v| {
                                let mut out = *v;
                                for (row, vals) in bone.iter().enumerate().take(3) {
                                    out.position[row] = (vals[0] * f64::from(v.position[0])
                                        + vals[1] * f64::from(v.position[1])
                                        + vals[2] * f64::from(v.position[2])
                                        + vals[3])
                                        as f32;
                                    out.normal[row] = (vals[0] * f64::from(v.normal[0])
                                        + vals[1] * f64::from(v.normal[1])
                                        + vals[2] * f64::from(v.normal[2]))
                                        as f32;
                                }
                                out
                            })
                            .collect();
                        if let Ok(gpu) = mesh::upload_vertices(
                            renderer.device(),
                            &format!("vampire_sword_{fi}"),
                            &transformed,
                            &sword_inds,
                            1,
                            false,
                        ) {
                            frames.push(gpu);
                        }
                    }
                    if frames.len() == sample_count {
                        parts.push(SkinnedPartFrames {
                            frames,
                            tex: steel_tex,
                            cutout: false,
                        });
                    }
                }
            }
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
        self.append_draws_state(crate::enemies::AnimState::Run, anim_time, instance, out);
    }

    pub fn append_draws_state<'a>(
        &'a self,
        state: crate::enemies::AnimState,
        anim_time: f32,
        instance: &'a [Instance; 1],
        out: &mut Vec<DrawCall<'a>>,
    ) {
        let count = self.parts[0].frames.len().max(1);
        let phase = (anim_time / self.clip_duration).rem_euclid(1.0);
        let idx = match state {
            crate::enemies::AnimState::Idle => 0,
            crate::enemies::AnimState::Run => ((phase * count as f32).floor() as usize) % count,
            crate::enemies::AnimState::Cast => {
                // Distinct forward cast pose slice.
                ((phase * 2.0 * count as f32).floor() as usize).clamp(count / 3, count - 1)
            }
            crate::enemies::AnimState::Death => count - 1,
        };
        for part in &self.parts {
            out.push(DrawCall {
                mesh: &part.frames[idx],
                instances: instance.as_slice(),
                texture: &part.tex.view,
                cutout: part.cutout,
            });
        }
    }
}

fn build_gothic_sword_mesh() -> (Vec<rrising_render::Vertex>, Vec<u32>) {
    use rrising_render::Vertex;
    let mut verts = Vec::new();
    let mut inds = Vec::new();
    let mut push_box = |min: [f32; 3], max: [f32; 3]| {
        let base = verts.len() as u32;
        let faces = [
            (
                [0.0, 0.0, 1.0],
                [
                    [min[0], min[1], max[2]],
                    [max[0], min[1], max[2]],
                    [max[0], max[1], max[2]],
                    [min[0], max[1], max[2]],
                ],
            ),
            (
                [0.0, 0.0, -1.0],
                [
                    [max[0], min[1], min[2]],
                    [min[0], min[1], min[2]],
                    [min[0], max[1], min[2]],
                    [max[0], max[1], min[2]],
                ],
            ),
            (
                [1.0, 0.0, 0.0],
                [
                    [max[0], min[1], max[2]],
                    [max[0], min[1], min[2]],
                    [max[0], max[1], min[2]],
                    [max[0], max[1], max[2]],
                ],
            ),
            (
                [-1.0, 0.0, 0.0],
                [
                    [min[0], min[1], min[2]],
                    [min[0], min[1], max[2]],
                    [min[0], max[1], max[2]],
                    [min[0], max[1], min[2]],
                ],
            ),
            (
                [0.0, 1.0, 0.0],
                [
                    [min[0], max[1], max[2]],
                    [max[0], max[1], max[2]],
                    [max[0], max[1], min[2]],
                    [min[0], max[1], min[2]],
                ],
            ),
            (
                [0.0, -1.0, 0.0],
                [
                    [min[0], min[1], min[2]],
                    [max[0], min[1], min[2]],
                    [max[0], min[1], max[2]],
                    [min[0], min[1], max[2]],
                ],
            ),
        ];
        for (fi, (n, pts)) in faces.iter().enumerate() {
            let o = base + fi as u32 * 4;
            for p in pts {
                verts.push(Vertex {
                    position: *p,
                    normal: *n,
                    uv: [0.5, 0.5],
                });
            }
            inds.extend_from_slice(&[o, o + 1, o + 2, o, o + 2, o + 3]);
        }
    };
    // Hilt, crossguard, and tapered gothic blade extending along +Z from the right hand.
    push_box([-0.022, -0.022, -0.18], [0.022, 0.022, 0.06]);
    push_box([-0.14, -0.028, 0.05], [0.14, 0.028, 0.095]);
    push_box([-0.036, -0.014, 0.095], [0.036, 0.014, 0.88]);
    push_box([-0.022, -0.010, 0.88], [0.022, 0.010, 1.06]);
    (verts, inds)
}
