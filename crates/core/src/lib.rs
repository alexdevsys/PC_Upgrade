//! Domain model shared by every PC_Upgrade crate.
//!
//! `core` knows nothing about Windows (ARCHITECTURE §1): it defines the data
//! types, the read-only backend traits and the error type. Real and simulated
//! backends live in `sys-windows` and `sys-fake`.

#![forbid(unsafe_code)]

mod backend;
mod error;
mod mode;
mod system;

pub use backend::Backend;
pub use error::SysError;
pub use mode::Mode;
pub use system::{ChassisKind, SystemInfo, SystemInfoSource, UiLanguage};
