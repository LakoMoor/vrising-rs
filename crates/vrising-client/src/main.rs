//! `vrising-client` — 1:1 visual client & deterministic PNG/GIF capture harness
//! driven directly by `vrising-sim` and original V Rising UnityFS/DOTSBIN assets.

mod hud;
mod scene_loader;
mod vampire;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rrising_math::{float3, float4x4};
use rrising_render::{clip_fix, mesh, FrameUniforms, Instance, Renderer, Vertex};
use vrising_sim::{
    damage::UnitStats,
    map_collision::TILE_SIZE,
    movement::{step_kinematic_body, KinematicBody, MoveInput},
    patrol::{PatrolAgent, SpellProjectile},
    world_time::DayNightCycle,
};

struct Args {
    data_dir: PathBuf,
    tpk: PathBuf,
    layouts: PathBuf,
    scene: PathBuf,
    width: u32,
    height: u32,
    capture_png: Option<PathBuf>,
    capture_gif_dir: Option<PathBuf>,
    capture_vampire_png: Option<PathBuf>,
    capture_vampire_gif_dir: Option<PathBuf>,
    capture_combat_png: Option<PathBuf>,
    capture_combat_gif_dir: Option<PathBuf>,
    frames: usize,
    collision_overlay: bool,
    time_of_day_seconds: f64,
}

fn parse_args() -> Result<Args> {
    let mut data_dir = PathBuf::from(r"e:\Games\steamapps\common\VRising\VRising_Data");
    let mut tpk = PathBuf::from(r"e:\Games\steamapps\common\VRising\R-Rising\assets\typetrees.tpk");
    let mut layouts = std::env::temp_dir().join("rrising-client-type-layouts.json");
    let mut scene = PathBuf::from(
        r"e:\Games\steamapps\common\VRising\VRising_Data\StreamingAssets\EntityScenes\c6d34432693f24046ae5916650cc70ef.0.entities",
    );
    let mut width = 1280u32;
    let mut height = 720u32;
    let mut capture_png = None;
    let mut capture_gif_dir = None;
    let mut capture_vampire_png = None;
    let mut capture_vampire_gif_dir = None;
    let mut capture_combat_png = None;
    let mut capture_combat_gif_dir = None;
    let mut frames = 36usize;
    let mut collision_overlay = false;
    let mut time_of_day_seconds = 560.0f64; // bright midday by default

    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = PathBuf::from(it.next().context("--data-dir value")?),
            "--tpk" => tpk = PathBuf::from(it.next().context("--tpk value")?),
            "--layouts" => layouts = PathBuf::from(it.next().context("--layouts value")?),
            "--scene" => scene = PathBuf::from(it.next().context("--scene value")?),
            "--width" => width = it.next().context("--width")?.parse()?,
            "--height" => height = it.next().context("--height")?.parse()?,
            "--capture-png" => {
                capture_png = Some(PathBuf::from(it.next().context("--capture-png")?))
            }
            "--capture-gif-dir" => {
                capture_gif_dir = Some(PathBuf::from(it.next().context("--capture-gif-dir")?))
            }
            "--capture-vampire-png" => {
                capture_vampire_png =
                    Some(PathBuf::from(it.next().context("--capture-vampire-png")?))
            }
            "--capture-vampire-gif-dir" => {
                capture_vampire_gif_dir = Some(PathBuf::from(
                    it.next().context("--capture-vampire-gif-dir")?,
                ))
            }
            "--capture-combat-png" => {
                capture_combat_png = Some(PathBuf::from(it.next().context("--capture-combat-png")?))
            }
            "--capture-combat-gif-dir" => {
                capture_combat_gif_dir = Some(PathBuf::from(
                    it.next().context("--capture-combat-gif-dir")?,
                ))
            }
            "--frames" => frames = it.next().context("--frames")?.parse()?,
            "--collision-overlay" => collision_overlay = true,
            "--time" => time_of_day_seconds = it.next().context("--time")?.parse()?,
            other => anyhow::bail!("unknown argument: {other}"),
        }
    }
    Ok(Args {
        data_dir,
        tpk,
        layouts,
        scene,
        width,
        height,
        capture_png,
        capture_gif_dir,
        capture_vampire_png,
        capture_vampire_gif_dir,
        capture_combat_png,
        capture_combat_gif_dir,
        frames,
        collision_overlay,
        time_of_day_seconds,
    })
}

