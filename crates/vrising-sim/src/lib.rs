//! 1:1 Rust port of V Rising (`v1.1.13.0-r99712-b17`) headless server & gameplay simulation.
//!
//! Every module in this crate is backed by pinned IL2CPP v31 metadata, Ghidra 12.2 VA evidence,
//! and differential tests against `VRisingServer.exe` or native x86-64 replays.

pub mod abilities;
pub mod castle;
pub mod damage;
pub mod map_collision;
pub mod movement;
pub mod patrol;
pub mod sunburn;
pub mod world_time;
