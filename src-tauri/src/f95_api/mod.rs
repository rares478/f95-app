//! Local f95-api HTTP integration (flagged behind `USE_F95_API`).
#![allow(dead_code)] // wired by later tasks (command branching)

pub mod client;
pub mod config;
pub mod error_map;
pub mod process;
