//! The Android viewer shares the Mac's pairing, Noise transport and packet bounds.
//! Device storage, discovery and rendering belong to the Android application.
#[path = "../../../src/identity.rs"]
pub mod peers;
#[path = "../../../src/secure.rs"]
pub mod secure;
#[path = "../../../src/wire.rs"]
pub mod wire;

pub fn invalid(msg: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, msg.to_owned())
}
mod link;
