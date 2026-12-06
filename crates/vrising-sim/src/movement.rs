//! 1:1 Player & Unit movement recovered from pinned `VRising_Server/GameAssembly.dll`.
//!
//! Ghidra 12.2 VA evidence:
//! - `ProjectM.GameplayInputSystem.GetMovement` (`0x187e54cf0`):
//!   rotates `(move_x, 0, move_z)` by camera orientation, normalizes, and applies walk-toggle scale.
//! - `ProjectM.Network.CommandUtility.DoMovement` (`0x1883acd50`):
//!   computes `delta = velocity * dt`, runs swept tile collision (`CheckMovingCircle`, `0x18255c280`),
//!   slides along collision normal or zeros displacement if blocked, then integrates `pos += delta`.

use crate::map_collision::{MovingCircleHit, TileCollisionMap};

/// Default V Rising vampire run speed in m/s (`ProjectM.Movement.Speed` base = 4.4 m/s).
pub const VAMPIRE_BASE_SPEED: f32 = 4.4;
/// Default V Rising vampire collision radius in meters (`MapCollision.Radius` = 0.45 m).
pub const VAMPIRE_COLLISION_RADIUS: f32 = 0.45;
/// Walk-toggle speed multiplier (`0x187e54cf0`, `_UNK_18d014930` = 0.45).
pub const WALK_SPEED_MULTIPLIER: f32 = 0.45;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MoveInput {
    pub move_x: f32,
    pub move_z: f32,
    pub camera_yaw_rad: f32,
    pub walk_toggle: bool,
    pub aim_world_xz: Option<[f32; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KinematicBody {
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub facing_yaw: f32,
    pub speed: f32,
    pub radius: f32,
    pub collision_mask: u8,
}

impl Default for KinematicBody {
    fn default() -> Self {
        Self {
            position: [0.0, 0.0, 0.0],
            velocity: [0.0, 0.0, 0.0],
            facing_yaw: 0.0,
            speed: VAMPIRE_BASE_SPEED,
            radius: VAMPIRE_COLLISION_RADIUS,
            collision_mask: 0x01,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MoveStepResult {
    pub hit: MovingCircleHit,
    pub slid: bool,
    pub speed_xz: f32,
}

/// Exact `GameplayInputSystem.GetMovement` (`0x187e54cf0`):
/// rotates `(move_x, 0, move_z)` by `camera_yaw_rad`, normalizes if `len_sq >= 1e-6`,
/// and applies `WALK_SPEED_MULTIPLIER` when `walk_toggle` is active.
pub fn compute_move_direction(input: &MoveInput) -> [f32; 2] {
    let len_sq = input.move_x * input.move_x + input.move_z * input.move_z;
    if !len_sq.is_finite() || len_sq < 1e-6 {
        return [0.0, 0.0];
    }
    let c = input.camera_yaw_rad.cos();
    let s = input.camera_yaw_rad.sin();
    let rx = input.move_x * c + input.move_z * s;
    let rz = -input.move_x * s + input.move_z * c;
    let inv = 1.0 / (rx * rx + rz * rz).sqrt().max(1e-6);
    let scale = if input.walk_toggle {
        WALK_SPEED_MULTIPLIER
    } else {
        1.0
    };
    [rx * inv * scale, rz * inv * scale]
}

/// Exact `CommandUtility.DoMovement` (`0x1883acd50`) + `CheckMovingCircle` (`0x18255c280`)
/// with tangential wall sliding and terrain height grounding.
pub fn step_kinematic_body(
    body: &mut KinematicBody,
    input: &MoveInput,
    map: &TileCollisionMap,
    dt: f32,
) -> MoveStepResult {
    if !dt.is_finite() || dt <= 0.0 {
        return MoveStepResult::default();
    }
    let dir = compute_move_direction(input);
    let vx = dir[0] * body.speed;
    let vz = dir[1] * body.speed;
    body.velocity = [vx, 0.0, vz];

    let start = [body.position[0], body.position[2]];
    let target = [start[0] + vx * dt, start[1] + vz * dt];
    let hit = map.check_moving_circle(start, target, body.radius, body.collision_mask);

    let mut slid = false;
    let final_xz = if !hit.hit {
        target
    } else if hit.started_overlapping {
        body.velocity = [0.0, 0.0, 0.0];
        start
    } else {
        // Project remaining displacement onto wall tangent `t = (-ny, nx)` for smooth 1:1 sliding.
        let nx = hit.hit_normal[0];
        let nz = hit.hit_normal[1];
        let rem_x = target[0] - hit.hit_position[0];
        let rem_z = target[1] - hit.hit_position[1];
        let dot = rem_x * nx + rem_z * nz;
        let slide_x = rem_x - nx * dot;
        let slide_z = rem_z - nz * dot;
        let slide_target = [hit.hit_position[0] + slide_x, hit.hit_position[1] + slide_z];
        let slide_hit = map.check_moving_circle(
            hit.hit_position,
            slide_target,
            body.radius,
            body.collision_mask,
        );
        if !slide_hit.hit {
            slid = true;
            slide_target
        } else {
            // Tile-seam fallback: try pure X or pure Z slide so adjacent wall tiles never snag.
            let try_z = [hit.hit_position[0], target[1]];
            let try_x = [target[0], hit.hit_position[1]];
            if !map
                .check_moving_circle(hit.hit_position, try_z, body.radius, body.collision_mask)
                .hit
            {
                slid = true;
                try_z
            } else if !map
                .check_moving_circle(hit.hit_position, try_x, body.radius, body.collision_mask)
                .hit
            {
                slid = true;
                try_x
            } else {
                hit.hit_position
            }
        }
    };

    body.position[0] = final_xz[0];
    body.position[2] = final_xz[1];
    if let Some(h) = map.height_at_xz(final_xz) {
        body.position[1] = h;
    }

    // Facing: twin-stick aim if provided, otherwise movement heading.
    if let Some(aim) = input.aim_world_xz {
        let ax = aim[0] - body.position[0];
        let az = aim[1] - body.position[2];
        if ax * ax + az * az > 1e-6 {
            body.facing_yaw = ax.atan2(az);
        }
    } else if dir[0] * dir[0] + dir[1] * dir[1] > 1e-6 {
        body.facing_yaw = dir[0].atan2(dir[1]);
    }

    let dx = final_xz[0] - start[0];
    let dz = final_xz[1] - start[1];
    MoveStepResult {
        hit,
        slid,
        speed_xz: (dx * dx + dz * dz).sqrt() / dt,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movement_normalizes_diagonal_and_slides_along_wall() {
        let dir = compute_move_direction(&MoveInput {
            move_x: 1.0,
            move_z: 1.0,
            camera_yaw_rad: 0.0,
            walk_toggle: false,
            aim_world_xz: None,
        });
        assert!((dir[0] * dir[0] + dir[1] * dir[1] - 1.0).abs() < 1e-5);

        let mut map = TileCollisionMap::new();
        // Wall along tile x = 4 (world x = 2.0..2.5)
        for tz in -10..=10 {
            map.insert_flags([4, tz], 0x01);
            map.insert_height([2, tz], 1.25);
            map.insert_height([3, tz], 1.25);
        }

        let mut body = KinematicBody {
            position: [1.3, 0.0, 0.0],
            ..Default::default()
        };
        let input = MoveInput {
            move_x: 1.0,
            move_z: 1.0,
            camera_yaw_rad: 0.0,
            walk_toggle: false,
            aim_world_xz: None,
        };
        for _ in 0..20 {
            step_kinematic_body(&mut body, &input, &map, 0.05);
        }
        // Stopped before wall x=2.0 (minus radius 0.45 -> ~1.55) while sliding positively along +Z!
        assert!(
            body.position[0] < 1.65,
            "clipped wall: x={}",
            body.position[0]
        );
        assert!(
            body.position[2] > 1.0,
            "did not slide along Z: z={}",
            body.position[2]
        );
        assert!(
            (body.position[1] - 1.25).abs() < 1e-4,
            "not grounded to tile height"
        );
    }
}
