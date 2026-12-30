//! Exact Minecraft 26.4.1 worldgen PRNGs: `Xoroshiro128++`, MD5-based `RandomSupport`,
//! `XoroshiroPositionalRandomFactory`, and 48-bit `LegacyRandomSource`.

use crate::seed::java_string_hash;

const GOLDEN_RATIO_64: u64 = 0x9E37_79B9_7F4A_7C15;
const SILVER_RATIO_64: u64 = 0x6A09_E667_F3BC_C909;

/// Stafford variant 13 bit-mixer (`RandomSupport.mixStafford13`).
#[inline]
pub fn mix_stafford13(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Upgrades a 64-bit world seed into a 128-bit Xoroshiro seed (`RandomSupport.upgradeSeedTo128bit`).
#[inline]
pub fn upgrade_seed_to_128bit(seed: i64) -> (u64, u64) {
    #[allow(clippy::cast_sign_loss)]
    let lo_unmixed = (seed as u64) ^ SILVER_RATIO_64;
    let hi_unmixed = lo_unmixed.wrapping_add(GOLDEN_RATIO_64);
    (mix_stafford13(lo_unmixed), mix_stafford13(hi_unmixed))
}

/// Computes `RandomSupport.seedFromHashOf(name)` using exact RFC 1321 MD5 (big-endian u64 pair).
pub fn seed_from_hash_of(name: &str) -> (u64, u64) {
    let digest = md5_digest(name.as_bytes());
    let lo = u64::from_be_bytes([
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
    ]);
    let hi = u64::from_be_bytes([
        digest[8], digest[9], digest[10], digest[11], digest[12], digest[13], digest[14],
        digest[15],
    ]);
    (lo, hi)
}

/// Compact, zero-dependency RFC 1321 MD5 digest matching `Hashing.md5().hashString(s, UTF_8)`.
#[allow(clippy::many_single_char_names, clippy::unreadable_literal)]
fn md5_digest(input: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];

    let mut msg = Vec::with_capacity(input.len() + 72);
    msg.extend_from_slice(input);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    let bit_len = (input.len() as u64).wrapping_mul(8);
    msg.extend_from_slice(&bit_len.to_le_bytes());

    let mut a0: u32 = 0x6745_2301;
    let mut b0: u32 = 0xefcd_ab89;
    let mut c0: u32 = 0x98ba_dcfe;
    let mut d0: u32 = 0x1032_5476;

    for chunk in msg.chunks_exact(64) {
        let mut m = [0u32; 16];
        for (i, word) in m.iter_mut().enumerate() {
            let o = i * 4;
            *word = u32::from_le_bytes([chunk[o], chunk[o + 1], chunk[o + 2], chunk[o + 3]]);
        }

        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(K[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}

/// Abstract Minecraft `RandomSource` interface needed by noise initializers.
pub trait McRandom {
    /// Returns a uniformly distributed `u64`.
    fn next_u64(&mut self) -> u64;
    /// Returns a uniformly distributed `i32` in `0..bound`.
    fn next_int_bound(&mut self, bound: i32) -> i32;
    /// Returns a uniformly distributed `f64` in `[0.0, 1.0)`.
    fn next_double(&mut self) -> f64;
    /// Forks a positional random factory (`forkPositional`).
    fn fork_positional(&mut self) -> PositionalRandom;
    /// Consumes `count` integers (`consumeCount`).
    fn consume_count(&mut self, count: usize);
}

/// Positional random factory (either Xoroshiro or Legacy).
#[derive(Debug, Clone, Copy)]
pub enum PositionalRandom {
    /// Xoroshiro128++ positional factory (`XoroshiroPositionalRandomFactory`).
    Xoroshiro {
        /// Low 64 bits of base seed.
        seed_lo: u64,
        /// High 64 bits of base seed.
        seed_hi: u64,
    },
    /// Legacy 48-bit LCG positional factory (`LegacyPositionalRandomFactory`).
    Legacy {
        /// Base 64-bit seed.
        seed: i64,
    },
}

impl PositionalRandom {
    /// Derives a child `RandomBox` from a string key (`fromHashOf`).
    pub fn from_hash_of(&self, name: &str) -> RandomBox {
        match *self {
            Self::Xoroshiro { seed_lo, seed_hi } => {
                let (h_lo, h_hi) = seed_from_hash_of(name);
                RandomBox::Xoroshiro(XoroshiroRandom::from_128(h_lo ^ seed_lo, h_hi ^ seed_hi))
            }
            Self::Legacy { seed } => {
                let hash = i64::from(java_string_hash(name));
                RandomBox::Legacy(LegacyRandom::new(hash ^ seed))
            }
        }
    }
}

/// Concrete enum wrapper over Minecraft's two worldgen PRNGs.
#[derive(Debug, Clone)]
pub enum RandomBox {
    /// Modern Xoroshiro128++ PRNG (Overworld).
    Xoroshiro(XoroshiroRandom),
    /// Legacy 48-bit Java LCG PRNG (Nether & End).
    Legacy(LegacyRandom),
}

impl McRandom for RandomBox {
    #[inline]
    fn next_u64(&mut self) -> u64 {
        match self {
            Self::Xoroshiro(r) => r.next_u64(),
            Self::Legacy(r) => r.next_u64(),
        }
    }

    #[inline]
    fn next_int_bound(&mut self, bound: i32) -> i32 {
        match self {
            Self::Xoroshiro(r) => r.next_int_bound(bound),
            Self::Legacy(r) => r.next_int_bound(bound),
        }
    }

    #[inline]
    fn next_double(&mut self) -> f64 {
        match self {
            Self::Xoroshiro(r) => r.next_double(),
            Self::Legacy(r) => r.next_double(),
        }
    }

    #[inline]
    fn fork_positional(&mut self) -> PositionalRandom {
        match self {
            Self::Xoroshiro(r) => r.fork_positional(),
            Self::Legacy(r) => r.fork_positional(),
        }
    }

    #[inline]
    fn consume_count(&mut self, count: usize) {
        match self {
            Self::Xoroshiro(r) => r.consume_count(count),
            Self::Legacy(r) => r.consume_count(count),
        }
    }
}

/// Exact `net.minecraft.world.level.levelgen.XoroshiroRandomSource`.
#[derive(Debug, Clone)]
pub struct XoroshiroRandom {
    s0: u64,
    s1: u64,
}

impl XoroshiroRandom {
    /// Creates a new `XoroshiroRandom` from a 64-bit world seed.
    pub fn from_seed(seed: i64) -> Self {
        let (lo, hi) = upgrade_seed_to_128bit(seed);
        Self::from_128(lo, hi)
    }

    /// Creates a new `XoroshiroRandom` from an explicit 128-bit state.
    pub fn from_128(mut lo: u64, mut hi: u64) -> Self {
        if (lo | hi) == 0 {
            lo = GOLDEN_RATIO_64;
            hi = SILVER_RATIO_64;
        }
        Self { s0: lo, s1: hi }
    }

    #[inline]
    fn next_bits(&mut self, bits: u32) -> u64 {
        self.next_u64() >> (64 - bits)
    }

    /// Generates a float in `[0.0, 1.0)` (`XoroshiroRandomSource.nextFloat()`).
    #[inline]
    #[allow(clippy::cast_precision_loss)]
    pub fn next_float(&mut self) -> f32 {
        (self.next_bits(24) as f32) * 5.960_464_5e-8_f32
    }

    /// Exact `WorldgenRandom(XoroshiroRandomSource).nextLong()` (`(nextInt() << 32) + nextInt()`),
    /// matching `cubiomes` `xNextLongJ`.
    #[inline]
    #[allow(clippy::cast_possible_truncation)]
    pub fn next_long_j(&mut self) -> i64 {
        let a = i64::from((self.next_u64() >> 32) as i32);
        let b = i64::from((self.next_u64() >> 32) as i32);
        (a << 32).wrapping_add(b)
    }

    /// Exact `WorldgenRandom(XoroshiroRandomSource).nextInt(bound)` via 31-bit `BaseRandomSource`,
    /// matching `cubiomes` `xNextIntJ`.
    ///
    /// # Panics
    ///
    /// Panics if `bound <= 0`.
    #[inline]
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    pub fn next_int_j(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "bound must be positive");
        let m = bound - 1;
        if (m & bound) == 0 {
            let x = i64::from(bound) * ((self.next_u64() >> 33) as i64);
            return (x >> 31) as i32;
        }
        loop {
            let bits = (self.next_u64() >> 33) as i32;
            let val = bits % bound;
            if bits.wrapping_sub(val).wrapping_add(m) >= 0 {
                return val;
            }
        }
    }
}

/// Computes `WorldgenRandom.setDecorationSeed(worldSeed, blockX, blockZ)` for MC 1.18–26.4.1
/// (`cubiomes` `getPopulationSeed`).
#[inline]
pub fn get_population_seed(world_seed: i64, block_x: i32, block_z: i32) -> i64 {
    let mut xr = XoroshiroRandom::from_seed(world_seed);
    let a = xr.next_long_j() | 1;
    let b = xr.next_long_j() | 1;
    (i64::from(block_x)
        .wrapping_mul(a)
        .wrapping_add(i64::from(block_z).wrapping_mul(b)))
        ^ world_seed
}

impl McRandom for XoroshiroRandom {
    #[inline]
    fn next_u64(&mut self) -> u64 {
        let s0 = self.s0;
        let mut s1 = self.s1;
        let result = s0.wrapping_add(s1).rotate_left(17).wrapping_add(s0);
        s1 ^= s0;
        self.s0 = s0.rotate_left(49) ^ s1 ^ (s1 << 21);
        self.s1 = s1.rotate_left(28);
        result
    }

    #[inline]
    fn next_int_bound(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "bound must be positive");
        #[allow(clippy::cast_sign_loss)]
        let bound_u64 = bound as u64;
        #[allow(clippy::cast_possible_truncation)]
        let mut r = u64::from(self.next_u64() as u32);
        let mut prod = r.wrapping_mul(bound_u64);
        let mut low = prod & 0xFFFF_FFFF;
        if low < bound_u64 {
            let threshold = (bound_u64.wrapping_neg() & 0xFFFF_FFFF) % bound_u64;
            while low < threshold {
                #[allow(clippy::cast_possible_truncation)]
                {
                    r = u64::from(self.next_u64() as u32);
                }
                prod = r.wrapping_mul(bound_u64);
                low = prod & 0xFFFF_FFFF;
            }
        }
        #[allow(clippy::cast_possible_truncation)]
        {
            (prod >> 32) as i32
        }
    }

    #[inline]
    fn next_double(&mut self) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        {
            (self.next_bits(53) as f64) * 1.110_223_024_625_156_5e-16
        }
    }

    #[inline]
    fn fork_positional(&mut self) -> PositionalRandom {
        let lo = self.next_u64();
        let hi = self.next_u64();
        PositionalRandom::Xoroshiro {
            seed_lo: lo,
            seed_hi: hi,
        }
    }

    #[inline]
    fn consume_count(&mut self, count: usize) {
        for _ in 0..count {
            let _ = self.next_u64();
        }
    }
}

