//! Stable 128-bit fingerprints of model values (FNV-1a).

use std::hash::{Hash, Hasher};

pub struct Fnv(u128);

impl Default for Fnv {
    fn default() -> Self {
        Fnv(0x6c62_272e_07bb_0142_62b8_2175_6295_c58d)
    }
}

impl Hasher for Fnv {
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u128::from(*b);
            self.0 = self
                .0
                .wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
        }
    }
    fn finish(&self) -> u64 {
        self.0 as u64
    }
}

pub fn of<T: Hash + ?Sized>(v: &T) -> String {
    let mut h = Fnv::default();
    v.hash(&mut h);
    format!("{:032x}", h.0)
}
