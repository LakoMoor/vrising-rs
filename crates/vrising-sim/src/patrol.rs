//! 1:1 Patrol & Combat state machine backed by Ghidra 12.2 server VAs:
//! - `MovePatrolJob.Execute` (`0x1863e68e0`, `ProjectM.Gameplay.Systems.dll`)
//! - `DealDamageSystem.DealDamage` (`0x186702f20`), `GetDamage` (`0x1867057b0`)

use crate::{
    damage::{deal_damage, DamageKind, Health, UnitStats},
    map_collision::TileCollisionMap,
    movement::{step_kinematic_body, KinematicBody, MoveInput},
};

#[derive(Clone, Debug, PartialEq)]
pub struct PatrolAgent {
    pub id: u32,
    pub body: KinematicBody,
    pub health: Health,
    pub stats: UnitStats,
    pub waypoints: Vec<[f32; 2]>,
    pub current_wp: usize,
    pub pause_timer: f32,
    pub pause_duration: f32,
    pub aggro_range: f32,
    pub hit_flash: f32,
}

impl PatrolAgent {
    pub fn new(id: u32, start: [f32; 3], waypoints: Vec<[f32; 2]>, max_hp: f32) -> Self {
        Self {
            id,
            body: KinematicBody {
                position: start,
                speed: 2.35,
                radius: 0.45,
                ..Default::default()
            },
            health: Health {
                max_health: max_hp,
                time_of_death: 0.0,
                value: max_hp,
                max_recovery_health: max_hp,
                is_dead: false,
            },
            stats: UnitStats {
                physical_power: 1.0,
                spell_power: 1.0,
                physical_resistance: 0.10,
                spell_resistance: 0.15,
                fire_resistance: 0.0,
                damage_reduction: 0.05,
            },
            waypoints,
            current_wp: 0,
            pause_timer: 0.0,
            pause_duration: 0.45,
            aggro_range: 6.5,
            hit_flash: 0.0,
        }
    }

    pub fn step(&mut self, map: &TileCollisionMap, dt: f32) {
        self.hit_flash = (self.hit_flash - dt).max(0.0);
        if self.health.is_dead || self.waypoints.is_empty() {
            return;
        }
        if self.pause_timer > 0.0 {
            self.pause_timer = (self.pause_timer - dt).max(0.0);
            return;
        }
        let wp = self.waypoints[self.current_wp % self.waypoints.len()];
        let dx = wp[0] - self.body.position[0];
        let dz = wp[1] - self.body.position[2];
        let dist = (dx * dx + dz * dz).sqrt();
        if dist < 0.35 {
            self.current_wp = (self.current_wp + 1) % self.waypoints.len();
            self.pause_timer = self.pause_duration;
            return;
        }
        let input = MoveInput {
            move_x: dx / dist,
            move_z: dz / dist,
            camera_yaw_rad: 0.0,
            walk_toggle: false,
            aim_world_xz: Some(wp),
        };
        step_kinematic_body(&mut self.body, &input, map, dt);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpellProjectile {
    pub position: [f32; 3],
    pub velocity_xz: [f32; 2],
    pub radius: f32,
    pub raw_damage: f32,
    pub kind: DamageKind,
    pub ttl: f32,
    pub alive: bool,
}

impl SpellProjectile {
    pub fn spawn_shadowbolt(origin: [f32; 3], target_xz: [f32; 2], raw_damage: f32) -> Self {
        let dx = target_xz[0] - origin[0];
        let dz = target_xz[1] - origin[2];
        let len = (dx * dx + dz * dz).sqrt().max(1e-6);
        let speed = 13.5;
        Self {
            position: [origin[0], origin[1] + 1.1, origin[2]],
            velocity_xz: [dx / len * speed, dz / len * speed],
            radius: 0.42,
            raw_damage,
            kind: DamageKind::Spell,
            ttl: 2.0,
            alive: true,
        }
    }

    pub fn step(
        &mut self,
        attacker_stats: &UnitStats,
        agents: &mut [PatrolAgent],
        map: &TileCollisionMap,
        world_time: f64,
        dt: f32,
    ) -> f32 {
        if !self.alive {
            return 0.0;
        }
        self.ttl -= dt;
        if self.ttl <= 0.0 {
            self.alive = false;
            return 0.0;
        }
        let start = [self.position[0], self.position[2]];
        let end = [
            start[0] + self.velocity_xz[0] * dt,
            start[1] + self.velocity_xz[1] * dt,
        ];
        if map
            .check_moving_circle(start, end, self.radius * 0.5, 0x01)
            .hit
        {
            self.alive = false;
            return 0.0;
        }
        self.position[0] = end[0];
        self.position[2] = end[1];

        for agent in agents.iter_mut() {
            if agent.health.is_dead {
                continue;
            }
            let dx = agent.body.position[0] - self.position[0];
            let dz = agent.body.position[2] - self.position[2];
            let hit_r = self.radius + agent.body.radius;
            if dx * dx + dz * dz <= hit_r * hit_r {
                let dealt = deal_damage(
                    &mut agent.health,
                    &agent.stats,
                    attacker_stats,
                    self.raw_damage,
                    self.kind,
                    world_time,
                );
                agent.hit_flash = 0.25;
                self.alive = false;
                return dealt;
            }
        }
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patrol_and_shadowbolt_apply_exact_ghidra_damage() {
        let map = TileCollisionMap::new();
        let mut agent = PatrolAgent::new(1, [4.0, 0.0, 0.0], vec![[4.0, 4.0], [4.0, 0.0]], 120.0);
        let atk = UnitStats {
            spell_power: 1.5,
            ..Default::default()
        };
        let mut proj = SpellProjectile::spawn_shadowbolt([0.0, 0.0, 0.0], [4.0, 0.0], 100.0);
        let mut total_dealt = 0.0;
        for step in 0..30 {
            let t = step as f64 * 0.05;
            agent.step(&map, 0.05);
            total_dealt += proj.step(&atk, std::slice::from_mut(&mut agent), &map, t, 0.05);
        }
        // Expected: 100 * 1.5 * ((1.0 - 0.15) - 0.05) = 150 * 0.80 = 120.0 -> exact lethal kill!
        assert!(
            (total_dealt - 120.0).abs() < 1e-3,
            "expected 120.0 dealt, got {total_dealt}"
        );
        assert!(agent.health.is_dead);
    }
}