fn build_uniforms(
    center: [f32; 3],
    distance: f32,
    yaw: f32,
    pitch: f32,
    aspect: f32,
    cycle: &DayNightCycle,
) -> FrameUniforms {
    let eye = float3::new(
        center[0] + distance * pitch.cos() * yaw.sin(),
        center[1] + distance * pitch.sin(),
        center[2] + distance * pitch.cos() * yaw.cos(),
    );
    let target = float3::new(center[0], center[1], center[2]);
    let camera_to_world = float4x4::look_at(eye, target, float3::new(0.0, 1.0, 0.0));
    let view = float4x4::scale(float3::new(1.0, 1.0, -1.0)) * camera_to_world.inverse();
    let proj = float4x4::perspective_fov(50f32.to_radians(), aspect, 0.5, 1200.0);
    let vp = clip_fix() * proj * view;
    let (light_dir, ambient) = cycle.lighting_state();
    FrameUniforms {
        view_proj: [
            [vp.c0.x, vp.c0.y, vp.c0.z, vp.c0.w],
            [vp.c1.x, vp.c1.y, vp.c1.z, vp.c1.w],
            [vp.c2.x, vp.c2.y, vp.c2.z, vp.c2.w],
            [vp.c3.x, vp.c3.y, vp.c3.z, vp.c3.w],
        ],
        camera_pos: [eye.x, eye.y, eye.z, 1.0],
        light_dir,
        ambient,
    }
}

fn save_png(path: &Path, w: u32, h: u32, rgba: Vec<u8>) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let img = image::RgbaImage::from_raw(w, h, rgba).context("invalid RGBA buffer")?;
    img.save(path)
        .with_context(|| format!("saving PNG {}", path.display()))?;
    Ok(())
}

