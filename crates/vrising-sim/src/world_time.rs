//! 1:1 `ProjectM.ServerTime`, `ProjectM.DayNightCycle`, and `ProjectM.AgeSystem` progression.
//!
//! Layout & VA evidence (pinned `VRising_Server` metadata v31 + Ghidra 12.2):
//! - `ProjectM.ServerTime` (24 bytes): `TimeOnServer: f64` @ 0, `Frame: i64` @ 8, `DeltaTime: f32` @ 16
//! - `ProjectM.Age` (4 bytes): `Value: f32` @ 0
//! - `ProjectM.DayNightCycle` (`ProjectM.Shared.dll`):
//!   - `Now: f64` @ 0x00, `DayDurationInSeconds: f32` @ 0x14, `DayStartInSeconds: f32` @ 0x40,
//!     `DayLengthInSeconds: f32` @ 0x44, `NextBloodMoonDay: i32` @ 0x5c
//!   - `get_TimeSinceMidnight` (`0x1878741e0`), `get_TimeSinceDayStart` (`0x187874200`),
//!     `get_TimeOfDay` (`0x1878742f0`), `IsBloodMoonDay` (`0x1878743f0`)

use std::any::Any;

use anyhow::{ensure, Result};
use rrising_ecs::{ComponentType, EntityQuery, FrameContext, System, World};

pub const AGE_NAME: &str = "ProjectM.Age";
pub const AGE_SIZE: usize = 4;

pub const SERVER_TIME_NAME: &str = "ProjectM.ServerTime";
pub const SERVER_TIME_SIZE: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ServerTime {
    pub time_on_server: f64,
    pub frame_number: i64,
    pub delta_time: f32,
}

impl ServerTime {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        ensure!(
            bytes.len() == SERVER_TIME_SIZE,
            "expected {SERVER_TIME_SIZE} bytes for ServerTime, got {}",
            bytes.len()
        );
        Ok(Self {
            time_on_server: f64::from_le_bytes(bytes[0..8].try_into()?),
            frame_number: i64::from_le_bytes(bytes[8..16].try_into()?),
            delta_time: f32::from_le_bytes(bytes[16..20].try_into()?),
        })
    }

    pub fn write_to(&self, bytes: &mut [u8]) -> Result<()> {
        ensure!(
            bytes.len() == SERVER_TIME_SIZE,
            "expected {SERVER_TIME_SIZE} bytes for ServerTime, got {}",
            bytes.len()
        );
        bytes[0..8].copy_from_slice(&self.time_on_server.to_le_bytes());
        bytes[8..16].copy_from_slice(&self.frame_number.to_le_bytes());
        bytes[16..20].copy_from_slice(&self.delta_time.to_le_bytes());
        Ok(())
    }

    pub fn step(&mut self, dt_seconds: f64) {
        self.time_on_server += dt_seconds;
        self.frame_number += 1;
        self.delta_time = dt_seconds as f32;
    }
}

/// Exact `ProjectM.TimeOfDay` enum values recovered from `0x1878742f0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum TimeOfDay {
    Day = 1,
    Night = 2,
}

/// 1:1 `ProjectM.DayNightCycle` state and queries recovered from `ProjectM.Shared.dll`
/// (`0x1878741e0`, `0x187874200`, `0x1878742f0`, `0x1878743f0`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DayNightCycle {
    /// `@ 0x00`: elapsed world clock in seconds.
    pub now: f64,
    /// `@ 0x14`: full 24h cycle length in real seconds (default V Rising: 1080s = 18 min).
    pub day_duration_in_seconds: f32,
    /// `@ 0x40`: sunrise offset from midnight in seconds (default V Rising: 9h/24h = 405s).
    pub day_start_in_seconds: f32,
    /// `@ 0x44`: daylight span in seconds (default V Rising: 8h/24h = 360s, i.e. 09:00..17:00).
    pub day_length_in_seconds: f32,
    /// `@ 0x5c`: next blood moon day index.
    pub next_blood_moon_day: i32,
}

impl Default for DayNightCycle {
    fn default() -> Self {
        Self {
            now: 0.0,
            day_duration_in_seconds: 1080.0,
            day_start_in_seconds: 405.0,
            day_length_in_seconds: 360.0,
            next_blood_moon_day: 10,
        }
    }
}

impl DayNightCycle {
    pub fn step(&mut self, dt_seconds: f64) {
        self.now += dt_seconds;
    }

    /// Exact `get_TimeSinceMidnight` (`0x1878741e0`): `fmod(now, day_duration)`.
    pub fn time_since_midnight(&self) -> f32 {
        (self.now % self.day_duration_in_seconds as f64) as f32
    }

    /// Exact `get_TimeSinceDayStart` (`0x187874200`): `fmod(now - day_start, day_duration)`.
    pub fn time_since_day_start(&self) -> f32 {
        ((self.now - self.day_start_in_seconds as f64) % self.day_duration_in_seconds as f64) as f32
    }

    /// Exact `get_TimeOfDay` (`0x1878742f0`): Day (`1`) iff `day_start <= t < day_start + day_length`,
    /// otherwise Night (`2`).
    pub fn time_of_day(&self) -> TimeOfDay {
        let t = self.time_since_midnight();
        if self.day_start_in_seconds <= t {
            if self.day_length_in_seconds + self.day_start_in_seconds <= t {
                TimeOfDay::Night
            } else {
                TimeOfDay::Day
            }
        } else {
            TimeOfDay::Night
        }
    }

    pub fn current_day_index(&self) -> i32 {
        (self.now / self.day_duration_in_seconds as f64).floor() as i32
    }