/// Exact `net.minecraft.world.level.levelgen.LegacyRandomSource` (48-bit Java LCG).
#[derive(Debug, Clone)]
pub struct LegacyRandom {
    seed: u64,
}

impl LegacyRandom {
    const MULT: u64 = 25_214_903_917;
    const ADD: u64 = 11;
    const MASK: u64 = (1u64 << 48) - 1;

    /// Creates a new `LegacyRandom` from a 64-bit seed.
    pub fn new(seed: i64) -> Self {
        #[allow(clippy::cast_sign_loss)]
        let s = ((seed as u64) ^ Self::MULT) & Self::MASK;
        Self { seed: s }
    }

    /// Exact `net.minecraft.world.level.levelgen.LegacyRandomSource.fork()`.
    #[inline]
    #[must_use]
    pub fn fork(&mut self) -> Self {
        Self::new(self.next_i64())
    }

    /// Exact `net.minecraft.world.level.levelgen.WorldgenRandom.setLargeFeatureSeed(seed, cx, cz)`.
    pub fn from_large_feature_seed(seed: i64, chunk_x: i32, chunk_z: i32) -> Self {
        let mut rng = Self::new(seed);
        let a = rng.next_i64();
        let b = rng.next_i64();
        let mixed = i64::from(chunk_x).wrapping_mul(a) ^ i64::from(chunk_z).wrapping_mul(b) ^ seed;
        Self::new(mixed)
    }

