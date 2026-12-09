//! Hash builders for internal integer and pointer keys.
use std::hash::{BuildHasher, DefaultHasher, Hasher, RandomState};

#[derive(Default)]
pub struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }
    fn write_u64(&mut self, x: u64) {
        let h = (self.0 ^ x ^ (x >> 32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = h ^ (h >> 29);
    }
    fn write_usize(&mut self, x: usize) {
        self.write_u64(x as u64);
    }
    fn write_u32(&mut self, x: u32) {
        self.write_u64(u64::from(x));
    }
    fn write_u8(&mut self, x: u8) {
        self.write_u64(u64::from(x));
    }
}

/// Select once at map creation, including the original randomized hasher for A/B runs.
#[derive(Clone)]
pub enum KeyBuild {
    Fast,
    Standard(RandomState),
}

impl KeyBuild {
    pub fn new(fast: bool) -> Self {
        if fast {
            Self::Fast
        } else {
            Self::Standard(RandomState::new())
        }
    }
}

pub enum KeyState {
    Fast(KeyHasher),
    Standard(DefaultHasher),
}

macro_rules! forward {
    ($method:ident, $ty:ty) => {
        fn $method(&mut self, x: $ty) {
            match self {
                Self::Fast(h) => h.$method(x),
                Self::Standard(h) => h.$method(x),
            }
        }
    };
}
impl Hasher for KeyState {
    fn finish(&self) -> u64 {
        match self {
            Self::Fast(h) => h.finish(),
            Self::Standard(h) => h.finish(),
        }
    }
    forward!(write, &[u8]);
    forward!(write_usize, usize);
    forward!(write_u64, u64);
    forward!(write_u32, u32);
    forward!(write_u8, u8);
}

impl BuildHasher for KeyBuild {
    type Hasher = KeyState;
    fn build_hasher(&self) -> KeyState {
        match self {
            Self::Fast => KeyState::Fast(KeyHasher::default()),
            Self::Standard(s) => KeyState::Standard(s.build_hasher()),
        }
    }
}
