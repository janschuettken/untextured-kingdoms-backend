//! Schnelle Hashtabellen für die Spielwelt.
//!
//! Die Welt schlägt pro Takt hunderttausende Male Einträge nach Gebäude-/Einheiten-Id
//! nach. Der Standard-Hasher (SipHash) ist gegen absichtlich gewählte Schlüssel gehärtet,
//! dafür aber langsam; unsere Schlüssel sind eigene Ids und Koordinaten. Hier daher ein
//! einfacher Multiplikations-Hasher (wie FxHash aus dem Rust-Compiler).
//! Die Reihenfolge beim Durchlaufen war schon vorher zufällig, daran hängt nichts.

use std::hash::{BuildHasherDefault, Hasher};

pub type HashMap<K, V> = std::collections::HashMap<K, V, FastBuild>;
pub type HashSet<K> = std::collections::HashSet<K, FastBuild>;
pub type FastBuild = BuildHasherDefault<FastHasher>;

const SEED: u64 = 0xf135_7aea_2e62_a9c5;

#[derive(Default, Clone, Copy)]
pub struct FastHasher {
    hash: u64,
}

impl FastHasher {
    #[inline]
    fn add(&mut self, word: u64) {
        self.hash = (self.hash ^ word).wrapping_mul(SEED);
    }
}

impl Hasher for FastHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for c in &mut chunks {
            self.add(u64::from_le_bytes(c.try_into().unwrap()));
        }
        let rest = chunks.remainder();
        if !rest.is_empty() {
            let mut buf = [0u8; 8];
            buf[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(buf) ^ ((rest.len() as u64) << 59));
        }
    }
    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.add(i as u64);
    }
    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.add(i as u64);
    }
    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.add(i as u64);
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }
    #[inline]
    fn finish(&self) -> u64 {
        // hashbrown nimmt die obersten 7 Bit als Kennung und die untersten als Platz:
        // die oberen Bits nach unten mischen, damit beide gut verteilt sind.
        self.hash.rotate_left(26)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verteilt_kleine_ids() {
        let mut m: HashMap<u32, u32> = HashMap::default();
        for i in 0..10_000 {
            m.insert(i, i * 2);
        }
        assert!((0..10_000).all(|i| m[&i] == i * 2));
        let s: HashSet<(i64, i64)> = (0..100).flat_map(|x| (0..100).map(move |y| (x, y))).collect();
        assert_eq!(s.len(), 10_000);
    }
}
