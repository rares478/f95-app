//! Local f95-api HTTP integration (flagged behind `USE_F95_API`).
#![allow(dead_code)] // some helpers reserved for later command branching tasks

pub mod client;
pub mod config;
pub mod error_map;
pub mod game;
pub mod methods;
pub mod process;
