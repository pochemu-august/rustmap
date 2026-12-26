//! World seeds and deterministic per-chunk hashing.

use map_core::ChunkPos;

/// A Minecraft world seed (signed 64-bit, like Java's `long`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WorldSeed(pub i64);

impl WorldSeed {
    /// Parses user input exactly like the vanilla "Seed for the world generator" field:
    /// a decimal `i64` is used verbatim, any other non-empty text is hashed with Java's
    /// `String.hashCode()`. Surrounding whitespace is ignored; empty input yields `None`.
    pub fn parse(input: &str) -> Option<Self> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return None;
        }
        Some(Self(
            trimmed
                .parse::<i64>()
                .unwrap_or_else(|_| i64::from(java_string_hash(trimmed))),
        ))
    }

    /// Raw seed value.
    pub const fn value(self) -> i64 {
        self.0
    }
}

/// Java's `String.hashCode()`: `s[0]*31^(n-1) + … + s[n-1]` over UTF-16 code units,
/// with wrapping 32-bit arithmetic.
pub fn java_string_hash(s: &str) -> i32 {
    s.encode_utf16().fold(0i32, |h, unit| {
        h.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

/// One step of the `SplitMix64` mixer (Steele, Lea & Flood, 2014). Bijective on `u64`.
pub const fn splitmix64(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Stable 64-bit seed for a single chunk, derived from the world seed and chunk position.
///
/// Used to seed per-chunk random decisions so that results are independent of
/// generation order and thread scheduling.
pub const fn chunk_seed(seed: WorldSeed, chunk: ChunkPos) -> u64 {
    // Reinterpret signed values as raw bits; this is a hash, not arithmetic.
    #[allow(clippy::cast_sign_loss)]
    let world = seed.0 as u64;
    #[allow(clippy::cast_sign_loss)]
    let cx = chunk.x as u32 as u64;
    #[allow(clippy::cast_sign_loss)]
    let cz = chunk.z as u32 as u64;
    splitmix64(splitmix64(world) ^ ((cx << 32) | cz))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_hash_matches_jvm() {
        // Values computed with OpenJDK `String.hashCode()`.
        assert_eq!(java_string_hash(""), 0);
        assert_eq!(java_string_hash("a"), 97);
        assert_eq!(java_string_hash("hello"), 99_162_322);
        assert_eq!(java_string_hash("Minecraft"), -1_595_926_131);
        // Non-BMP character: hashed as a surrogate pair.
        assert_eq!(java_string_hash("😀"), 1_772_899);
    }

    #[test]
    fn parse_numeric_and_text_seeds() {
        assert_eq!(WorldSeed::parse("12345"), Some(WorldSeed(12_345)));
        assert_eq!(WorldSeed::parse("  -42 "), Some(WorldSeed(-42)));
        assert_eq!(
            WorldSeed::parse("-9223372036854775808"),
            Some(WorldSeed(i64::MIN))
        );
        assert_eq!(WorldSeed::parse("hello"), Some(WorldSeed(99_162_322)));
        // Overflowing numbers fall back to the string hash, like vanilla.
        assert_eq!(
            WorldSeed::parse("9223372036854775808"),
            Some(WorldSeed(i64::from(java_string_hash(
                "9223372036854775808"
            ))))
        );
        assert_eq!(WorldSeed::parse(""), None);
        assert_eq!(WorldSeed::parse("   "), None);
        assert_eq!(WorldSeed(7).value(), 7);
    }

    #[test]
    fn splitmix64_reference_vectors() {
        // Reference outputs of the canonical SplitMix64 generator seeded with 0
        // (successive states 0, γ, 2γ where γ = 0x9E3779B97F4A7C15).
        assert_eq!(splitmix64(0), 0xE220_A839_7B1D_CDAF);
        assert_eq!(splitmix64(0x9E37_79B9_7F4A_7C15), 0x6E78_9E6A_A1B9_65F4);
        assert_eq!(splitmix64(0x3C6E_F372_FE94_F82A), 0x06C4_5D18_8009_454F);
    }

    #[test]
    fn chunk_seed_is_deterministic_and_position_sensitive() {
        let seed = WorldSeed(123);
        let a = chunk_seed(seed, ChunkPos::new(0, 0));
        assert_eq!(a, chunk_seed(seed, ChunkPos::new(0, 0)));
        let neighbours = [
            ChunkPos::new(1, 0),
            ChunkPos::new(0, 1),
            ChunkPos::new(-1, 0),
            ChunkPos::new(0, -1),
        ];
        for n in neighbours {
            assert_ne!(a, chunk_seed(seed, n), "{n:?}");
        }
        assert_ne!(
            chunk_seed(seed, ChunkPos::new(1, 2)),
            chunk_seed(seed, ChunkPos::new(2, 1))
        );
        assert_ne!(a, chunk_seed(WorldSeed(124), ChunkPos::new(0, 0)));
    }

    #[test]
    fn chunk_seed_reference_value() {
        // Pin the exact formula so that cached speculative chunks stay valid across versions.
        let expected = splitmix64(splitmix64(0) ^ ((5u64 << 32) | 0xFFFF_FFFD));
        assert_eq!(chunk_seed(WorldSeed(0), ChunkPos::new(5, -3)), expected);
        let expected_neg = splitmix64(splitmix64(u64::MAX) ^ (0xFFFF_FFFF_u64 << 32));
        assert_eq!(
            chunk_seed(WorldSeed(-1), ChunkPos::new(-1, 0)),
            expected_neg
        );
    }
}
