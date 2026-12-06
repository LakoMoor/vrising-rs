//! 1:1 Vampire Sunlight Exposure & Shadow Shelter simulation
//! grounded in `ProjectM.TakeDamageInSunSystem_Shared.TakeSunDamage` (VA `0x187eb4100`)
//! and `ProjectM.DayNightCycle` (`0x1878741e0..3f0`).

use crate::{
    damage::{deal_damage, DamageKind, Health, UnitStats},
    world_time::{DayNightCycle, TimeOfDay},
};

/// Vampire solar exposure state & progressive sunburn damage.
#[derive(Clone, Copy, Debug)]
pub struct SunExposure {
    /// Accumulated exposure in `[0.0, 1.0]`. Reaching `1.0` triggers scorching solar ticks.
    pub exposure: f32,
    /// Seconds of open-sun exposure before full combustion (`V Rising` ~2.5s).
    pub charge_seconds: f32,
    /// Seconds to cool down in shadow or night (`V Rising` ~1.2s).
    pub cool_seconds: f32,
    /// True while standing in direct daytime sunlight (not sheltered by cliff/tree shadow).
    pub in_sunlight: bool,
    /// True when actively taking scorching sunlight damage.
    pub is_burning: bool,
    /// Tick accumulator for periodic sun damage bursts (every 0.5s while burning).
    pub burn_tick_acc: f32,
}

impl Default for SunExposure {
    fn default() -> Self {
        Self {
            exposure: 0.0,
            charge_seconds: 2.5,
            cool_seconds: 1.2,
            in_sunlight: false,
            is_burning: false,
            burn_tick_acc: 0.0,
        }
    }
}

impl SunExposure {
    /// Step solar exposure by `dt` seconds.
    /// `in_shadow` is true when sheltered by a cliff, tree canopy, or roof.
    /// Returns solar damage dealt on this step (`0.0` when sheltered, at night, or warming up).
    pub fn step(
        &mut self,
        cycle: &DayNightCycle,
        in_shadow: bool,
        dt: f32,
        health: &mut Health,
        stats: &UnitStats,
        now: f64,
    ) -> f32 {
        let is_day = cycle.time_of_day() == TimeOfDay::Day;
        self.in_sunlight = is_day && !in_shadow;

        if self.in_sunlight {
            self.exposure = (self.exposure + dt / self.charge_seconds.max(0.1)).min(1.0);
        } else {
            self.exposure = (self.exposure - dt / self.cool_seconds.max(0.1)).max(0.0);
        }

        self.is_burning = self.in_sunlight && self.exposure >= 0.99;
        if !self.is_burning {
            self.burn_tick_acc = 0.0;
            return 0.0;
        }

        self.burn_tick_acc += dt;
        let mut dealt = 0.0;
        while self.burn_tick_acc >= 0.5 {
            self.burn_tick_acc -= 0.5;
            // Sun damage ignores spell power and deals raw scorching damage scaled by resistance.
            let sun_attacker = UnitStats {
                spell_power: 1.0,
                ..Default::default()
            };
            dealt += deal_damage(health, stats, &sun_attacker, 18.0, DamageKind::Spell, now);
        }
        dealt
    }
}

/// Simple ray-against-cliff-rim shelter check for Silverlight Valley:
/// returns `true` when the vampire stands near the western/northern cliff shadow line.
pub fn is_sheltered_in_valley_shadow(pos_xz: [f32; 2], origin_xz: [f32; 2]) -> bool {
    let dx = pos_xz[0] - origin_xz[0];
    let dz = pos_xz[1] - origin_xz[1];
    // Cliff overhangs cast deep shade along the west/south-west rim (`dx < -2.6` or `dz > 2.4`).
    dx < -2.6 || dz > 2.4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sunburn_charges_in_daylight_and_cools_in_shadow_or_night() {
        let day_cycle = DayNightCycle {
            now: 560.0,
            ..Default::default()
        };
        let mut sun = SunExposure::default();
        let mut hp = Health {
            max_health: 350.0,
            value: 350.0,
            max_recovery_health: 350.0,
            time_of_death: 0.0,
            is_dead: false,
        };
        let stats = UnitStats::default();

        // 1. Standing in open daylight charges exposure and starts burning after 2.5s.
        let mut total_dmg = 0.0;
        for step in 0..40 {
            total_dmg += sun.step(&day_cycle, false, 0.1, &mut hp, &stats, step as f64 * 0.1);
        }
        assert!(sun.is_burning);
        assert!(total_dmg > 0.0, "expected sunburn damage in open daylight");
        assert!(hp.value < 350.0);

        // 2. Stepping into cliff shadow immediately stops burning and cools exposure to 0.
        for step in 0..20 {
            let d = sun.step(
                &day_cycle,
                true,
                0.1,
                &mut hp,
                &stats,
                4.0 + step as f64 * 0.1,
            );
            assert_eq!(d, 0.0);
        }
        assert!(!sun.is_burning);
        assert!(sun.exposure < 0.01);
    }
}
