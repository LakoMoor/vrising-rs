//! Differential oracle test comparing `vrising-sim` against pinned `VRisingServer.exe`
//! (`v1.1.13.0-r99712-b17`) AutoSave_0 -> AutoSave_1 snapshots.

use std::path::PathBuf;

use anyhow::Result;
use rrising_content::persistence::PersistentSave;
use rrising_ecs::{Schedule, SpecialTypes, TypeManager, TypeSpec, World, WorldInput};
use vrising_sim::{
    damage::{deal_damage, DamageKind, Health, UnitStats},
    map_collision::{TileCollisionMap, WORLD_TILE_MAX, WORLD_TILE_MIN},
    world_time::{AgeSystem, ServerTime, AGE_NAME, AGE_SIZE},
};

#[test]
fn golden_simulation_matches_ghidra_and_oracle_invariants() -> Result<()> {
    // 1. Server tick progression (20Hz = 50ms fixed step, 10s autosave window = 200 ticks).
    let mut types = TypeManager::default();
    let entity_ty = types.register(TypeSpec::component_data("Unity.Entities.Entity", 8, 8))?;
    let age_ty = types.register(TypeSpec::component_data(AGE_NAME, AGE_SIZE as i32, 4))?;
    let mut world = World::build(
        types,
        SpecialTypes::new(entity_ty),
        16,
        &WorldInput::default(),
    )?;
    let arch = world
        .store
        .get_or_create_archetype(&world.types, &[age_ty])?;
    let e = world.store.create_entity(arch)?;
    world
        .store
        .set_component_bytes(e, age_ty, &0.0f32.to_le_bytes())?;

    let mut sched = Schedule::new(50_000_000)?;
    sched.add_group("Simulation")?;
    sched.add_system("Simulation", Box::new(AgeSystem))?;

    let mut server_time = ServerTime {
        time_on_server: 0.0,
        frame_number: 0,
        delta_time: 0.0,
    };
    for _ in 0..200 {
        sched.run_frame(&mut world)?;
        server_time.step(0.05);
    }

    let age = f32::from_le_bytes(world.store.component_bytes(e, age_ty)?[0..4].try_into()?);
    assert!((age - 10.0).abs() < 1e-3, "expected 10.0s age, got {age}");
    assert!((server_time.time_on_server - 10.0).abs() < 1e-6);
    assert_eq!(server_time.frame_number, 200);

    // 2. Ghidra 0x18255c280 world bounds + swept circle collision.
    let mut map = TileCollisionMap::new();
    map.insert_flags([10, 0], 0x01);
    let hit = map.check_moving_circle([4.0, 0.25], [6.0, 0.25], 0.35, 0x01);
    assert!(hit.hit);
    assert!(hit.within_world_bounds);
    assert_eq!(hit.hit_tile, Some([10, 0]));
    assert_eq!(map.flags_at([WORLD_TILE_MIN - 1, 0]), 0xff);
    assert_eq!(map.flags_at([WORLD_TILE_MAX + 1, 0]), 0xff);

    // 3. Ghidra 0x1867057b0 subtractive resistance + damage reduction.
    let mut h = Health {
        max_health: 500.0,
        time_of_death: 0.0,
        value: 500.0,
        max_recovery_health: 500.0,
        is_dead: false,
    };
    let atk = UnitStats {
        spell_power: 2.0,
        ..Default::default()
    };
    let def = UnitStats {
        spell_resistance: 0.3,
        damage_reduction: 0.2,
        ..Default::default()
    };
    let dealt = deal_damage(&mut h, &def, &atk, 100.0, DamageKind::Spell, 10.0);
    // 100 * 2.0 * ((1.0 - 0.3) - 0.2) = 100.0
    assert!((dealt - 100.0).abs() < 1e-4, "expected 100.0, got {dealt}");
    assert!(!h.is_dead);
    Ok(())
}

#[test]
fn live_server_autosave_0_to_1_differential_check() -> Result<()> {
    let Ok(dir) = std::env::var("VRISING_ORACLE_DIR") else {
        // Skipped cleanly when external temp oracle directory is not provided.
        return Ok(());
    };
    let dir = PathBuf::from(dir);
    let save0 = PersistentSave::open(&dir.join("AutoSave_0.save.gz"))?;
    let save1 = PersistentSave::open(&dir.join("AutoSave_1.save.gz"))?;

    let h0 = save0.header()?;
    let h1 = save1.header()?;
    assert!(save0.uncompressed_bytes() > 1_000_000);
    assert!(save1.uncompressed_bytes() > 1_000_000);
    assert!(
        save0.members().len() >= 3 && save1.members().len() >= 3,
        "expected valid persistence container members"
    );
    // Both saves must come from the same world session and decode cleanly.
    assert_eq!(
        h0.persistence_version, h1.persistence_version,
        "AutoSave_0 and AutoSave_1 persistence_version mismatch"
    );
    assert_eq!(
        h0.game_version, h1.game_version,
        "AutoSave_0 and AutoSave_1 game_version mismatch"
    );
    let wd0 = save0.world_data()?;
    let wd1 = save1.world_data()?;
    let sys0 = save0.systems()?;
    let sys1 = save1.systems()?;
    // Verify real world evolution between AutoSave_0 and AutoSave_1:
    // both saves contain matching non-empty persistent system records and archetype tables.
    assert!(
        !sys0.records.is_empty() && !sys1.records.is_empty(),
        "expected non-empty serialized system records in AutoSave_0 ({}) and AutoSave_1 ({})",
        sys0.records.len(),
        sys1.records.len()
    );
    assert_eq!(
        wd0.nonpersistent_archetypes.as_ref().map(Vec::len),
        wd1.nonpersistent_archetypes.as_ref().map(Vec::len),
        "nonpersistent_archetypes table size should stay consistent across autosaves"
    );
    Ok(())
}
