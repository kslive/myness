//! Shared Noise identity and Bonjour service identifiers. Storage is platform-specific.
use crate::invalid;
use sha2::{Digest, Sha256};
use std::io;
use zeroize::Zeroizing;

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}
pub fn pin_id(key: &str) -> String {
    hex(&Sha256::digest(key.as_bytes())[..10])
}
pub fn valid_key(key: &str) -> bool {
    key.len() == 64 && key.as_bytes().iter().all(|b| b.is_ascii_hexdigit())
}
pub struct Identity {
    pub(crate) private: Zeroizing<[u8; 32]>,
    pub public: String,
}
impl Identity {
    pub fn generate() -> io::Result<Self> {
        let pair = crate::secure::builder()?
            .generate_keypair()
            .map_err(|_| invalid("Не удалось создать ключ"))?;
        let mut private = Zeroizing::new([0u8; 32]);
        private.copy_from_slice(&pair.private);
        Ok(Self {
            private,
            public: hex(&pair.public),
        })
    }
}
