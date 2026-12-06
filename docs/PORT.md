# PORT.md — V Rising 1:1 Rust Port (`vrising-rs`)

## 1. Source
- Origin: `e:\Games\steamapps\common\VRising` (`VRising: v1.1.13.0-r99712-b17`, 202605251526)
- Language(s): Unity DOTS / IL2CPP (C# -> C++ -> x86-64 `GameAssembly.dll`, metadata v31)
- Pinned SHA-256 hashes:
  - Server `VRising_Server/GameAssembly.dll`: `41ba4eb27c53dd9dc1a3d3337a2c8550b8386421361792ee6ac159ef00ff0ac7`
  - Server `VRisingServer_Data/il2cpp_data/Metadata/global-metadata.dat`: `80ec821655b86d5a891c0268e3b10891de810535a099cbed8a45bfc647141bb5`
  - Client `GameAssembly.dll`: `a23f36d5b5b0e393fb77dc0680a9600016173fea6c0590bf2634f732862b0a56`
  - Client `VRising_Data/il2cpp_data/Metadata/global-metadata.dat`: `b8f9f76ffb72a0c77079082aac8eb78da839094e9d090e8461b49230e8831271`
- Platform targets: Windows desktop (`x86_64-pc-windows-msvc`), headless server simulation first (M0–M1), then `wgpu` client (M2–M3).
- Fidelity goal: `[x] behavior-exact (tolerance)` / bit-exact on deterministic ECS integer/state-hash transitions, verified against `VRisingServer.exe` and x86-64 replay oracles.

## 2. Scope
- In scope:
  - M0: IL2CPP v31 RVA resolver, Ghidra 12.2 headless decompilation pipeline, `VRisingServer.exe` differential save-tick oracle.
  - M1: 1:1 headless server simulation (`world_time`, `age`, `map_collision`, `damage`, `movement`, `patrol`, `spawns`, `inventory`, `castle`).
  - M2–M3: `wgpu` + `winit` client integrated directly onto `vrising-sim`.
- Out of scope / dropped:
  - Unity Editor authoring code, Steamworks DRM / EOS matchmaking (replace with clean local/LAN transport in M3+).

## 3. Module Map (Original -> Rust)
| Source module | Rust crate::module | Strategy | Status |
|---|---|---|---|
| `Unity.Mathematics` | `rrising-math` | reused verified | done |
| `Unity.Entities` (chunks/archetypes/schedule) | `rrising-ecs` | reused verified | done |
| `.entities` / `.entityheader` / `ContentArchives` / `TileBlob` | `rrising-content` | reused verified | done |
| `ProjectM.ServerTime` / `ProjectM.DayNightCycle` / `ProjectM.AgeSystem` | `vrising-sim::world_time` | rewrite 1:1 | done (Ghidra `0x1878741e0..3f0`) |
| `ProjectM.Tiles.TileMapCollisionMath` | `vrising-sim::map_collision` | rewrite 1:1 | done (Ghidra `0x18255c280`) |
| `ProjectM.Gameplay.Systems.DealDamageSystem` | `vrising-sim::damage` | rewrite 1:1 | done (Ghidra `0x186702f20`, `0x1867057b0`) |
| `ProjectM.GameplayInputSystem` / `CommandUtility.DoMovement` | `vrising-sim::movement` | rewrite 1:1 | done (Ghidra `0x187e54cf0`, `0x1883acd50`) |
| `ProjectM.MovePatrolJob` / `SpellProjectile` | `vrising-sim::patrol` | rewrite 1:1 | done (Ghidra `0x1863e68e0`) |
| `wgpu` Visual Client & PNG/GIF Capture Harness | `vrising-client` | clean-slate | done (M1–M3 PNG+GIF verified) |
| `ProjectM.CastleHeartHelpers` / `PersistenceV2` | `vrising-sim::castle` | rewrite 1:1 | pending (Phase 4) |

## 4. Dependency Map
| Source dep | Rust replacement | Why / risk |
|---|---|---|
| Unity DOTS / Burst | `rrising-ecs` + `rrising-math` | Deterministic Rust chunk store; no Burst SIMD UB |
| Unity AssetBundles / Scene serialization | `rrising-content` + `unity-formats` | Verified across all 4409 archives & 218 entity headers |
| Unity HDRP / SRP | `wgpu` 30 + `winit` 0.30 (M2+) | Cross-platform GPU rendering with offscreen readback |

## 5. Hard Problems
| Problem | Chosen approach | Alternatives |
|---|---|---|
| No C# source (IL2CPP native binary) | Ghidra 12.2 headless decompilation + IL2CPP v31 RVA lookup + `VRisingServer.exe` differential save-tick oracle | Manual assembly reading |
| Float/RNG determinism | Explicit `f32`/`f64`, `BTreeMap` iteration, exact op order without fast-math | Loose tolerances (rejected) |
| Large ECS world state | Chunk-level component byte-layout parity against pinned `TypeLayouts` | Struct re-modeling (rejected) |

## 6. Golden Tests
| Case | How the original produces it | Output file | Tolerance | Port status |
|---|---|---|---|---|
| `server_autosave_0_to_1` | `VRisingServer.exe` headless launch (`AutoSave_0` -> `AutoSave_1`, 2653 chunks, 35.98 MB uncompressed) via `tools/server_oracle.py` | `crates/vrising-sim/tests/server_oracle_diff.rs` | exact header + `1e-3` float | passing (M0 verified) |
| `check_moving_circle` | Server Ghidra `0x187956d70` -> `0x18255c280` & `0x187956e60` -> `0x18255c9f0` (`0..=0x31ff` bounds, `((tile - 6400) * 0.5)`) | `crates/vrising-sim/src/map_collision.rs` | `1e-5` | passing |
| `deal_damage` | Server Ghidra `0x186702f20`, `ShouldTakeDamage` `0x186704f50`, `GetDamage` `0x1867057b0` (`(1 - clamp(res,0,1)) - clamp(dr,0,1)`) | `crates/vrising-sim/src/damage.rs` | `1e-4` | passing |

## 7. Milestones
- [x] M0 builds + golden harness runs against ORIGINAL (`VRisingServer.exe` + Ghidra 12.2)
- [x] M1 core logic ported in `vrising-sim` (`world_time`, `DayNightCycle`, `map_collision`, `damage`, `movement`, `patrol`) + 8/8 tests green
- [x] M2 window/offscreen `wgpu` client (`vrising-client`) renders real UnityFS world + skinned Vampire + 1:1 Day/Night & Movement & Combat PNG/GIF proofs
- [ ] M3 interactive `--play` loop, Castle Heart (`0x18825a930`), full persistence save/load
- [ ] M4 perf >= original (or documented), clippy clean, README

## 8. Decision Log
- 2026-12-06 — Created clean-slate `vrising-rs` workspace reusing only verified leaf crates (`rrising-math`, `rrising-ecs`, `rrising-content`) and building `vrising-sim` 1:1 from Ghidra 12.2 + `VRisingServer.exe` differential oracles.
- 2026-12-06 — Verified Ghidra 12.2 headless pipeline on pinned `VRising_Server/GameAssembly.dll` (saved reusable project in `%TEMP%\vrising-rs-ghidra\VRisingServer`). Recovered exact `CheckMovingCircle` (`0x18255c280`) world bounds (`0..=0x31ff` / `12800x12800`) and `DealDamageSystem.GetDamage` (`0x1867057b0`) linear subtractive mitigation `(1.0 - clamp(res, 0.0, 1.0)) - clamp(damage_reduction, 0.0, 1.0)`.
- 2026-12-06 — Ran `tools/server_oracle.py` against pinned `VRisingServer.exe` (startup 14.022s, captured `AutoSave_0.save.gz` -> `AutoSave_1.save.gz`, 2,653 persistent chunks) and passed `server_oracle_diff` integration tests (`cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test --workspace` 5/5 green).
