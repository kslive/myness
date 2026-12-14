//! The Bridge app and the explicitly enabled local host share the same
//! window policy, capture path and input handling.
mod aperture;
mod capture;
pub mod catalog;
mod input;
pub mod probe;
mod session;
pub use session::{process, Origin};
