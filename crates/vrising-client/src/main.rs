//! `vrising-client` — 1:1 visual client & deterministic PNG/GIF capture harness
//! driven directly by `vrising-sim` and original V Rising UnityFS/DOTSBIN assets.

mod enemies;
mod hud;
mod play_window;
mod scene_loader;
mod shadow_renderer;
mod ui_canvas;
mod ui_font;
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
    scan_assets: bool,
    dump_ui: bool,
    show_menus: bool,
    show_vblood_map: bool,
    wolf_form: bool,
    sunburn_demo: bool,
    feed_demo: bool,
    main_menu: bool,
    play: bool,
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
    let mut scan_assets = false;
    let mut dump_ui = false;
    let mut show_menus = false;
    let mut show_vblood_map = false;
    let mut wolf_form = false;
    let mut sunburn_demo = false;
    let mut feed_demo = false;
    let mut main_menu = false;
    let mut play = false;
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
            "--scan-assets" => scan_assets = true,
            "--dump-ui" => dump_ui = true,
            "--show-menus" => show_menus = true,
            "--show-vblood-map" => show_vblood_map = true,
            "--wolf-form" => wolf_form = true,
            "--sunburn-demo" => sunburn_demo = true,
            "--feed-demo" => feed_demo = true,
            "--main-menu" => main_menu = true,
            "--play" => play = true,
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
        scan_assets,
        dump_ui,
        show_menus,
        show_vblood_map,
        wolf_form,
        sunburn_demo,
        feed_demo,
        main_menu,
        play,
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
    if args.play {
        return play_window::run_play_window(play_window::PlayConfig {
            data_dir: args.data_dir,
            tpk: args.tpk,
            layouts: args.layouts,
            scene: args.scene,
        });
    }
    let mut renderer = pollster::block_on(Renderer::new_offscreen(args.width, args.height))?;
    let shadow_ren =
        shadow_renderer::ShadowRenderer::new(renderer.device(), renderer.surface_format());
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
    if args.dump_ui {
        ui_canvas::dump_ui_catalog(&world.content)?;
        return Ok(());
    }
    if args.scan_assets {
        let player = world.content.player();
        let mut found_enemies = 0usize;
        let mut found_castle = 0usize;
        for f in player.files.keys() {
            if let Ok(sc) = unity_formats::scene::Scene::read(player, f) {
                for go in sc.game_objects.values() {
                    let n = &go.name;
                    if found_enemies < 15
                        && n.starts_with("HYB_")
                        && (n.contains("Wolf")
                            || n.contains("Skeleton")
                            || n.contains("Bandit")
                            || n.contains("Militia")
                            || n.contains("Bear"))
                    {
                        println!("[scan] ENEMY file={f} name={n}");
                        found_enemies += 1;
                    }
                    if found_castle < 10 && n.contains("CastleHeart") {
                        println!("[scan] CASTLE file={f} name={n}");
                        found_castle += 1;
                    }
                }
            }
            if found_enemies >= 15 && found_castle >= 10 {
                break;
            }
        }
        // Also inspect HybridEquipmentUser PPtrs on HYB_VampireMale_Prefab.
        let v_file = "ae19a255904fd765632aa97a2d7c670c";
        if let Ok(sc) = unity_formats::scene::Scene::read(player, v_file) {
            if let Some(root) = sc
                .game_objects
                .values()
                .find(|o| o.name == "HYB_VampireMale_Prefab")
            {
                for &pid in &root.components {
                    let r = unity_formats::player::ObjRef {
                        file: v_file.into(),
                        path_id: pid,
                    };
                    if player.script_class(&r).ok().flatten().as_deref()
                        == Some("ProjectM.HybridEquipmentUser")
                    {
                        if let Ok((_, payload)) = player.behaviour(&r) {
                            for off in (0..payload.len().saturating_sub(12)).step_by(4) {
                                let fid =
                                    i32::from_le_bytes(payload[off..off + 4].try_into().unwrap());
                                let ppid = i64::from_le_bytes(
                                    payload[off + 4..off + 12].try_into().unwrap(),
                                );
                                if let Ok(Some(target)) = player.resolve_pptr(
                                    v_file,
                                    unity_formats::player::PPtr {
                                        file_id: fid,
                                        path_id: ppid,
                                    },
                                ) {
                                    if let Ok((base, _)) = player.behaviour(&target) {
                                        if let Some(mname) =
                                            base.get("m_Name").and_then(|v| v.as_str())
                                        {
                                            if !mname.is_empty() {
                                                println!(
                                                    "[scan] EQUIP off={off} script={:?} name={mname} target={target:?}",
                                                    player.script_class(&target).ok().flatten()
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        return Ok(());
    }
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
        let enemy_rig_0 = enemies::EnemyRig::load_hybrid(
            &renderer,
            &world.content,
            "26bb1e5e7cea8a2979e5cf557a433ee5",
            "HYB_CreatureWolf_Cursed01",
            12,
        )
        .or_else(|_| {
            enemies::EnemyRig::load_hybrid(
                &renderer,
                &world.content,
                "0b362d5b24dcef25a1457a831816249d",
                "HYB_CreatureWolf_Mutated",
                12,
            )
        })?;
        let enemy_rig_1 = enemies::EnemyRig::load_hybrid(
            &renderer,
            &world.content,
            "14fc50d2b658363d9c30f4075bff3325",
            "HYB_CreatureGhoul_SkeletonMage",
            12,
        )
        .or_else(|_| {
            enemies::EnemyRig::load_hybrid(
                &renderer,
                &world.content,
                "314d3898aa2f18f3a36eab388cb1b33f",
                "HYB_CreatureGhoul_BanditMugger",
                12,
            )
        })?;
        println!(
            "[vrising-client] Loaded real enemy rigs: {} ({} parts), {} ({} parts)",
            enemy_rig_0.name,
            enemy_rig_0.parts.len(),
            enemy_rig_1.name,
            enemy_rig_1.parts.len()
        );
        let hud_assets = hud::HudAssets::load(&renderer, &world.content)?;
        let base_y = 20.0;
        let origin = valley_focus;
        let sim_map = world.collision.clone();

        let (orb_v, orb_i) = unit_sphere(16, 12);
        let bolt_mesh = mesh::upload_vertices(
            renderer.device(),
            "shadowbolt_orb",
            &orb_v,
            &orb_i,
            1,
            false,
        )?;
        let bolt_tex =
            rrising_render::texture::TextureData::flat("shadowbolt_core", [215, 95, 255, 255])
                .upload(
                    renderer.device(),
                    renderer.queue(),
                    renderer.device().features(),
                )?;
        let trail_tex =
            rrising_render::texture::TextureData::flat("shadowbolt_trail", [135, 35, 210, 255])
                .upload(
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
                        [0.32, 0.0, 0.0, 0.0],
                        [0.0, 0.32, 0.0, 0.0],
                        [0.0, 0.0, 0.32, 0.0],
                        [b.position[0], b.position[1], b.position[2], 1.0],
                    ],
                })
                .collect();
            let mut trail_insts: Vec<Instance> = Vec::new();
            for b in bolts.iter().filter(|b| b.alive) {
                let sp = (b.velocity_xz[0].hypot(b.velocity_xz[1])).max(1e-4);
                let bx = -b.velocity_xz[0] / sp;
                let bz = -b.velocity_xz[1] / sp;
                for k in 1..=3 {
                    let s = 0.24 - k as f32 * 0.045;
                    let d = k as f32 * 0.32;
                    trail_insts.push(Instance {
                        model: [
                            [s, 0.0, 0.0, 0.0],
                            [0.0, s, 0.0, 0.0],
                            [0.0, 0.0, s, 0.0],
                            [
                                b.position[0] + bx * d,
                                b.position[1],
                                b.position[2] + bz * d,
                                1.0,
                            ],
                        ],
                    });
                }
            }

            // Real terrain + Complete Vampire (or Wolf Form!) + REAL Wolf & Skeleton Mage rigs + 3D Castle Heart Altar!
            let terrain_draws = world.draw_calls(&neutral);
            let mut frame_draws = world.draw_calls(&neutral);
            let player_state = if last_cast_frame.is_some_and(|cf| i.saturating_sub(cf) < 5) {
                enemies::AnimState::Cast
            } else if i % 10 < 2 {
                enemies::AnimState::Idle
            } else {
                enemies::AnimState::Run
            };
            if args.wolf_form {
                enemy_rig_0.append_draws_state(
                    player_state,
                    anim_t * 1.45,
                    &p_inst,
                    &mut frame_draws,
                );
            } else {
                rig.append_draws_state(player_state, anim_t, &p_inst, &mut frame_draws);
            }
            let e0_state = if agents[0].health.is_dead {
                enemies::AnimState::Death
            } else {
                enemies::AnimState::Run
            };
            let e1_state = if agents[1].health.is_dead {
                enemies::AnimState::Death
            } else {
                enemies::AnimState::Run
            };
            enemy_rig_0.append_draws_state(
                e0_state,
                anim_t * 0.85,
                &enemy_insts[0],
                &mut frame_draws,
            );
            enemy_rig_1.append_draws_state(
                e1_state,
                anim_t * 0.70,
                &enemy_insts[1],
                &mut frame_draws,
            );

            // Placed 3D Castle Heart Altar glowing with crimson Blood Essence on the valley floor.
            let heart_pos = [origin[0] - 4.2, base_y + 1.05, origin[2] - 2.6];
            let heart_pulse = 0.42 + (anim_t * 3.2).sin() * 0.05;
            let heart_pedestal = [Instance {
                model: [
                    [0.75, 0.0, 0.0, 0.0],
                    [0.0, 0.45, 0.0, 0.0],
                    [0.0, 0.0, 0.75, 0.0],
                    [heart_pos[0], base_y + 0.35, heart_pos[2], 1.0],
                ],
            }];
            let heart_orb_inst = [Instance {
                model: [
                    [heart_pulse, 0.0, 0.0, 0.0],
                    [0.0, heart_pulse * 1.25, 0.0, 0.0],
                    [0.0, 0.0, heart_pulse, 0.0],
                    [heart_pos[0], heart_pos[1], heart_pos[2], 1.0],
                ],
            }];
            frame_draws.push(rrising_render::DrawCall {
                mesh: &bolt_mesh,
                instances: &heart_pedestal,
                texture: &neutral,
                cutout: false,
            });

            // Ground decals: crimson Cast Ring beneath Vampire + Blood Splatter beneath wounded enemies.
            let mut ground_decals = Vec::new();
            if player_state == enemies::AnimState::Cast || args.feed_demo {
                ground_decals.push(Instance {
                    model: [
                        [1.25, 0.0, 0.0, 0.0],
                        [0.0, 0.03, 0.0, 0.0],
                        [0.0, 0.0, 1.25, 0.0],
                        [player.position[0], base_y + 0.08, player.position[2], 1.0],
                    ],
                });
            }
            for a in &agents {
                if a.health.value < a.health.max_health {
                    ground_decals.push(Instance {
                        model: [
                            [1.05, 0.0, 0.0, 0.0],
                            [0.0, 0.02, 0.0, 0.0],
                            [0.0, 0.0, 1.05, 0.0],
                            [a.body.position[0], base_y + 0.06, a.body.position[2], 1.0],
                        ],
                    });
                }
            }

            // Blood Feed [F] crimson energy tether stream from wounded Wolf to Vampire!
            let mut feed_tether_insts = Vec::new();
            if args.feed_demo {
                agents[0].health.value = 60.0; // Wounded <30% HP -> triggers [F] FEED prompt!
                for k in 0..9 {
                    let frac = (k as f32 + (anim_t * 2.5).fract()) / 9.0;
                    let tx = agents[0].body.position[0]
                        + (player.position[0] - agents[0].body.position[0]) * frac;
                    let tz = agents[0].body.position[2]
                        + (player.position[2] - agents[0].body.position[2]) * frac;
                    let arc_y = base_y + 1.15 + (frac * std::f32::consts::PI).sin() * 0.65;
                    let sz = 0.16 + (frac * std::f32::consts::PI).sin() * 0.10;
                    feed_tether_insts.push(Instance {
                        model: [
                            [sz, 0.0, 0.0, 0.0],
                            [0.0, sz, 0.0, 0.0],
                            [0.0, 0.0, sz, 0.0],
                            [tx, arc_y, tz, 1.0],
                        ],
                    });
                }
            }

            // Sunburn scorching golden aura around Vampire when burning in direct daytime sun!
            let mut sunburn_vfx_insts = Vec::new();
            let sun_exposure_val = if args.sunburn_demo {
                if i < 16 {
                    ((i as f32 + 4.0) / 14.0).min(1.0)
                } else {
                    (1.0 - (i - 16) as f32 / 10.0).max(0.0)
                }
            } else {
                0.0
            };
            let sun_burning_now = args.sunburn_demo && sun_exposure_val >= 0.72;
            if sun_burning_now {
                let s = 0.68 + (anim_t * 9.0).sin() * 0.10;
                sunburn_vfx_insts.push(Instance {
                    model: [
                        [s, 0.0, 0.0, 0.0],
                        [0.0, s * 1.6, 0.0, 0.0],
                        [0.0, 0.0, s, 0.0],
                        [player.position[0], base_y + 1.1, player.position[2], 1.0],
                    ],
                });
            }

            let mut vfx_draws = Vec::new();
            vfx_draws.push(rrising_render::DrawCall {
                mesh: &bolt_mesh,
                instances: &heart_orb_inst,
                texture: &trail_tex.view,
                cutout: false,
            });
            if !ground_decals.is_empty() {
                vfx_draws.push(rrising_render::DrawCall {
                    mesh: &bolt_mesh,
                    instances: &ground_decals,
                    texture: &trail_tex.view,
                    cutout: false,
                });
            }
            if !feed_tether_insts.is_empty() {
                vfx_draws.push(rrising_render::DrawCall {
                    mesh: &bolt_mesh,
                    instances: &feed_tether_insts,
                    texture: &trail_tex.view,
                    cutout: false,
                });
            }
            if !sunburn_vfx_insts.is_empty() {
                vfx_draws.push(rrising_render::DrawCall {
                    mesh: &bolt_mesh,
                    instances: &sunburn_vfx_insts,
                    texture: &bolt_tex.view,
                    cutout: false,
                });
            }
            if !trail_insts.is_empty() {
                vfx_draws.push(rrising_render::DrawCall {
                    mesh: &bolt_mesh,
                    instances: &trail_insts,
                    texture: &trail_tex.view,
                    cutout: false,
                });
            }
            if !bolt_insts.is_empty() {
                vfx_draws.push(rrising_render::DrawCall {
                    mesh: &bolt_mesh,
                    instances: &bolt_insts,
                    texture: &bolt_tex.view,
                    cutout: false,
                });
            }

            let focus = [origin[0] + 0.4, base_y + 1.0, origin[2]];
            // Yaw -2.68 frames the entire Silverlight Valley & surrounding cliffs with 0% edge void.
            let uniforms = build_uniforms(focus, 14.8, -2.68, 0.66, aspect, &cycle);
            let light_vp = shadow_renderer::build_light_view_proj(focus, uniforms.light_dir, 24.0);
            let is_day = cycle.time_of_day() == vrising_sim::world_time::TimeOfDay::Day;
            let fog_color = if is_day {
                [0.12, 0.15, 0.19, 0.012]
            } else {
                [0.04, 0.06, 0.11, 0.018]
            };
            let mut point_light_pos = [[0.0f32; 4]; 4];
            let mut point_light_color = [[0.0f32; 4]; 4];
            // Light 0: Active Shadowbolt crimson-violet spell glow.
            if let Some(b) = bolts.iter().find(|b| b.alive) {
                point_light_pos[0] = [b.position[0], b.position[1] + 0.35, b.position[2], 8.0];
                point_light_color[0] = [0.96, 0.24, 0.94, 2.4];
            }
            // Light 1: Pulsing crimson Castle Heart Altar aura.
            point_light_pos[1] = [heart_pos[0], heart_pos[1] + 0.3, heart_pos[2], 7.5];
            point_light_color[1] = [0.95, 0.14, 0.18, 1.8 + (anim_t * 3.2).sin() * 0.4];
            // Light 2: Golden solar scorch light during Sunburn OR crimson Blood Feed light.
            if sun_burning_now {
                point_light_pos[2] = [player.position[0], base_y + 1.4, player.position[2], 9.0];
                point_light_color[2] = [1.0, 0.72, 0.18, 2.8];
            } else if args.feed_demo {
                point_light_pos[2] = [
                    0.5 * (player.position[0] + agents[0].body.position[0]),
                    base_y + 1.4,
                    0.5 * (player.position[2] + agents[0].body.position[2]),
                    8.5,
                ];
                point_light_color[2] = [1.0, 0.10, 0.16, 2.6];
            }

            let s_frame = shadow_renderer::ShadowFrameUniforms {
                view_proj: uniforms.view_proj,
                light_view_proj: light_vp,
                camera_pos: [
                    uniforms.camera_pos[0],
                    uniforms.camera_pos[1],
                    uniforms.camera_pos[2],
                    anim_t,
                ],
                light_dir: uniforms.light_dir,
                ambient: uniforms.ambient,
                fog_color,
                point_light_pos,
                point_light_color,
            };
            // Render live 256×256 top-down orthographic minimap of the actual 3D terrain!
            let minimap_view = shadow_ren.render_minimap_topdown(
                renderer.device(),
                renderer.queue(),
                player.position,
                22.0,
                uniforms.light_dir,
                uniforms.ambient,
                &terrain_draws,
            );

            // Project living enemies into 2D screen-space for 1:1 V Rising Nameplates & Minimap blips!
            let enemy_meta = [
                ("CURSED WOLF", 32u32, 68u32, true),
                ("SKELETON MAGE", 36u32, 84u32, false),
            ];
            let enemies: Vec<hud::EnemyNameplate> = agents
                .iter()
                .enumerate()
                .filter(|(_, a)| !a.health.is_dead)
                .filter_map(|(idx, a)| {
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
                    let (ename, lv, bq, is_beast) = enemy_meta[idx % enemy_meta.len()];
                    Some(hud::EnemyNameplate {
                        screen_x: sx,
                        screen_y: sy,
                        hp_frac: a.health.value / a.health.max_health.max(1.0),
                        name: ename.to_owned(),
                        level: lv,
                        blood_quality: bq,
                        is_beast,
                        rel_xz: [
                            a.body.position[0] - player.position[0],
                            a.body.position[2] - player.position[2],
                        ],
                    })
                })
                .collect();

            let mut cooldowns = [0.0f32; 8];
            let mut cooldown_secs = [0.0f32; 8];
            let mut cast_progress = 0.0f32;
            let mut cast_label = String::new();
            if let Some(cf) = last_cast_frame {
                let df = i.saturating_sub(cf);
                if df < 4 {
                    cast_progress = (df as f32 + 1.0) / 4.0;
                    cast_label = format!("SHADOWBOLT {:.1}S", (4 - df) as f32 * 0.15);
                }
                let elapsed = df as f32 / 14.0;
                cooldowns[2] = (1.0 - elapsed).clamp(0.0, 1.0);
                cooldown_secs[2] = (cooldowns[2] * 3.5).max(0.0);
            }
            let day_progress = cycle.time_since_midnight() / cycle.day_duration_in_seconds;
            let hrs = (day_progress * 24.0).floor() as u32 % 24;
            let mins = ((day_progress * 24.0 * 60.0).floor() as u32) % 60;
            let time_label = format!(
                "{hrs:02}:{mins:02} {}",
                if is_day { "DAY" } else { "NIGHT" }
            );
            let blood_frac = (0.88 - i as f32 * 0.004).clamp(0.35, 0.95);
            // Floating 1:1 combat damage numbers rising above struck enemies.
            let mut floating_damage = Vec::new();
            for (idx, a) in agents.iter().enumerate() {
                if a.health.value < a.health.max_health {
                    let dmg_pos = [
                        a.body.position[0],
                        a.body.position[1] + 2.85 + ((i % 8) as f32 * 0.12),
                        a.body.position[2],
                    ];
                    if let Some((sx, sy)) = hud::project_world_to_screen(
                        &uniforms.view_proj,
                        dmg_pos,
                        args.width,
                        args.height,
                    ) {
                        floating_damage.push(hud::FloatingDamage {
                            screen_x: sx,
                            screen_y: sy,
                            text: if idx == 1 {
                                "-120 CRIT!".into()
                            } else {
                                "-120".into()
                            },
                            alpha: 0.96,
                            is_crit: idx == 1,
                        });
                    }
                }
            }
            let hud_state = hud::HudFrameState {
                width: args.width,
                height: args.height,
                player_hp: if sun_burning_now { 246.0 } else { 328.0 },
                player_max_hp: 350.0,
                blood_frac: if args.feed_demo { 0.98 } else { blood_frac },
                blood_quality: if args.feed_demo { 68 } else { 92 },
                blood_is_beast: args.feed_demo,
                sun_exposure: sun_exposure_val,
                sun_burning: sun_burning_now,
                show_main_menu: args.main_menu,
                is_day,
                day_progress,
                time_label,
                cooldowns,
                cooldown_secs,
                cast_progress,
                cast_label,
                enemies,
                floating_damage,
                show_inventory: args.show_menus,
                show_castle: args.show_menus,
                show_spellbook: args.show_menus,
                show_vblood: args.show_vblood_map,
                show_world_map: args.show_vblood_map,
                wolf_form: args.wolf_form,
                castle_status: "CLAIMABLE (LVL 2)".into(),
                castle_essence: 250,
                gear_level: 34,
                phys_power: 28.5,
                spell_power: 36.0,
                cursor_pos: None,
                has_minimap_tex: true,
            };
            let built_hud = hud_assets.build(&hud_state);
            let ui_layers = built_hud.layers_with_minimap(&hud_assets, Some(&minimap_view));

            let (w, h, rgba) = shadow_ren.render_offscreen_ui(
                renderer.device(),
                renderer.queue(),
                args.width,
                args.height,
                &s_frame,
                &frame_draws,
                &vfx_draws,
                &ui_layers,
            )?;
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

fn unit_sphere(slices: u32, stacks: u32) -> (Vec<Vertex>, Vec<u32>) {
    let mut verts = Vec::new();
    let mut inds = Vec::new();
    for st in 0..=stacks {
        let v = st as f32 / stacks as f32;
        let phi = v * std::f32::consts::PI;
        let (sp, cp) = phi.sin_cos();
        for sl in 0..=slices {
            let u = sl as f32 / slices as f32;
            let theta = u * std::f32::consts::TAU;
            let (st_h, ct_h) = theta.sin_cos();
            let nx = sp * ct_h;
            let ny = cp;
            let nz = sp * st_h;
            verts.push(Vertex {
                position: [nx, ny, nz],
                normal: [nx, ny, nz],
                uv: [u, v],
            });
        }
    }
    let stride = slices + 1;
    for st in 0..stacks {
        for sl in 0..slices {
            let a = st * stride + sl;
            let b = a + stride;
            inds.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    (verts, inds)
}