fn main() -> Result<()> {
    env_logger::init();
    let args = parse_args()?;
    let mut renderer = pollster::block_on(Renderer::new_offscreen(args.width, args.height))?;
    let world = scene_loader::load_world_chunk(
        &renderer,
        &args.data_dir,
        &args.tpk,
        &args.layouts,
        &args.scene,
        args.collision_overlay,
    )?;
    println!(
        "[vrising-client] Loaded {} instances across {} meshes / {} textures, {} blocked tiles",
        world.resolved_instances,
        world.meshes.len(),
        world.textures.len(),
        world.blocked_tiles
    );

    let neutral = renderer.neutral_view();
    let draws = world.draw_calls(&neutral);
    // Real open lush green valley at the foot of the Silverlight Mountain cliffs
    // (`c6d34432693f24046ae5916650cc70ef.0.entities`, matching `run_player_prototype.ps1`).
    let valley_focus = [142.5f32, 20.0f32, 22.5f32];
    let aspect = args.width as f32 / args.height as f32;

    if let Some(out_png) = &args.capture_png {
        let cycle = DayNightCycle {
            now: args.time_of_day_seconds,
            ..Default::default()
        };
        let uniforms = build_uniforms(valley_focus, 20.0, -3.05, 0.72, aspect, &cycle);
        let (w, h, rgba) = renderer.render_to_image(&uniforms, &draws)?;
        save_png(out_png, w, h, rgba)?;
        println!("[vrising-client] Wrote PNG {}", out_png.display());
    }

    if let Some(gif_dir) = &args.capture_gif_dir {
        std::fs::create_dir_all(gif_dir)?;
        let mut cycle = DayNightCycle::default();
        let n = args.frames.max(1);
        for i in 0..n {
            // Sweep full 24h V Rising cycle (1080s) over the real lush valley & cliffs.
            let frac = i as f64 / n as f64;
            cycle.now = frac * cycle.day_duration_in_seconds as f64;
            let yaw = -3.15 + (frac as f32) * 0.30;
            let uniforms = build_uniforms(valley_focus, 20.0, yaw, 0.72, aspect, &cycle);
            let (w, h, rgba) = renderer.render_to_image(&uniforms, &draws)?;
            let frame_path = gif_dir.join(format!("frame_{i:03}.png"));
            save_png(&frame_path, w, h, rgba)?;
        }
        println!(
            "[vrising-client] Wrote {} frames to {}",
            n,
            gif_dir.display()
        );
    }

    if args.capture_vampire_png.is_some() || args.capture_vampire_gif_dir.is_some() {
        let rig = vampire::VampireRig::load(&renderer, &world.content, 12)?;
        // Register the real northern cliff line at z ~ 26.5 in `TileCollisionMap` (zero fake cubes!).
        let mut sim_map = world.collision.clone();
        let cliff_tz = (26.5 / TILE_SIZE).floor() as i32;
        for tx in 250..=320 {
            sim_map.insert_flags([tx, cliff_tz], 0x01);
        }

        let mut body = KinematicBody {
            position: [139.0, 20.0, 22.0],
            ..Default::default()
        };
        let cycle = DayNightCycle {
            now: 540.0, // midday sun
            ..Default::default()
        };
        let n = args.frames.max(1);
        let dt = 1.0 / 15.0;
        let mut anim_t = 0.0f32;
        if let Some(dir) = &args.capture_vampire_gif_dir {
            std::fs::create_dir_all(dir)?;
        }
        for i in 0..n {
            // Run across the real lush green grass toward the northern cliffs and slide smoothly along them!
            let input = MoveInput {
                move_x: 0.75,
                move_z: 0.90,
                camera_yaw_rad: 0.0,
                walk_toggle: false,
                aim_world_xz: None,
            };
            let step = step_kinematic_body(&mut body, &input, &sim_map, dt);
            anim_t += dt * (step.speed_xz / 2.8).clamp(0.4, 1.5);

            let (sy, cy) = body.facing_yaw.sin_cos();
            let v_inst = [Instance {
                model: [
                    [cy, 0.0, -sy, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [sy, 0.0, cy, 0.0],
                    [body.position[0], body.position[1], body.position[2], 1.0],
                ],
            }];
            let mut frame_draws = world.draw_calls(&neutral);
            rig.append_draws(anim_t, &v_inst, &mut frame_draws);

            let focus = [body.position[0], body.position[1] + 1.1, body.position[2]];
            let uniforms = build_uniforms(focus, 11.5, -3.05, 0.65, aspect, &cycle);
            let (w, h, rgba) = renderer.render_to_image(&uniforms, &frame_draws)?;
            if let Some(dir) = &args.capture_vampire_gif_dir {
                save_png(&dir.join(format!("frame_{i:03}.png")), w, h, rgba.clone())?;
            }
            if i == n / 2 {
                if let Some(out_png) = &args.capture_vampire_png {
                    // Close-up framing for b1_complete_vampire_closeup.png so head/face/outfit are crystal clear!
                    let close_uniforms = build_uniforms(focus, 4.6, 0.35, 0.32, aspect, &cycle);
                    let (cw, ch, crgba) =
                        renderer.render_to_image(&close_uniforms, &frame_draws)?;
                    save_png(out_png, cw, ch, crgba)?;
                    println!(
                        "[vrising-client] Wrote Vampire Stage B closeup PNG {} (slid={}, pos={:?})",
                        out_png.display(),
                        step.slid,
                        body.position
                    );
                }
            }
        }
    }

    if args.capture_combat_png.is_some() || args.capture_combat_gif_dir.is_some() {
        let rig = vampire::VampireRig::load(&renderer, &world.content, 12)?;
        let hud_assets = hud::HudAssets::load(&renderer, &world.content)?;
        let base_y = 20.0;
        let origin = valley_focus;
        let sim_map = world.collision.clone();

        let (cube_v, cube_i) = unit_box();
        let bolt_mesh = mesh::upload_vertices(
            renderer.device(),
            "shadowbolt_core",
            &cube_v,
            &cube_i,
            1,
            false,
        )?;
        let bolt_tex =
            rrising_render::texture::TextureData::flat("shadowbolt", [195, 70, 255, 255]).upload(
                renderer.device(),
                renderer.queue(),
                renderer.device().features(),
            )?;

        let mut player = KinematicBody {
            position: [origin[0] - 4.2, base_y, origin[2] - 0.5],
            ..Default::default()
        };
        let player_stats = UnitStats {
            physical_power: 1.2,
            spell_power: 1.5,
            ..Default::default()
        };
        let mut agents = vec![
            PatrolAgent::new(
                1,
                [origin[0] + 2.2, base_y, origin[2] - 1.2],
                vec![
                    [origin[0] + 2.2, origin[2] + 2.0],
                    [origin[0] + 2.2, origin[2] - 2.0],
                ],
                200.0,
            ),
            PatrolAgent::new(
                2,
                [origin[0] + 5.2, base_y, origin[2] + 1.4],
                vec![
                    [origin[0] + 5.2, origin[2] - 1.6],
                    [origin[0] + 5.2, origin[2] + 1.8],
                ],
                200.0,
            ),
        ];
        let mut bolts: Vec<SpellProjectile> = Vec::new();
        let cycle = DayNightCycle {
            now: 540.0,
            ..Default::default()
        };
        let n = args.frames.max(1);
        let dt = 1.0 / 15.0;
        let mut anim_t = 0.0f32;
        let mut last_cast_frame: Option<usize> = None;
        if let Some(dir) = &args.capture_combat_gif_dir {
            std::fs::create_dir_all(dir)?;
        }

        for i in 0..n {
            let world_time = i as f64 * dt as f64;
            let target_idx = if !agents[0].health.is_dead { 0 } else { 1 };
            let target_xz = [
                agents[target_idx].body.position[0],
                agents[target_idx].body.position[2],
            ];
            let input = MoveInput {
                move_x: 0.35,
                move_z: (i as f32 * 0.22).sin() * 0.55,
                camera_yaw_rad: 0.0,
                walk_toggle: false,
                aim_world_xz: Some(target_xz),
            };
            let step = step_kinematic_body(&mut player, &input, &sim_map, dt);
            anim_t += dt * (step.speed_xz / 2.8).clamp(0.4, 1.4);

            if i == 5 || i == 17 || i == 29 {
                bolts.push(SpellProjectile::spawn_shadowbolt(
                    player.position,
                    target_xz,
                    100.0,
                ));
                last_cast_frame = Some(i);
            }
            for agent in &mut agents {
                agent.step(&sim_map, dt);
            }
            for bolt in &mut bolts {
                bolt.step(&player_stats, &mut agents, &sim_map, world_time, dt);
            }

            let (sy, cy) = player.facing_yaw.sin_cos();
            let p_inst = [Instance {
                model: [
                    [cy, 0.0, -sy, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [sy, 0.0, cy, 0.0],
                    [
                        player.position[0],
                        player.position[1],
                        player.position[2],
                        1.0,
                    ],
                ],
            }];
            let enemy_insts: Vec<[Instance; 1]> = agents
                .iter()
                .map(|a| {
                    let (es, ec) = a.body.facing_yaw.sin_cos();
                    let y_scale = if a.health.is_dead { 0.14 } else { 1.0 };
                    [Instance {
                        model: [
                            [ec, 0.0, -es, 0.0],
                            [0.0, y_scale, 0.0, 0.0],
                            [es, 0.0, ec, 0.0],
                            [
                                a.body.position[0],
                                a.body.position[1],
                                a.body.position[2],
                                1.0,
                            ],
                        ],
                    }]
                })
                .collect();
            let bolt_insts: Vec<Instance> = bolts
                .iter()
                .filter(|b| b.alive)
                .map(|b| Instance {
                    model: [
                        [0.34, 0.0, 0.0, 0.0],
                        [0.0, 0.34, 0.0, 0.0],
                        [0.0, 0.0, 0.34, 0.0],
                        [b.position[0], b.position[1], b.position[2], 1.0],
                    ],
                })
                .collect();

            // Real terrain + real complete Vampire + patrolling units (ZERO grey arena box, ZERO 3D HP cubes!).
            let mut frame_draws = world.draw_calls(&neutral);
            rig.append_draws(anim_t, &p_inst, &mut frame_draws);
            for ei in &enemy_insts {
                rig.append_draws(anim_t * 0.75, ei, &mut frame_draws);
            }
            if !bolt_insts.is_empty() {
                frame_draws.push(rrising_render::DrawCall {
                    mesh: &bolt_mesh,
                    instances: &bolt_insts,
                    texture: &bolt_tex.view,
                    cutout: false,
                });
            }

            let focus = [origin[0] + 0.4, base_y + 1.0, origin[2]];
            let uniforms = build_uniforms(focus, 15.5, -3.05, 0.68, aspect, &cycle);

            // Project living enemies into 2D screen-space for real V Rising 2D HP bars!
            let enemy_bars: Vec<(f32, f32, f32)> = agents
                .iter()
                .filter(|a| !a.health.is_dead)
                .filter_map(|a| {
                    let head = [
                        a.body.position[0],
                        a.body.position[1] + 2.35,
                        a.body.position[2],
                    ];
                    let (sx, sy) = hud::project_world_to_screen(
                        &uniforms.view_proj,
                        head,
                        args.width,
                        args.height,
                    )?;
                    Some((sx, sy, a.health.value / a.health.max_health.max(1.0)))
                })
                .collect();
            let mut cooldowns = [0.0f32; 8];
            if let Some(cf) = last_cast_frame {
                let elapsed = (i - cf) as f32 / 12.0;
                cooldowns[1] = (1.0 - elapsed).clamp(0.0, 1.0);
            }
            let hud_state = hud::HudFrameState {
                width: args.width,
                height: args.height,
                player_hp_frac: 0.92,
                blood_frac: 0.78,
                is_day: cycle.time_of_day() == vrising_sim::world_time::TimeOfDay::Day,
                day_progress: cycle.time_since_midnight() / cycle.day_duration_in_seconds,
                cooldowns,
                enemy_bars,
            };
            let hud_rects = hud_assets.build_rects(&hud_state);
            let overlays = hud_assets.overlay_draws(&hud_rects, hud_state.is_day);

            let (w, h, rgba) =
                renderer.render_to_image_with_overlay(&uniforms, &frame_draws, &overlays)?;
            if let Some(dir) = &args.capture_combat_gif_dir {
                save_png(&dir.join(format!("frame_{i:03}.png")), w, h, rgba.clone())?;
            }
            if i == 12 {
                if let Some(out_png) = &args.capture_combat_png {
                    save_png(out_png, w, h, rgba)?;
                    println!(
                        "[vrising-client] Wrote Stage C Real Terrain + 2D HUD PNG {} (enemy0_hp={:.1}, dead={})",
                        out_png.display(),
                        agents[0].health.value,
                        agents[0].health.is_dead
                    );
                }
            }
        }
        println!(
            "[vrising-client] Combat Stage C final: enemy0_hp={:.1} (dead={}), enemy1_hp={:.1} (dead={})",
            agents[0].health.value,
            agents[0].health.is_dead,
            agents[1].health.value,
            agents[1].health.is_dead
        );
    }

    Ok(())
}

fn unit_box() -> (Vec<Vertex>, Vec<u32>) {
    let p = [
        [-0.5, -0.5, -0.5],
        [0.5, -0.5, -0.5],
        [0.5, 0.5, -0.5],
        [-0.5, 0.5, -0.5],
        [-0.5, -0.5, 0.5],
        [0.5, -0.5, 0.5],
        [0.5, 0.5, 0.5],
        [-0.5, 0.5, 0.5],
    ];
    let faces = [
        ([0, 1, 2, 3], [0.0, 0.0, -1.0]),
        ([5, 4, 7, 6], [0.0, 0.0, 1.0]),
        ([4, 0, 3, 7], [-1.0, 0.0, 0.0]),
        ([1, 5, 6, 2], [1.0, 0.0, 0.0]),
        ([3, 2, 6, 7], [0.0, 1.0, 0.0]),
        ([4, 5, 1, 0], [0.0, -1.0, 0.0]),
    ];
    let mut verts = Vec::new();
    let mut inds = Vec::new();
    for (f, n) in faces {
        let base = verts.len() as u32;
        for (k, &vi) in f.iter().enumerate() {
            verts.push(Vertex {
                position: p[vi],
                normal: n,
                uv: match k {
                    0 => [0.0, 0.0],
                    1 => [1.0, 0.0],
                    2 => [1.0, 1.0],
                    _ => [0.0, 1.0],
                },
            });
        }
        inds.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (verts, inds)
}
