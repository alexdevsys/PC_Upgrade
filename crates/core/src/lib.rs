//! Domain model shared by every PC_Upgrade crate.
//!
//! `core` knows nothing about Windows (ARCHITECTURE §1): it defines the data
//! types, the read-only backend traits and the error type. Real and simulated
//! backends live in `sys-windows` and `sys-fake`.

#![forbid(unsafe_code)]

pub mod action;
pub mod advice;
mod backend;
pub mod batch;
pub mod broker;
pub mod cleanup;
pub mod diagnose;
pub mod disk;
mod error;
pub mod group;
pub mod inventory;
pub mod journal;
pub mod kb;
pub mod known;
mod mode;
pub mod perf;
pub mod scan;
mod system;
pub mod time;
pub mod treemap;

pub use backend::Backend;
pub use error::SysError;
pub use mode::Mode;
pub use system::{ChassisKind, SystemInfo, SystemInfoSource, UiLanguage};
