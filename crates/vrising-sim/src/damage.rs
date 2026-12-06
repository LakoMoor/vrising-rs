//! 1:1 `ProjectM.Health`, `ProjectM.UnitStats`, and `DealDamageSystem.DealDamage`.
//!
//! Pinned server metadata v31 layouts:
//! - `ProjectM.Health` (32 bytes): `MaxHealth` @ 0, `TimeOfDeath` @ 8, `Value` @ 16,
//!   `MaxRecoveryHealth` @ 20, `IsDead` @ 24.
//! - `ProjectM.UnitStats` (60 bytes): `PhysicalPower` @ 0, `SpellPower` @ 4,
//!   `PhysicalResistance` @ 16, `SpellResistance` @ 20, `FireResistance` @ 24,
//!   `DamageReduction` @ 40.
//! - Ghidra server VAs:
//!   - `DealDamageSystem.DealDamage` = `0x186702f20`
//!   - `DealDamageSystem.ShouldTakeDamage` = `0x186704f50`
//!   - `DealDamageSystem.GetDamage` = `0x1867057b0`
//!     - Selects `PhysicalPower` (`MainType != 1`) or `SpellPower` (`MainType == 1`)
//!     - Resistance factor: `(1.0 - clamp(res, 0.0, 1.0)) - clamp(damage_reduction, 0.0, 1.0)`

use anyhow::{ensure, Result};

pub const HEALTH_NAME: &str = "ProjectM.Health";
pub const HEALTH_SIZE: usize = 32;

pub const UNIT_STATS_NAME: &str = "ProjectM.UnitStats";
pub const UNIT_STATS_SIZE: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Health {
    pub max_health: f32,
    pub time_of_death: f64,
    pub value: f32,
    pub max_recovery_health: f32,
    pub is_dead: bool,
}

impl Health {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() == HEALTH_SIZE, "invalid Health size");
        Ok(Self {
            max_health: f32::from_le_bytes(bytes[0..4].try_into()?),
            time_of_death: f64::from_le_bytes(bytes[8..16].try_into()?),
            value: f32::from_le_bytes(bytes[16..20].try_into()?),
            max_recovery_health: f32::from_le_bytes(bytes[20..24].try_into()?),
            is_dead: bytes[24] != 0,
        })
    }

    pub fn write_to(&self, bytes: &mut [u8]) -> Result<()> {
        ensure!(bytes.len() == HEALTH_SIZE, "invalid Health size");
        bytes[0..4].copy_from_slice(&self.max_health.to_le_bytes());
        bytes[8..16].copy_from_slice(&self.time_of_death.to_le_bytes());
        bytes[16..20].copy_from_slice(&self.value.to_le_bytes());
        bytes[20..24].copy_from_slice(&self.max_recovery_health.to_le_bytes());
        bytes[24] = u8::from(self.is_dead);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UnitStats {
    pub physical_power: f32,
    pub spell_power: f32,
    pub physical_resistance: f32,
    pub spell_resistance: f32,
    pub fire_resistance: f32,
    pub damage_reduction: f32,
}

impl UnitStats {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() == UNIT_STATS_SIZE, "invalid UnitStats size");
        let f = |o: usize| -> Result<f32> { Ok(f32::from_le_bytes(bytes[o..o + 4].try_into()?)) };
        Ok(Self {
            physical_power: f(0)?,
            spell_power: f(4)?,
            physical_resistance: f(16)?,
            spell_resistance: f(20)?,
            fire_resistance: f(24)?,
            damage_reduction: f(40)?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DamageKind {
    Physical,
    Spell,
    Fire,
    True,
}

pub fn deal_damage(
    target_health: &mut Health,
    target_stats: &UnitStats,
    attacker_stats: &UnitStats,
    raw_damage: f32,
    kind: DamageKind,
    world_time: f64,
) -> f32 {
    if target_health.is_dead || !raw_damage.is_finite() || raw_damage <= 0.0 {
        return 0.0;
    }
    let (power, res) = match kind {
        DamageKind::Physical => (
            attacker_stats.physical_power,
            target_stats.physical_resistance,
        ),
        DamageKind::Spell => (attacker_stats.spell_power, target_stats.spell_resistance),
        DamageKind::Fire => (attacker_stats.spell_power, target_stats.fire_resistance),
        DamageKind::True => (1.0, 0.0),
    };
    let scaled = raw_damage * power.max(0.0);
    // Exact `DealDamageSystem.GetDamage` (0x1867057b0, lines 709-769):
    // `fVar40 = (1.0 - clamp(res, 0.0, 1.0)) - clamp(damage_reduction, 0.0, 1.0)`.
    let res_clamped = if res.is_finite() {
        res.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let dr_clamped = if target_stats.damage_reduction.is_finite() {
        target_stats.damage_reduction.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let mitigation = ((1.0 - res_clamped) - dr_clamped).max(0.0);
    let dealt = (scaled * mitigation).max(0.0);
    let before = target_health.value;
    target_health.value = (before - dealt).clamp(0.0, target_health.max_health.max(0.0));
    let actual = before - target_health.value;
    if target_health.value <= 0.0 {
        target_health.is_dead = true;
        target_health.time_of_death = world_time;
    }
    actual
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_layout_round_trip_and_damage_kill() -> Result<()> {
        let mut h = Health {
            max_health: 100.0,
            time_of_death: 0.0,
            value: 100.0,
            max_recovery_health: 100.0,
            is_dead: false,
        };
        let mut buf = [0u8; HEALTH_SIZE];
        h.write_to(&mut buf)?;
        assert_eq!(Health::from_bytes(&buf)?, h);

        let atk = UnitStats {
            physical_power: 1.5,
            ..Default::default()
        };
        let def = UnitStats {
            physical_resistance: 0.2,
            ..Default::default()
        };
        let d = deal_damage(&mut h, &def, &atk, 100.0, DamageKind::Physical, 42.0);
        assert!((d - 100.0).abs() < 1e-4);
        assert!(h.is_dead);
        assert_eq!(h.time_of_death, 42.0);

        // Verify exact Ghidra 0x1867057b0 subtractive mitigation:
        // (1.0 - clamp(res, 0, 1)) - clamp(dr, 0, 1)
        let mut h2 = Health {
            max_health: 200.0,
            time_of_death: 0.0,
            value: 200.0,
            max_recovery_health: 200.0,
            is_dead: false,
        };
        let def2 = UnitStats {
            physical_resistance: 0.25,
            damage_reduction: 0.25,
            ..Default::default()
        };
        let atk2 = UnitStats {
            physical_power: 1.0,
            ..Default::default()
        };
        let d2 = deal_damage(&mut h2, &def2, &atk2, 100.0, DamageKind::Physical, 10.0);
        assert!((d2 - 50.0).abs() < 1e-4);
        assert!(!h2.is_dead);
        Ok(())
    }
}
