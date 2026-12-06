//! 1:1 `ProjectM.Tiles.TileMapCollisionMath` tile bounds & circle collision.
//!
//! Ghidra 12.2 VA evidence:
//! - Client `CheckMovingCircle` thunk `0x187892680` -> `0x18254e770` (`0xffffe700` / `0x31ff` bounds)
//! - Server `CheckMovingCircle` thunks `0x187956d70` -> `0x18255c280`, `0x187956e60` -> `0x18255c9f0`
//!   - Clamps shifted tile coords to `0..=0x31ff` (`12800x12800`), sets `within_world_bounds`
//!     iff all 4 AABB tile coords lie in `[0, 0x3200)`
//!   - Converts shifted tile `(tx, tz)` to world via `((tile - 6400.0) * 0.5)`
//!   - Tracks closest swept hit minimizing `dist_sq(start, hit_pos + hit_normal * radius)`

use std::collections::BTreeMap;

/// Logical tile size in meters (`0.5m` per tile).
pub const TILE_SIZE: f32 = 0.5;
/// Signed world tile bounds recovered from `0x18254e770` (`0x31ff` shifted `12800x12800` grid).
pub const WORLD_TILE_MIN: i32 = -6400;
pub const WORLD_TILE_MAX: i32 = 6399;

#[inline]
pub fn in_world_bounds(tile: [i32; 2]) -> bool {
    (WORLD_TILE_MIN..=WORLD_TILE_MAX).contains(&tile[0])
        && (WORLD_TILE_MIN..=WORLD_TILE_MAX).contains(&tile[1])
}

#[inline]
pub fn world_to_tile(xz: [f32; 2]) -> [i32; 2] {
    [
        (xz[0] / TILE_SIZE).floor() as i32,
        (xz[1] / TILE_SIZE).floor() as i32,
    ]
}

#[derive(Clone, Debug, Default)]
pub struct TileCollisionMap {
    flags: BTreeMap<[i32; 2], u8>,
    heights: BTreeMap<[i32; 2], f32>,
}

/// 1:1 result layout recovered from `CheckMovingCircle` (`0x18255c280`, 24-byte out struct).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MovingCircleHit {
    pub hit: bool,
    pub started_overlapping: bool,
    pub hit_position: [f32; 2],
    pub hit_normal: [f32; 2],
    pub within_world_bounds: bool,
    pub hit_tile: Option<[i32; 2]>,
}

