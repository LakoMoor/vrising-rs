//! 1:1 `ProjectM.ServerTime` and `ProjectM.Age` / `ProjectM.AgeSystem` progression.
//!
//! Layout evidence (pinned `VRising_Server` metadata v31, SHA256 `80ec8216...`):
//! - `ProjectM.ServerTime` (24 bytes):
//!   - `TimeOnServer: f64` @ 0
//!   - `ServerFrame: i64` @ 8 (or `FrameTime: f64` / `DeltaTime: f32` @ 16)
//! - `ProjectM.Age` (4 bytes): `Value: f32` @ 0
//! - `ProjectM.AgeSystem.OnUpdate` (server VA `0x1881db650`)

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
}
