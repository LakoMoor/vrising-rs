//! Interactive 60 FPS playable window (`vrising-client --play`) using `winit 0.30` + `wgpu 30`
//! wired directly onto `vrising-sim` (`DayNightCycle`, `movement`, `patrol`, `damage`, `castle`).

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use rrising_math::{float3, float4x4};
use rrising_render::{clip_fix, mesh, FrameUniforms, Instance, Renderer, Vertex};
use vrising_sim::{
    castle::{can_claim, CastleHeartState, CastleRaidSettings},
    damage::UnitStats,
    movement::{step_kinematic_body, KinematicBody, MoveInput},
    patrol::{PatrolAgent, SpellProjectile},
    world_time::{DayNightCycle, TimeOfDay},
};
use winit::{
    application::ApplicationHandler,
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

use crate::{enemies, hud, scene_loader, shadow_renderer, vampire};

pub struct PlayConfig {
    pub data_dir: PathBuf,
    pub tpk: PathBuf,
    pub layouts: PathBuf,
    pub scene: PathBuf,
}

struct PlayState {
    window: Arc<Window>,
    renderer: Renderer,
    shadow_ren: shadow_renderer::ShadowRenderer,
    world: scene_loader::LoadedWorld,
    vampire: vampire::VampireRig,
    wolf: enemies::EnemyRig,
    skeleton: enemies::EnemyRig,
    hud: hud::HudAssets,
    orb_mesh: rrising_render::GpuMesh,
    bolt_tex: rrising_render::GpuTexture,
    trail_tex: rrising_render::GpuTexture,
    player: KinematicBody,
    player_stats: UnitStats,
    agents: Vec<PatrolAgent>,
    bolts: Vec<SpellProjectile>,
    cycle: DayNightCycle,
    castle_heart: CastleHeartState,
    keys: HashSet<KeyCode>,
    cam_yaw: f32,
    cam_pitch: f32,
    cam_dist: f32,
    anim_t: f32,
    cast_cd: f32,
    dash_cd: f32,
    show_inventory: bool,
    show_castle: bool,
    show_spellbook: bool,
    show_vblood: bool,
    show_world_map: bool,
    wolf_form: bool,
    blood_is_beast: bool,
    blood_quality: u32,
    sun: vrising_sim::sunburn::SunExposure,
    player_hp: vrising_sim::damage::Health,
    show_main_menu: bool,
    placed_heart_pos: Option<[f32; 3]>,
    castle_level: u32,
    castle_essence: u32,
    cursor_pos: Option<[f32; 2]>,
    last_frame: Instant,
    elapsed: f64,
}

struct App {
    cfg: PlayConfig,
    state: Option<PlayState>,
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

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("V Rising 1:1 Rust Port (vrising-rs) — WASD Move | Q/LMB Shadowbolt | Space Dash | H Castle Heart")
            .with_inner_size(winit::dpi::LogicalSize::new(1280, 720));
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));
        let renderer = pollster::block_on(Renderer::new(window.clone())).expect("wgpu renderer");
        let world = scene_loader::load_world_chunk(
            &renderer,
            &self.cfg.data_dir,
            &self.cfg.tpk,
            &self.cfg.layouts,
            &self.cfg.scene,
            false,
        )
        .expect("load world");
        let vampire = vampire::VampireRig::load(&renderer, &world.content, 12).expect("vampire");
        let wolf = enemies::EnemyRig::load_hybrid(
            &renderer,
            &world.content,
            "26bb1e5e7cea8a2979e5cf557a433ee5",
            "HYB_CreatureWolf_Cursed01",
            12,
        )
        .expect("wolf");
        let skeleton = enemies::EnemyRig::load_hybrid(
            &renderer,
            &world.content,
            "14fc50d2b658363d9c30f4075bff3325",
            "HYB_CreatureGhoul_SkeletonMage",
            12,
        )
        .expect("skeleton");
        let hud = hud::HudAssets::load(&renderer, &world.content).expect("hud");
        let (ov, oi) = unit_sphere(16, 12);
        let orb_mesh =
            mesh::upload_vertices(renderer.device(), "play_orb", &ov, &oi, 1, false).expect("orb");
        let bolt_tex = rrising_render::texture::TextureData::flat("bolt", [215, 95, 255, 255])
            .upload(
                renderer.device(),
                renderer.queue(),
                renderer.device().features(),
            )
            .expect("bolt_tex");
        let trail_tex = rrising_render::texture::TextureData::flat("trail", [135, 35, 210, 255])
            .upload(
                renderer.device(),
                renderer.queue(),
                renderer.device().features(),
            )
            .expect("trail_tex");

        let origin = [142.5f32, 20.0, 22.5];
        let agents = vec![
            PatrolAgent::new(
                1,
                [origin[0] + 2.5, 20.0, origin[2] - 1.0],
                vec![
                    [origin[0] + 2.5, origin[2] + 2.2],
                    [origin[0] + 2.5, origin[2] - 2.0],
                ],
                200.0,
            ),
            PatrolAgent::new(
                2,
                [origin[0] + 5.5, 20.0, origin[2] + 1.5],
                vec![
                    [origin[0] + 5.5, origin[2] - 1.5],
                    [origin[0] + 5.5, origin[2] + 1.8],
                ],
                200.0,
            ),
        ];

        let shadow_ren =
            shadow_renderer::ShadowRenderer::new(renderer.device(), renderer.surface_format());
        self.state = Some(PlayState {
            window,
            renderer,
            shadow_ren,
            world,
            vampire,
            wolf,
            skeleton,
            hud,
            orb_mesh,
            bolt_tex,
            trail_tex,
            player: KinematicBody {
                position: [origin[0] - 3.5, 20.0, origin[2]],
                ..Default::default()
            },
            player_stats: UnitStats {
                physical_power: 1.2,
                spell_power: 1.5,
                ..Default::default()
            },
            agents,
            bolts: Vec::new(),
            cycle: DayNightCycle {
                now: 540.0,
                ..Default::default()
            },
            castle_heart: CastleHeartState {
                flags: 0,
                is_decaying: false,
                owner_entity: 1,
                owner_lock_state: 0,
            },
            keys: HashSet::new(),
            cam_yaw: -3.05,
            cam_pitch: 0.68,
            cam_dist: 15.0,
            anim_t: 0.0,
            cast_cd: 0.0,
            dash_cd: 0.0,
            show_inventory: false,
            show_castle: false,
            show_spellbook: false,
            show_vblood: false,
            show_world_map: false,
            wolf_form: false,
            blood_is_beast: false,
            blood_quality: 92,
            sun: vrising_sim::sunburn::SunExposure::default(),
            player_hp: vrising_sim::damage::Health {
                max_health: 350.0,
                value: 350.0,
                max_recovery_health: 350.0,
                time_of_death: 0.0,
                is_dead: false,
            },
            show_main_menu: false,
            placed_heart_pos: None,
            castle_level: 2,
            castle_essence: 250,
            cursor_pos: None,
            last_frame: Instant::now(),
            elapsed: 0.0,
        });
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(s) = self.state.as_mut() else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(sz) if sz.width > 0 && sz.height > 0 => {
                s.renderer.resize(sz.width, sz.height);
            }
            WindowEvent::CursorMoved { position, .. } => {
                s.cursor_pos = Some([position.x as f32, position.y as f32]);
            }
            WindowEvent::MouseWheel {
                delta: MouseScrollDelta::LineDelta(_, dy),
                ..
            } => {
                s.cam_dist = (s.cam_dist - dy * 1.2).clamp(6.0, 28.0);
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let sz = s.window.inner_size();
                if let Some(cur) = s.cursor_pos {
                    if let Some(action) =
                        hud::hit_test_click(sz.width, sz.height, s.show_castle, cur)
                    {
                        match action {
                            hud::HudAction::UpgradeCastleHeart => {
                                if s.castle_essence >= 50 && s.castle_level < 5 {
                                    s.castle_essence -= 50;
                                    s.castle_level += 1;
                                    println!(
                                        "[vrising-play] Upgraded Castle Heart to LVL {} (essence={})",
                                        s.castle_level, s.castle_essence
                                    );
                                }
                                return;
                            }
                            hud::HudAction::CastAbility(3) => {
                                if s.dash_cd <= 0.0 {
                                    s.player.position[0] += s.player.facing_yaw.sin() * 2.5;
                                    s.player.position[2] += s.player.facing_yaw.cos() * 2.5;
                                    s.dash_cd = 1.6;
                                }
                                return;
                            }
                            hud::HudAction::CastAbility(_) => {
                                // Fall through to cast Shadowbolt below.
                            }
                        }
                    }
                }
                if s.cast_cd <= 0.0 {
                    let target = s
                        .agents
                        .iter()
                        .find(|a| !a.health.is_dead)
                        .map(|a| [a.body.position[0], a.body.position[2]])
                        .unwrap_or([
                            s.player.position[0] + s.player.facing_yaw.sin() * 6.0,
                            s.player.position[2] + s.player.facing_yaw.cos() * 6.0,
                        ]);
                    s.bolts.push(SpellProjectile::spawn_shadowbolt(
                        s.player.position,
                        target,
                        100.0,
                    ));
                    s.cast_cd = 0.8;
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    if event.state == ElementState::Pressed {
                        if code == KeyCode::Escape {
                            event_loop.exit();
                        }
                        if (code == KeyCode::KeyQ || code == KeyCode::Digit1) && s.cast_cd <= 0.0 {
                            let target = s
                                .agents
                                .iter()
                                .find(|a| !a.health.is_dead)
                                .map(|a| [a.body.position[0], a.body.position[2]])
                                .unwrap_or([
                                    s.player.position[0] + s.player.facing_yaw.sin() * 6.0,
                                    s.player.position[2] + s.player.facing_yaw.cos() * 6.0,
                                ]);
                            s.bolts.push(SpellProjectile::spawn_shadowbolt(
                                s.player.position,
                                target,
                                100.0,
                            ));
                            s.cast_cd = 0.8;
                        }
                        if code == KeyCode::Space && s.dash_cd <= 0.0 {
                            s.player.position[0] += s.player.facing_yaw.sin() * 2.5;
                            s.player.position[2] += s.player.facing_yaw.cos() * 2.5;
                            s.dash_cd = 1.6;
                        }
                        if code == KeyCode::Tab {
                            s.show_inventory = !s.show_inventory;
                        }
                        if code == KeyCode::KeyJ {
                            s.show_spellbook = !s.show_spellbook;
                        }
                        if code == KeyCode::KeyK {
                            s.show_vblood = !s.show_vblood;
                        }
                        if code == KeyCode::KeyM {
                            s.show_world_map = !s.show_world_map;
                        }
                        if code == KeyCode::KeyV {
                            s.wolf_form = !s.wolf_form;
                            println!(
                                "[vrising-play] Shapeshift: {}",
                                if s.wolf_form {
                                    "WOLF FORM (1.45x speed)"
                                } else {
                                    "VAMPIRE"
                                }
                            );
                        }
                        if code == KeyCode::KeyB {
                            let fx = s.player.facing_yaw.sin() * 2.2;
                            let fz = s.player.facing_yaw.cos() * 2.2;
                            s.placed_heart_pos = Some([
                                s.player.position[0] + fx,
                                s.player.position[1] + 0.9,
                                s.player.position[2] + fz,
                            ]);
                            println!(
                                "[vrising-play] Placed 3D Castle Heart Altar in front of player!"
                            );
                        }
                        if code == KeyCode::KeyH {
                            s.show_castle = !s.show_castle;
                            let ok = can_claim(&s.castle_heart, &CastleRaidSettings::default(), 1);
                            println!(
                                "[play] CastleHeart claim check (0x18825b230): can_claim={ok}"
                            );
                        }
                        s.keys.insert(code);
                    } else {
                        s.keys.remove(&code);
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let dt = (now - s.last_frame).as_secs_f32().clamp(0.001, 0.05);
                s.last_frame = now;
                s.elapsed += dt as f64;
                s.cycle.step(dt as f64 * 8.0);
                s.cast_cd = (s.cast_cd - dt).max(0.0);
                s.dash_cd = (s.dash_cd - dt).max(0.0);

                let mx = f32::from(u8::from(s.keys.contains(&KeyCode::KeyD)))
                    - f32::from(u8::from(s.keys.contains(&KeyCode::KeyA)));
                let mz = f32::from(u8::from(s.keys.contains(&KeyCode::KeyW)))
                    - f32::from(u8::from(s.keys.contains(&KeyCode::KeyS)));
                let input = MoveInput {
                    move_x: mx,
                    move_z: mz,
                    camera_yaw_rad: s.cam_yaw,
                    walk_toggle: s.keys.contains(&KeyCode::ShiftLeft),
                    aim_world_xz: None,
                };
                let step = step_kinematic_body(&mut s.player, &input, &s.world.collision, dt);
                if step.speed_xz > 0.1 {
                    s.anim_t += dt * (step.speed_xz / 2.8).clamp(0.5, 1.5);
                }
                for a in &mut s.agents {
                    a.step(&s.world.collision, dt);
                }
                for b in &mut s.bolts {
                    b.step(
                        &s.player_stats,
                        &mut s.agents,
                        &s.world.collision,
                        s.elapsed,
                        dt,
                    );
                }
                s.bolts.retain(|b| b.alive);

                let (w, h) = s.renderer.size();
                let aspect = w.max(1) as f32 / h.max(1) as f32;
                let focus = [
                    s.player.position[0],
                    s.player.position[1] + 1.0,
                    s.player.position[2],
                ];
                let eye = float3::new(
                    focus[0] + s.cam_dist * s.cam_pitch.cos() * s.cam_yaw.sin(),
                    focus[1] + s.cam_dist * s.cam_pitch.sin(),
                    focus[2] + s.cam_dist * s.cam_pitch.cos() * s.cam_yaw.cos(),
                );
                let c2w = float4x4::look_at(
                    eye,
                    float3::new(focus[0], focus[1], focus[2]),
                    float3::new(0.0, 1.0, 0.0),
                );
                let view = float4x4::scale(float3::new(1.0, 1.0, -1.0)) * c2w.inverse();
                let proj = float4x4::perspective_fov(50f32.to_radians(), aspect, 0.5, 1200.0);
                let vp = clip_fix() * proj * view;
                let (light_dir, ambient) = s.cycle.lighting_state();
                let uniforms = FrameUniforms {
                    view_proj: [
                        [vp.c0.x, vp.c0.y, vp.c0.z, vp.c0.w],
                        [vp.c1.x, vp.c1.y, vp.c1.z, vp.c1.w],
                        [vp.c2.x, vp.c2.y, vp.c2.z, vp.c2.w],
                        [vp.c3.x, vp.c3.y, vp.c3.z, vp.c3.w],
                    ],
                    camera_pos: [eye.x, eye.y, eye.z, 1.0],
                    light_dir,
                    ambient,
                };

                let (sy, cy) = s.player.facing_yaw.sin_cos();
                let p_inst = [Instance {
                    model: [
                        [cy, 0.0, -sy, 0.0],
                        [0.0, 1.0, 0.0, 0.0],
                        [sy, 0.0, cy, 0.0],
                        [
                            s.player.position[0],
                            s.player.position[1],
                            s.player.position[2],
                            1.0,
                        ],
                    ],
                }];
                let e_insts: Vec<[Instance; 1]> = s
                    .agents
                    .iter()
                    .map(|a| {
                        let (es, ec) = a.body.facing_yaw.sin_cos();
                        let ys = if a.health.is_dead { 0.14 } else { 1.0 };
                        [Instance {
                            model: [
                                [ec, 0.0, -es, 0.0],
                                [0.0, ys, 0.0, 0.0],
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
                let bolt_insts: Vec<Instance> = s
                    .bolts
                    .iter()
                    .map(|b| Instance {
                        model: [
                            [0.32, 0.0, 0.0, 0.0],
                            [0.0, 0.32, 0.0, 0.0],
                            [0.0, 0.0, 0.32, 0.0],
                            [b.position[0], b.position[1], b.position[2], 1.0],
                        ],
                    })
                    .collect();

                let neutral = s.renderer.neutral_view();
                let terrain_draws = s.world.draw_calls(&neutral);
                let mut draws = s.world.draw_calls(&neutral);
                let p_state = if s.cast_cd > 0.55 {
                    enemies::AnimState::Cast
                } else if s.keys.contains(&KeyCode::KeyW)
                    || s.keys.contains(&KeyCode::KeyS)
                    || s.keys.contains(&KeyCode::KeyA)
                    || s.keys.contains(&KeyCode::KeyD)
                {
                    enemies::AnimState::Run
                } else {
                    enemies::AnimState::Idle
                };
                if s.wolf_form {
                    s.wolf
                        .append_draws_state(p_state, s.anim_t * 1.45, &p_inst, &mut draws);
                } else {
                    s.vampire
                        .append_draws_state(p_state, s.anim_t, &p_inst, &mut draws);
                }
                let e0_st = if s.agents[0].health.is_dead {
                    enemies::AnimState::Death
                } else {
                    enemies::AnimState::Run
                };
                let e1_st = if s.agents[1].health.is_dead {
                    enemies::AnimState::Death
                } else {
                    enemies::AnimState::Run
                };
                s.wolf
                    .append_draws_state(e0_st, s.elapsed as f32, &e_insts[0], &mut draws);
                s.skeleton.append_draws_state(
                    e1_st,
                    s.elapsed as f32 * 0.75,
                    &e_insts[1],
                    &mut draws,
                );
                let mut vfx_draws = Vec::new();
                let heart_orb_buf: Vec<Instance> = s
                    .placed_heart_pos
                    .map(|hp| {
                        let pulse = 0.42 + (s.elapsed as f32 * 3.2).sin() * 0.05;
                        vec![Instance {
                            model: [
                                [pulse, 0.0, 0.0, 0.0],
                                [0.0, pulse * 1.25, 0.0, 0.0],
                                [0.0, 0.0, pulse, 0.0],
                                [hp[0], hp[1], hp[2], 1.0],
                            ],
                        }]
                    })
                    .unwrap_or_default();
                if !heart_orb_buf.is_empty() {
                    vfx_draws.push(rrising_render::DrawCall {
                        mesh: &s.orb_mesh,
                        instances: &heart_orb_buf,
                        texture: &s.trail_tex.view,
                        cutout: false,
                    });
                }
                if !bolt_insts.is_empty() {
                    vfx_draws.push(rrising_render::DrawCall {
                        mesh: &s.orb_mesh,
                        instances: &bolt_insts,
                        texture: &s.bolt_tex.view,
                        cutout: false,
                    });
                }

                let enemy_meta = [
                    ("CURSED WOLF", 32u32, 68u32, true),
                    ("SKELETON MAGE", 36u32, 84u32, false),
                ];
                let enemies = s
                    .agents
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| !a.health.is_dead)
                    .filter_map(|(idx, a)| {
                        let head = [
                            a.body.position[0],
                            a.body.position[1] + 2.35,
                            a.body.position[2],
                        ];
                        let (sx, sy) =
                            hud::project_world_to_screen(&uniforms.view_proj, head, w, h)?;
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
                                a.body.position[0] - s.player.position[0],
                                a.body.position[2] - s.player.position[2],
                            ],
                        })
                    })
                    .collect();
                let mut cds = [0.0f32; 8];
                let mut cd_secs = [0.0f32; 8];
                cds[2] = (s.cast_cd / 0.8).clamp(0.0, 1.0);
                cd_secs[2] = s.cast_cd.max(0.0);
                cds[3] = (s.dash_cd / 1.6).clamp(0.0, 1.0);
                cd_secs[3] = s.dash_cd.max(0.0);
                let is_day = s.cycle.time_of_day() == TimeOfDay::Day;
                let day_progress = s.cycle.time_since_midnight() / s.cycle.day_duration_in_seconds;
                let hrs = (day_progress * 24.0).floor() as u32 % 24;
                let mins = ((day_progress * 24.0 * 60.0).floor() as u32) % 60;
                let time_label = format!(
                    "{hrs:02}:{mins:02} {}",
                    if is_day { "DAY" } else { "NIGHT" }
                );
                let claim_ok = can_claim(&s.castle_heart, &CastleRaidSettings::default(), 1);
                let in_shadow = vrising_sim::sunburn::is_sheltered_in_valley_shadow(
                    [s.player.position[0], s.player.position[2]],
                    [142.5, 22.5],
                );
                let _ = s.sun.step(
                    &s.cycle,
                    in_shadow,
                    dt,
                    &mut s.player_hp,
                    &s.player_stats,
                    s.elapsed,
                );
                let hud_state = hud::HudFrameState {
                    width: w,
                    height: h,
                    player_hp: s.player_hp.value,
                    player_max_hp: s.player_hp.max_health,
                    blood_frac: (0.85 - (s.elapsed as f32 * 0.002)).clamp(0.2, 0.95),
                    blood_quality: s.blood_quality,
                    blood_is_beast: s.blood_is_beast,
                    sun_exposure: s.sun.exposure,
                    sun_burning: s.sun.is_burning,
                    show_main_menu: s.show_main_menu,
                    is_day,
                    day_progress,
                    time_label,
                    cooldowns: cds,
                    cooldown_secs: cd_secs,
                    cast_progress: if s.cast_cd > 0.55 {
                        (0.8 - s.cast_cd) / 0.25
                    } else {
                        0.0
                    },
                    cast_label: "SHADOWBOLT".into(),
                    enemies,
                    floating_damage: Vec::new(),
                    show_inventory: s.show_inventory,
                    show_castle: s.show_castle,
                    show_spellbook: s.show_spellbook,
                    show_vblood: s.show_vblood,
                    show_world_map: s.show_world_map,
                    wolf_form: s.wolf_form,
                    castle_status: if claim_ok {
                        format!("CLAIMABLE (LVL {})", s.castle_level)
                    } else {
                        format!("OWNED (LVL {})", s.castle_level)
                    },
                    castle_essence: s.castle_essence,
                    gear_level: 34,
                    phys_power: 28.5,
                    spell_power: 36.0,
                    cursor_pos: s.cursor_pos,
                    has_minimap_tex: true,
                };
                let minimap_view = s.shadow_ren.render_minimap_topdown(
                    s.renderer.device(),
                    s.renderer.queue(),
                    s.player.position,
                    22.0,
                    uniforms.light_dir,
                    uniforms.ambient,
                    &terrain_draws,
                );
                let built = s.hud.build(&hud_state);
                let ui_layers = built.layers_with_minimap(&s.hud, Some(&minimap_view));
                let focus = [
                    s.player.position[0],
                    s.player.position[1] + 1.0,
                    s.player.position[2],
                ];
                let light_vp =
                    shadow_renderer::build_light_view_proj(focus, uniforms.light_dir, 24.0);
                let fog_color = if is_day {
                    [0.14, 0.17, 0.21, 0.011]
                } else {
                    [0.05, 0.07, 0.12, 0.018]
                };
                let mut point_light_pos = [[0.0f32; 4]; 4];
                let mut point_light_color = [[0.0f32; 4]; 4];
                if let Some(b) = s.bolts.iter().find(|b| b.alive) {
                    point_light_pos[0] = [b.position[0], b.position[1] + 0.35, b.position[2], 8.0];
                    point_light_color[0] = [0.96, 0.24, 0.94, 2.4];
                }
                if let Some(hp) = s.placed_heart_pos {
                    point_light_pos[1] = [hp[0], hp[1] + 0.3, hp[2], 7.5];
                    point_light_color[1] =
                        [0.95, 0.14, 0.18, 1.8 + (s.elapsed as f32 * 3.2).sin() * 0.4];
                }
                let s_frame = shadow_renderer::ShadowFrameUniforms {
                    view_proj: uniforms.view_proj,
                    light_view_proj: light_vp,
                    camera_pos: [
                        uniforms.camera_pos[0],
                        uniforms.camera_pos[1],
                        uniforms.camera_pos[2],
                        s.elapsed as f32,
                    ],
                    light_dir: uniforms.light_dir,
                    ambient: uniforms.ambient,
                    fog_color,
                    point_light_pos,
                    point_light_color,
                };
                let view = s.shadow_ren.render_to_texture_ui(
                    s.renderer.device(),
                    s.renderer.queue(),
                    w,
                    h,
                    &s_frame,
                    &draws,
                    &vfx_draws,
                    &ui_layers,
                );
                let full_rect = [[0.0, 0.0, w as f32, h as f32]];
                let blit = [rrising_render::overlay::OverlayDraw {
                    texture: &view,
                    rects: &full_rect,
                    uv: [0.0, 0.0, 1.0, 1.0],
                }];
                let _ = s
                    .renderer
                    .render_surface_with_overlay(&uniforms, &[], &blit);
                s.window.request_redraw();
            }
            _ => {}
        }
    }
}

pub fn run_play_window(cfg: PlayConfig) -> Result<()> {
    let event_loop = EventLoop::new()?;
    let mut app = App { cfg, state: None };
    event_loop.run_app(&mut app)?;
    Ok(())
}