    #[inline]
    fn next(&mut self, bits: u32) -> i32 {
        self.seed = self.seed.wrapping_mul(Self::MULT).wrapping_add(Self::ADD) & Self::MASK;
        #[allow(clippy::cast_possible_truncation)]
        {
            (self.seed >> (48 - bits)) as i32
        }
    }

    /// Generates the next signed 32-bit integer (`java.util.Random.nextInt()`).
    #[inline]
    pub fn next_i32(&mut self) -> i32 {
        self.next(32)
    }

    /// Generates `bits` pseudo-random bits (`1..=32`) (`java.util.Random.next(bits)`).
    #[inline]
    pub fn next_bits(&mut self, bits: u32) -> i32 {
        self.next(bits)
    }

    /// Generates a float in `[0.0, 1.0)` (`java.util.Random.nextFloat()`).
    #[inline]
    #[allow(clippy::cast_precision_loss)]
    pub fn next_float(&mut self) -> f32 {
        (self.next(24) as f32) / ((1 << 24) as f32)
    }

    /// Fast `O(log n)` jump ahead by `n` LCG steps (`cubiomes` `skipNextN`).
    #[inline]
    pub fn skip_n(&mut self, mut n: u64) {
        let mut m: u64 = 1;
        let mut a: u64 = 0;
        let mut im: u64 = Self::MULT;
        let mut ia: u64 = Self::ADD;
        while n > 0 {
            if (n & 1) != 0 {
                m = m.wrapping_mul(im);
                a = im.wrapping_mul(a).wrapping_add(ia);
            }
            ia = (im.wrapping_add(1)).wrapping_mul(ia);
            im = im.wrapping_mul(im);
            n >>= 1;
        }
        self.seed = (self.seed.wrapping_mul(m).wrapping_add(a)) & Self::MASK;
    }

