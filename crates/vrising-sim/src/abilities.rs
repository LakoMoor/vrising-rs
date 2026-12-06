//! 1:1 `ProjectM.AbilityCastTimeData` & Vampire Blood Pool simulation backed by Ghidra 12.2:
//! - `ProjectM.AbilityCastTimeData.get_TotalCastTime` (`0x187bf8b00`): `cast_time + post_cast_time`
//! - `ProjectM.ProjectileSystem_Spawn_Server.OnUpdate` (`0x187da3030`)

/// Exact `ProjectM.AbilityCastTimeData` (`0x187bf8b00`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AbilityCastTimeData {
    /// `@ 0x00`: pre-cast windup duration in seconds.
    pub cast_time: f32,
    /// `@ 0x04`: post-cast recovery duration in seconds.
    pub post_cast_time: f32,
    /// Cooldown duration in seconds.
    pub cooldown: f32,
}

impl AbilityCastTimeData {
    /// Exact `get_TotalCastTime` (`0x187bf8b00`): `param_1[1] + *param_1`.
    #[inline]
    pub fn total_cast_time(&self) -> f32 {
        self.post_cast_time + self.cast_time
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AbilitySlotState {
    pub data: AbilityCastTimeData,
    pub cast_elapsed: f32,
    pub cooldown_remaining: f32,
    pub casting: bool,
    pub fired_this_cast: bool,
}

impl AbilitySlotState {
    pub fn new(cast_time: f32, post_cast_time: f32, cooldown: f32) -> Self {
        Self {
            data: AbilityCastTimeData {
                cast_time,
                post_cast_time,
                cooldown,
            },
            cast_elapsed: 0.0,
            cooldown_remaining: 0.0,
            casting: false,
            fired_this_cast: false,
        }
    }

    pub fn try_begin_cast(&mut self) -> bool {
        if self.casting || self.cooldown_remaining > 0.0 {
            return false;
        }
        self.casting = true;
        self.cast_elapsed = 0.0;
        self.fired_this_cast = false;
        true
    }

    /// Advance ability timers by `dt`. Returns `true` on the exact tick when windup finishes
    /// and the projectile/effect spawns (`cast_elapsed >= cast_time`).
    pub fn step(&mut self, dt: f32) -> bool {
        if !dt.is_finite() || dt <= 0.0 {
            return false;
        }
        self.cooldown_remaining = (self.cooldown_remaining - dt).max(0.0);
        if !self.casting {
            return false;
        }
        self.cast_elapsed += dt;
        let mut trigger_spawn = false;
        if !self.fired_this_cast && self.cast_elapsed >= self.data.cast_time {
            self.fired_this_cast = true;
            trigger_spawn = true;
            self.cooldown_remaining = self.data.cooldown;
        }
        if self.cast_elapsed >= self.data.total_cast_time() {
            self.casting = false;
            self.cast_elapsed = 0.0;
        }
        trigger_spawn
    }

    pub fn cooldown_fraction(&self) -> f32 {
        if self.data.cooldown <= 0.0 {
            0.0
        } else {
            (self.cooldown_remaining / self.data.cooldown).clamp(0.0, 1.0)
        }
    }
}

/// Vampire `ProjectM.Blood` pool state (liters 0..=10.0, quality 0..=100%, passive drain).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BloodPool {
    pub value: f32,
    pub max_value: f32,
    pub quality: f32,
    pub drain_per_second: f32,
}

impl Default for BloodPool {
    fn default() -> Self {
        Self {
            value: 8.0,
            max_value: 10.0,
            quality: 50.0,
            drain_per_second: 0.0085,
        }
    }
}

impl BloodPool {
    pub fn step(&mut self, dt: f32) {
        if dt.is_finite() && dt > 0.0 {
            self.value = (self.value - self.drain_per_second * dt).clamp(0.0, self.max_value);
        }
    }

    pub fn feed(&mut self, amount: f32, source_quality: f32) {
        if amount > 0.0 {
            self.value = (self.value + amount).clamp(0.0, self.max_value);
            self.quality = source_quality.clamp(0.0, 100.0);
        }
    }

    pub fn fraction(&self) -> f32 {
        if self.max_value <= 0.0 {
            0.0
        } else {
            (self.value / self.max_value).clamp(0.0, 1.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ability_cast_time_matches_ghidra_0x187bf8b00_and_blood_drains() {
        let mut slot = AbilitySlotState::new(0.4, 0.2, 5.0);
        assert!((slot.data.total_cast_time() - 0.6).abs() < 1e-6);
        assert!(slot.try_begin_cast());
        assert!(!slot.step(0.2));
        assert!(slot.step(0.25)); // crosses cast_time = 0.4 -> spawns Shadowbolt!
        assert!(slot.casting); // still in post_cast_time recovery
        assert!(!slot.step(0.2)); // crosses total_cast_time = 0.6 -> finishes
        assert!(!slot.casting);
        assert!(slot.cooldown_remaining > 4.5);

        let mut blood = BloodPool::default();
        blood.step(100.0);
        assert!(blood.value < 8.0);
        blood.feed(3.0, 96.0);
        assert_eq!(blood.quality, 96.0);
    }
}