    /// Exact `IsBloodMoonDay` (`0x1878743f0`).
    pub fn is_blood_moon_day(&self) -> bool {
        let day = self.current_day_index();
        let t = self.time_since_midnight();
        (day == self.next_blood_moon_day && self.day_start_in_seconds <= t)
            || (day - self.next_blood_moon_day == 1 && t <= self.day_start_in_seconds)
    }

    /// Normalized 0..1 hour-of-day and deterministic sun/moon directional light + ambient RGB.
    pub fn lighting_state(&self) -> ([f32; 4], [f32; 4]) {
        let dur = self.day_duration_in_seconds.max(1.0);
        let t = self.time_since_midnight().rem_euclid(dur);
        let phase = (t / dur) * std::f32::consts::TAU;
        // Midnight at phase=0 -> sun below horizon; noon at phase=PI -> sun high overhead.
        let sun_elev = -phase.cos();
        let azimuth = phase - std::f32::consts::FRAC_PI_2;
        let is_day = self.time_of_day() == TimeOfDay::Day;
        let blood_moon = !is_day && self.is_blood_moon_day();

        let dir_y = if is_day {
            sun_elev.max(0.18)
        } else {
            (-sun_elev).max(0.28)
        };
        let horiz = (1.0 - dir_y * dir_y).max(0.0).sqrt();
        let dir_strength = if blood_moon {
            0.65
        } else if is_day {
            0.95
        } else {
            0.35
        };
        let light_dir = [
            azimuth.cos() * horiz,
            dir_y,
            azimuth.sin() * horiz,
            dir_strength,
        ];

        let day_factor = ((sun_elev + 0.15) / 0.55).clamp(0.0, 1.0);
        let dawn_dusk = (1.0 - (day_factor * 2.0 - 1.0).abs()).powf(1.5);
        let ambient = if blood_moon {
            [0.32, 0.10, 0.14, 1.0]
        } else {
            let night = [0.11, 0.14, 0.24];
            let day = [0.46, 0.44, 0.40];
            let warm = [0.30, 0.16, 0.07];
            [
                night[0] + (day[0] - night[0]) * day_factor + warm[0] * dawn_dusk,
                night[1] + (day[1] - night[1]) * day_factor + warm[1] * dawn_dusk,
                night[2] + (day[2] - night[2]) * day_factor + warm[2] * dawn_dusk,
                1.0,
            ]
        };
        (light_dir, ambient)
    }
}

/// 1:1 `ProjectM.AgeSystem`: increments `ProjectM.Age.Value` by `dt` for every active entity.
#[derive(Debug, Default)]
pub struct AgeSystem;

impl System for AgeSystem {
    fn name(&self) -> &str {
        "AgeSystem"
    }

    fn update(&mut self, world: &mut World, ctx: &FrameContext) -> Result<()> {
        let dt = (ctx.delta_ns as f64 * 1e-9) as f32;
        if dt <= 0.0 {
            return Ok(());
        }
        let Some(age_ty) = world.types.type_index_of(AGE_NAME) else {
            return Ok(());
        };
        let q = EntityQuery::new(&[ComponentType::read_write(age_ty)]);
        for e in world.store.query_entities(&q)? {
            let cur = f32::from_le_bytes(world.store.component_bytes(e, age_ty)?[0..4].try_into()?);
            let next = cur + dt;
            world
                .store
                .set_component_bytes(e, age_ty, &next.to_le_bytes())?;
        }
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rrising_ecs::{Schedule, SpecialTypes, TypeManager, TypeSpec, WorldInput};

    #[test]
    fn age_system_matches_fixed_timestep_progression() -> Result<()> {
        let mut types = TypeManager::default();
        let entity_ty = types.register(TypeSpec::component_data("Unity.Entities.Entity", 8, 8))?;
        let age_ty = types.register(TypeSpec::component_data(AGE_NAME, AGE_SIZE as i32, 4))?;
        let mut world = World::build(
            types,
            SpecialTypes::new(entity_ty),
            8,
            &WorldInput::default(),
        )?;
        let arch = world
            .store
            .get_or_create_archetype(&world.types, &[age_ty])?;
        let e = world.store.create_entity(arch)?;
        world
            .store
            .set_component_bytes(e, age_ty, &1.0f32.to_le_bytes())?;

        let mut sched = Schedule::new(50_000_000)?; // 50ms = 20Hz server tick
        sched.add_group("Simulation")?;
        sched.add_system("Simulation", Box::new(AgeSystem))?;
        for _ in 0..20 {
            sched.run_frame(&mut world)?;
        }
        let val = f32::from_le_bytes(world.store.component_bytes(e, age_ty)?[0..4].try_into()?);
        assert!((val - 2.0).abs() < 1e-5, "expected 2.0, got {val}");
        Ok(())
    }

    #[test]
    fn day_night_cycle_matches_ghidra_transitions() {
        let mut cycle = DayNightCycle::default();
        assert_eq!(cycle.time_of_day(), TimeOfDay::Night);
        cycle.now = 404.9;
        assert_eq!(cycle.time_of_day(), TimeOfDay::Night);
        cycle.now = 405.0;
        assert_eq!(cycle.time_of_day(), TimeOfDay::Day);
        cycle.now = 764.9;
        assert_eq!(cycle.time_of_day(), TimeOfDay::Day);
        cycle.now = 765.0;
        assert_eq!(cycle.time_of_day(), TimeOfDay::Night);

        cycle.now = 10.0 * 1080.0 + 405.0;
        assert!(cycle.is_blood_moon_day());
        cycle.now = 11.0 * 1080.0 + 200.0;
        assert!(cycle.is_blood_moon_day());
        cycle.now = 11.0 * 1080.0 + 406.0;
        assert!(!cycle.is_blood_moon_day());
    }
}