    #[inline]
    fn next_i64(&mut self) -> i64 {
        let hi = i64::from(self.next(32));
        let lo = i64::from(self.next(32));
        (hi << 32).wrapping_add(lo)
    }
}

impl McRandom for LegacyRandom {
    #[inline]
    fn next_u64(&mut self) -> u64 {
        #[allow(clippy::cast_sign_loss)]
        {
            self.next_i64() as u64
        }
    }

    #[inline]
    fn next_int_bound(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "bound must be positive");
        if (bound & (bound - 1)) == 0 {
            #[allow(clippy::cast_possible_truncation)]
            return ((i64::from(bound) * i64::from(self.next(31))) >> 31) as i32;
        }
        loop {
            let bits = self.next(31);
            let val = bits % bound;
            if bits.wrapping_sub(val).wrapping_add(bound - 1) >= 0 {
                return val;
            }
        }
    }

    #[inline]
    fn next_double(&mut self) -> f64 {
        let hi = i64::from(self.next(26));
        let lo = i64::from(self.next(27));
        #[allow(clippy::cast_precision_loss)]
        {
            (((hi << 27) + lo) as f64) * 1.110_223_024_625_156_5e-16
        }
    }

    #[inline]
    fn fork_positional(&mut self) -> PositionalRandom {
        let s = self.next_i64();
        PositionalRandom::Legacy { seed: s }
    }

    #[inline]
    fn consume_count(&mut self, count: usize) {
        for _ in 0..count {
            let _ = self.next_i32();
        }
    }
}
