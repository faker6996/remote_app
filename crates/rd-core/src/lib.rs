//! Types shared by all crates: domain models, errors, ports to the operating system, and the
//! protocol spoken between two devices.

pub mod domain;

pub use domain::{error::*, models::*, ports::*, protocol::*};
