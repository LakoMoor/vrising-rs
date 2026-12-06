# `vrising-rs` — True 1:1 Rust Port of V Rising

[![GitHub Pages](https://img.shields.io/badge/Live%20Showcase-lakomoor.github.io%2Fvrising--rs-c91e2e?style=for-the-badge)](https://lakomoor.github.io/vrising-rs/)
[![Rust 1.99](https://img.shields.io/badge/Rust-1.99%20%7C%20wgpu%2030-e6c281?style=for-the-badge)](https://www.rust-lang.org/)

A clean-slate **1:1 Rust port of V Rising (`v1.1.13.0-r99712-b17`)** reverse-engineered from the pinned Unity DOTS / IL2CPP client & server binaries via **Ghidra 12.2**, **Unity Canvas (`26fae5e0b4c6a9c2db14710268c2d097`)** sprite extraction, and live `VRisingServer.exe` differential oracles.

👉 **Full Visual Showcase & Gallery:** **[https://lakomoor.github.io/vrising-rs/](https://lakomoor.github.io/vrising-rs/)**

![vrising-rs 1:1 Master Showcase](docs/media/master_showcase.gif)

## Highlights
- **1:1 Graphics (`wgpu 30`):** Cook-Torrance GGX PBR, ACES Filmic tone-mapping, 2048×2048 3×3 PCF soft shadows, gothic atmospheric fog, foliage wind sway, additive VFX, and 4 simultaneous dynamic point lights.
- **1:1 Unity Canvas UI:** Real extracted sprites for the Blood Pool Globe, curved Health Bar, 8-slot Ability Bar, live 256×256 top-down orthographic 3D Minimap, V Blood Boss Tracker (`K`) with real boss portraits, Full-Screen World Map (`M`), Inventory (`Tab`), Blood Spellbook (`J`), Castle Heart (`H`), and floating combat damage numbers.
- **1:1 Skeletal Animations & Gameplay:** Multi-clip `AnimState` (`Idle`, `Run`, `Cast`, `Death`) for Vampire (with `SkinnedMeshRenderer` hair & 3D sword), Wolf, and Skeleton Mage; Wolf Form shapeshifting (`V`); glowing 3D Castle Heart placement (`B`).
- **1:1 Simulation (`vrising-sim`):** Ghidra-verified `DayNightCycle`, `TileMapCollisionMath.CheckMovingCircle`, `GameplayInputSystem.GetMovement`, `DealDamageSystem`, `MovePatrolJob`, `AbilityCastTimeData`, and `CastleHeartHelpers`, verified by 10/10 unit & live server `AutoSave_0 → AutoSave_1` differential tests.

## Quick Start
```powershell
cargo test --workspace
cargo run --release --bin vrising-client -- --play
```

*(Requires a local Steam installation of V Rising for original `StreamingAssets/ContentArchives` & `EntityScenes`; no game binaries or copyrighted assets are included in this repository.)*