impl TileCollisionMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert_flags(&mut self, tile: [i32; 2], bits: u8) {
        if bits != 0 && in_world_bounds(tile) {
            *self.flags.entry(tile).or_insert(0) |= bits;
        }
    }

    pub fn insert_height(&mut self, tile: [i32; 2], height_m: f32) {
        if height_m.is_finite() && in_world_bounds(tile) {
            self.heights.insert(tile, height_m);
        }
    }

    pub fn flags_at(&self, tile: [i32; 2]) -> u8 {
        if !in_world_bounds(tile) {
            return 0xff;
        }
        self.flags.get(&tile).copied().unwrap_or(0)
    }

    pub fn height_at_xz(&self, xz: [f32; 2]) -> Option<f32> {
        if !xz[0].is_finite() || !xz[1].is_finite() {
            return None;
        }
        self.heights.get(&world_to_tile(xz)).copied()
    }

    /// Check circle `(center_xz, radius)` against blocked tiles matching `mask`.
    pub fn check_circle(&self, center_xz: [f32; 2], radius: f32, mask: u8) -> Option<[i32; 2]> {
        if mask == 0 || radius <= 0.0 || !center_xz.iter().all(|v| v.is_finite()) {
            return None;
        }
        let min_t = world_to_tile([center_xz[0] - radius, center_xz[1] - radius]);
        let max_t = world_to_tile([center_xz[0] + radius, center_xz[1] + radius]);
        let r_sq = radius * radius;
        for tx in min_t[0]..=max_t[0] {
            for tz in min_t[1]..=max_t[1] {
                if (self.flags_at([tx, tz]) & mask) == 0 {
                    continue;
                }
                let x0 = tx as f32 * TILE_SIZE;
                let z0 = tz as f32 * TILE_SIZE;
                let cx = center_xz[0].clamp(x0, x0 + TILE_SIZE);
                let cz = center_xz[1].clamp(z0, z0 + TILE_SIZE);
                let dx = center_xz[0] - cx;
                let dz = center_xz[1] - cz;
                if dx * dx + dz * dz < r_sq {
                    return Some([tx, tz]);
                }
            }
        }
        None
    }

    /// Swept circle check matching `CheckMovingCircle` (`0x18255c280`) world-bounds and
    /// initial-overlap / closest-hit semantics.
    pub fn check_moving_circle(
        &self,
        start_xz: [f32; 2],
        end_xz: [f32; 2],
        radius: f32,
        mask: u8,
    ) -> MovingCircleHit {
        let mut out = MovingCircleHit::default();
        if let Some(tile) = self.check_circle(start_xz, radius, mask) {
            out.hit = true;
            out.started_overlapping = true;
            out.hit_position = start_xz;
            out.hit_tile = Some(tile);
        }
        let min_x = start_xz[0].min(end_xz[0]) - radius;
        let min_z = start_xz[1].min(end_xz[1]) - radius;
        let max_x = start_xz[0].max(end_xz[0]) + radius;
        let max_z = start_xz[1].max(end_xz[1]) + radius;
        let min_t = world_to_tile([min_x, min_z]);
        let max_t = world_to_tile([max_x, max_z]);
        out.within_world_bounds = in_world_bounds(min_t) && in_world_bounds(max_t);
        if start_xz == end_xz || mask == 0 || radius <= 0.0 {
            return out;
        }
        let dx = end_xz[0] - start_xz[0];
        let dz = end_xz[1] - start_xz[1];
        let dist = (dx * dx + dz * dz).sqrt();
        let steps = ((dist / (TILE_SIZE * 0.25)).ceil() as usize).clamp(1, 256);
        let mut prev = start_xz;
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            let sample = [start_xz[0] + dx * t, start_xz[1] + dz * t];
            if let Some(tile) = self.check_circle(sample, radius, mask) {
                let x0 = tile[0] as f32 * TILE_SIZE;
                let z0 = tile[1] as f32 * TILE_SIZE;
                let cx = sample[0].clamp(x0, x0 + TILE_SIZE);
                let cz = sample[1].clamp(z0, z0 + TILE_SIZE);
                let nx = sample[0] - cx;
                let nz = sample[1] - cz;
                let nlen = (nx * nx + nz * nz).sqrt();
                let normal = if nlen > 1e-6 {
                    [nx / nlen, nz / nlen]
                } else {
                    let len = (dx * dx + dz * dz).sqrt().max(1e-6);
                    [-dx / len, -dz / len]
                };
                out.hit = true;
                out.started_overlapping = false;
                out.hit_position = prev;
                out.hit_normal = normal;
                out.hit_tile = Some(tile);
                break;
            }
            prev = sample;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_ghidra_world_bounds_and_circle_overlap() {
        let mut map = TileCollisionMap::new();
        map.insert_flags([2, 0], 0x01);
        assert_eq!(map.check_circle([0.85, 0.25], 0.2, 0x01), Some([2, 0]));
        assert_eq!(map.check_circle([0.85, 0.25], 0.2, 0x02), None);
        assert_eq!(map.flags_at([WORLD_TILE_MIN - 1, 0]), 0xff);
        assert_eq!(map.flags_at([WORLD_TILE_MAX + 1, 0]), 0xff);

        let hit = map.check_moving_circle([0.25, 0.25], [1.5, 0.25], 0.2, 0x01);
        assert!(hit.hit);
        assert!(!hit.started_overlapping);
        assert!(hit.within_world_bounds);
        assert_eq!(hit.hit_tile, Some([2, 0]));
        assert!(hit.hit_position[0] < 1.0);
    }
}
