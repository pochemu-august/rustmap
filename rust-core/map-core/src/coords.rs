//! Block, chunk and region coordinates and the conversions between them.

use core::fmt;

/// Edge length of a chunk, in blocks.
pub const CHUNK_SIZE: i32 = 16;
/// `log2(CHUNK_SIZE)`.
pub const CHUNK_SHIFT: u32 = 4;
/// Edge length of a region (one `.mca` file), in chunks.
pub const REGION_SIZE: i32 = 32;
/// `log2(REGION_SIZE)`.
pub const REGION_SHIFT: u32 = 5;
/// Largest absolute block coordinate accepted from the game (vanilla hard limit).
pub const COORD_LIMIT: i32 = 30_000_000;

/// Error returned when a floating-point world coordinate cannot be mapped to a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoordError {
    /// The value was NaN or infinite.
    NotFinite,
    /// The value lies outside `±COORD_LIMIT`.
    OutOfRange,
}

impl fmt::Display for CoordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFinite => f.write_str("coordinate is not a finite number"),
            Self::OutOfRange => write!(f, "coordinate exceeds ±{COORD_LIMIT}"),
        }
    }
}

impl std::error::Error for CoordError {}

/// Converts a world-space coordinate to the coordinate of the block containing it.
///
/// Uses `floor`, matching Minecraft (`-0.5` is block `-1`).
///
/// # Errors
///
/// Returns [`CoordError::NotFinite`] for NaN/±∞ and [`CoordError::OutOfRange`] when the
/// floored value exceeds [`COORD_LIMIT`] in absolute value.
pub fn block_coord(value: f64) -> Result<i32, CoordError> {
    if !value.is_finite() {
        return Err(CoordError::NotFinite);
    }
    let floored = value.floor();
    if floored.abs() > f64::from(COORD_LIMIT) {
        return Err(CoordError::OutOfRange);
    }
    // Range-checked above, so the cast is lossless.
    #[allow(clippy::cast_possible_truncation)]
    Ok(floored as i32)
}

/// Integer position of a single block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockPos {
    /// East-west axis.
    pub x: i32,
    /// Vertical axis.
    pub y: i32,
    /// North-south axis.
    pub z: i32,
}

impl BlockPos {
    /// Creates a block position.
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    /// Converts a world-space position (e.g. the player's feet) into a block position.
    ///
    /// # Errors
    ///
    /// See [`block_coord`].
    pub fn from_world(x: f64, y: f64, z: f64) -> Result<Self, CoordError> {
        Ok(Self::new(block_coord(x)?, block_coord(y)?, block_coord(z)?))
    }

    /// Chunk column containing this block.
    pub const fn chunk(self) -> ChunkPos {
        ChunkPos::new(self.x >> CHUNK_SHIFT, self.z >> CHUNK_SHIFT)
    }

    /// Index of the 16-block-tall chunk section containing this block.
    pub const fn section_y(self) -> i32 {
        self.y >> CHUNK_SHIFT
    }
}

/// Position of a 16×16 chunk column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChunkPos {
    /// Chunk X (block X / 16, floored).
    pub x: i32,
    /// Chunk Z (block Z / 16, floored).
    pub z: i32,
}

impl ChunkPos {
    /// Creates a chunk position.
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }

    /// Region file containing this chunk.
    pub const fn region(self) -> RegionPos {
        RegionPos::new(self.x >> REGION_SHIFT, self.z >> REGION_SHIFT)
    }

    /// X coordinate of the westernmost block column of this chunk.
    pub const fn min_block_x(self) -> i32 {
        self.x * CHUNK_SIZE
    }

    /// Z coordinate of the northernmost block column of this chunk.
    pub const fn min_block_z(self) -> i32 {
        self.z * CHUNK_SIZE
    }

    /// Chebyshev ("square ring") distance in chunks, as used for render/generation radii.
    pub const fn chebyshev_distance(self, other: Self) -> u32 {
        let dx = self.x.abs_diff(other.x);
        let dz = self.z.abs_diff(other.z);
        if dx > dz { dx } else { dz }
    }
}

/// Position of a 32×32-chunk region.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RegionPos {
    /// Region X (chunk X / 32, floored).
    pub x: i32,
    /// Region Z (chunk Z / 32, floored).
    pub z: i32,
}

impl RegionPos {
    /// Creates a region position.
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }

    /// North-west chunk of this region.
    pub const fn min_chunk(self) -> ChunkPos {
        ChunkPos::new(self.x * REGION_SIZE, self.z * REGION_SIZE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_coord_floors_towards_negative_infinity() {
        assert_eq!(block_coord(0.0), Ok(0));
        assert_eq!(block_coord(0.999), Ok(0));
        assert_eq!(block_coord(1.0), Ok(1));
        assert_eq!(block_coord(-0.001), Ok(-1));
        assert_eq!(block_coord(-1.0), Ok(-1));
        assert_eq!(block_coord(-1.5), Ok(-2));
    }

    #[test]
    fn block_coord_rejects_non_finite() {
        assert_eq!(block_coord(f64::NAN), Err(CoordError::NotFinite));
        assert_eq!(block_coord(f64::INFINITY), Err(CoordError::NotFinite));
        assert_eq!(block_coord(f64::NEG_INFINITY), Err(CoordError::NotFinite));
    }

    #[test]
    fn block_coord_range_is_inclusive() {
        let limit = f64::from(COORD_LIMIT);
        assert_eq!(block_coord(limit), Ok(COORD_LIMIT));
        assert_eq!(block_coord(limit + 0.9), Ok(COORD_LIMIT));
        assert_eq!(block_coord(-limit), Ok(-COORD_LIMIT));
        assert_eq!(block_coord(limit + 1.0), Err(CoordError::OutOfRange));
        assert_eq!(block_coord(-limit - 0.5), Err(CoordError::OutOfRange));
    }

    #[test]
    fn block_from_world() {
        assert_eq!(
            BlockPos::from_world(10.7, -63.2, -0.3),
            Ok(BlockPos::new(10, -64, -1))
        );
        assert_eq!(
            BlockPos::from_world(0.0, f64::NAN, 0.0),
            Err(CoordError::NotFinite)
        );
        assert_eq!(
            BlockPos::from_world(0.0, 0.0, 4.0e7),
            Err(CoordError::OutOfRange)
        );
        assert_eq!(
            BlockPos::from_world(-4.0e7, 0.0, 0.0),
            Err(CoordError::OutOfRange)
        );
    }

    #[test]
    fn block_to_chunk_and_section() {
        let cases = [
            (BlockPos::new(0, 0, 0), ChunkPos::new(0, 0), 0),
            (BlockPos::new(15, 15, 15), ChunkPos::new(0, 0), 0),
            (BlockPos::new(16, 16, 31), ChunkPos::new(1, 1), 1),
            (BlockPos::new(-1, -1, -16), ChunkPos::new(-1, -1), -1),
            (BlockPos::new(-17, -64, 100), ChunkPos::new(-2, 6), -4),
        ];
        for (block, chunk, section) in cases {
            assert_eq!(block.chunk(), chunk, "{block:?}");
            assert_eq!(block.section_y(), section, "{block:?}");
        }
    }

    #[test]
    fn chunk_to_region() {
        assert_eq!(ChunkPos::new(0, 0).region(), RegionPos::new(0, 0));
        assert_eq!(ChunkPos::new(31, 31).region(), RegionPos::new(0, 0));
        assert_eq!(ChunkPos::new(32, -1).region(), RegionPos::new(1, -1));
        assert_eq!(ChunkPos::new(-33, 64).region(), RegionPos::new(-2, 2));
    }

    #[test]
    fn chunk_min_blocks() {
        let c = ChunkPos::new(-3, 5);
        assert_eq!(c.min_block_x(), -48);
        assert_eq!(c.min_block_z(), 80);
        assert_eq!(
            BlockPos::new(c.min_block_x(), 0, c.min_block_z()).chunk(),
            c
        );
    }

    #[test]
    fn region_min_chunk() {
        let r = RegionPos::new(-2, 3);
        assert_eq!(r.min_chunk(), ChunkPos::new(-64, 96));
        assert_eq!(r.min_chunk().region(), r);
    }

    #[test]
    fn chebyshev_distance_is_max_axis_delta() {
        let o = ChunkPos::new(0, 0);
        assert_eq!(o.chebyshev_distance(o), 0);
        assert_eq!(o.chebyshev_distance(ChunkPos::new(3, -1)), 3);
        assert_eq!(o.chebyshev_distance(ChunkPos::new(-2, 7)), 7);
        assert_eq!(o.chebyshev_distance(ChunkPos::new(-5, 5)), 5);
        assert_eq!(
            ChunkPos::new(i32::MIN, 0).chebyshev_distance(ChunkPos::new(i32::MAX, 0)),
            u32::MAX
        );
    }

    #[test]
    fn errors_display() {
        assert_eq!(
            CoordError::NotFinite.to_string(),
            "coordinate is not a finite number"
        );
        assert_eq!(
            CoordError::OutOfRange.to_string(),
            "coordinate exceeds ±30000000"
        );
    }
}
