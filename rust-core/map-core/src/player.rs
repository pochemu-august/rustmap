//! Player pose as reported by the game and values derived from it.

use crate::coords::{BlockPos, ChunkPos, CoordError, RegionPos};
use crate::dimension::Dimension;

/// Normalises a Minecraft yaw (degrees, unbounded) into `[0, 360)`.
///
/// Minecraft yaw: `0` = south (+Z), `90` = west (−X), `180` = north, `270` = east.
pub fn normalize_yaw(yaw: f32) -> f32 {
    let r = yaw.rem_euclid(360.0);
    // `rem_euclid` can round up to exactly 360.0 for tiny negative inputs.
    if r >= 360.0 { 0.0 } else { r }
}

/// Horizontal cardinal direction. Ids are part of the C ABI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum Facing {
    /// +Z.
    South = 0,
    /// −X.
    West = 1,
    /// −Z.
    North = 2,
    /// +X.
    East = 3,
}

impl Facing {
    /// Cardinal direction nearest to `yaw`, using Minecraft's rounding. `None` if not finite.
    pub fn from_yaw(yaw: f32) -> Option<Self> {
        if !yaw.is_finite() {
            return None;
        }
        // Value is in [0.5, 4.5), so the cast cannot truncate meaningfully.
        #[allow(clippy::cast_possible_truncation)]
        let quadrant = ((normalize_yaw(yaw) / 90.0) + 0.5).floor() as i32 & 3;
        Some(match quadrant {
            0 => Self::South,
            1 => Self::West,
            2 => Self::North,
            _ => Self::East,
        })
    }

    /// Stable numeric id used across the FFI boundary.
    pub const fn id(self) -> i32 {
        self as i32
    }

    /// Lower-case English name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::South => "south",
            Self::West => "west",
            Self::North => "north",
            Self::East => "east",
        }
    }
}

/// Raw player pose, exactly as received from the game.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerState {
    /// World X of the feet.
    pub x: f64,
    /// World Y of the feet.
    pub y: f64,
    /// World Z of the feet.
    pub z: f64,
    /// Yaw in degrees (unbounded).
    pub yaw: f32,
    /// Pitch in degrees (−90 = up, +90 = down).
    pub pitch: f32,
    /// Current dimension.
    pub dimension: Dimension,
}

/// Validated, derived view of a [`PlayerState`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerSummary {
    /// Block containing the player's feet.
    pub block: BlockPos,
    /// Chunk column containing the player.
    pub chunk: ChunkPos,
    /// Region containing the player.
    pub region: RegionPos,
    /// Chunk section index of the feet.
    pub section_y: i32,
    /// Nearest cardinal direction.
    pub facing: Facing,
    /// Yaw normalised to `[0, 360)`.
    pub yaw: f32,
    /// Pitch clamped to `[-90, 90]`.
    pub pitch: f32,
    /// Current dimension.
    pub dimension: Dimension,
    /// Whether the feet are inside the dimension's build height.
    pub in_build_range: bool,
}

impl PlayerState {
    /// Validates the pose and derives map-relevant values.
    ///
    /// # Errors
    ///
    /// [`CoordError::NotFinite`] if any component is NaN/∞, [`CoordError::OutOfRange`] if the
    /// position is beyond the world limit.
    pub fn summarize(&self) -> Result<PlayerSummary, CoordError> {
        let block = BlockPos::from_world(self.x, self.y, self.z)?;
        let facing = Facing::from_yaw(self.yaw).ok_or(CoordError::NotFinite)?;
        if !self.pitch.is_finite() {
            return Err(CoordError::NotFinite);
        }
        let chunk = block.chunk();
        Ok(PlayerSummary {
            block,
            chunk,
            region: chunk.region(),
            section_y: block.section_y(),
            facing,
            yaw: normalize_yaw(self.yaw),
            pitch: self.pitch.clamp(-90.0, 90.0),
            dimension: self.dimension,
            in_build_range: self.dimension.height_range().contains(block.y),
        })
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;

    fn state(x: f64, y: f64, z: f64, yaw: f32, pitch: f32) -> PlayerState {
        PlayerState {
            x,
            y,
            z,
            yaw,
            pitch,
            dimension: Dimension::Overworld,
        }
    }

    #[test]
    fn normalize_yaw_wraps() {
        assert_eq!(normalize_yaw(0.0), 0.0);
        assert_eq!(normalize_yaw(359.5), 359.5);
        assert_eq!(normalize_yaw(360.0), 0.0);
        assert_eq!(normalize_yaw(-90.0), 270.0);
        assert_eq!(normalize_yaw(725.0), 5.0);
        assert_eq!(normalize_yaw(-1.0e-6), 0.0);
    }

    #[test]
    fn facing_matches_minecraft() {
        let cases = [
            (0.0, Facing::South),
            (44.9, Facing::South),
            (45.0, Facing::West),
            (90.0, Facing::West),
            (134.9, Facing::West),
            (135.0, Facing::North),
            (180.0, Facing::North),
            (-180.0, Facing::North),
            (224.9, Facing::North),
            (225.0, Facing::East),
            (-90.0, Facing::East),
            (314.9, Facing::East),
            (315.0, Facing::South),
            (-44.0, Facing::South),
            (720.0 + 90.0, Facing::West),
        ];
        for (yaw, expected) in cases {
            assert_eq!(Facing::from_yaw(yaw), Some(expected), "yaw {yaw}");
        }
        assert_eq!(Facing::from_yaw(f32::NAN), None);
        assert_eq!(Facing::from_yaw(f32::INFINITY), None);
    }

    #[test]
    fn facing_ids_and_names() {
        let all = [Facing::South, Facing::West, Facing::North, Facing::East];
        let names = ["south", "west", "north", "east"];
        for (i, (f, n)) in all.iter().zip(names).enumerate() {
            assert_eq!(f.id(), i32::try_from(i).unwrap());
            assert_eq!(f.name(), n);
        }
    }

    #[test]
    fn summarize_derives_everything() {
        let s = state(-17.5, 70.2, 520.0, -450.0, 120.0)
            .summarize()
            .unwrap();
        assert_eq!(s.block, BlockPos::new(-18, 70, 520));
        assert_eq!(s.chunk, ChunkPos::new(-2, 32));
        assert_eq!(s.region, RegionPos::new(-1, 1));
        assert_eq!(s.section_y, 4);
        assert_eq!(s.facing, Facing::East);
        assert_eq!(s.yaw, 270.0);
        assert_eq!(s.pitch, 90.0);
        assert_eq!(s.dimension, Dimension::Overworld);
        assert!(s.in_build_range);
    }

    #[test]
    fn summarize_clamps_pitch_both_ways() {
        assert_eq!(
            state(0.0, 0.0, 0.0, 0.0, -100.0).summarize().unwrap().pitch,
            -90.0
        );
        assert_eq!(
            state(0.0, 0.0, 0.0, 0.0, 12.5).summarize().unwrap().pitch,
            12.5
        );
    }

    #[test]
    fn summarize_reports_build_range() {
        assert!(
            !state(0.0, 400.0, 0.0, 0.0, 0.0)
                .summarize()
                .unwrap()
                .in_build_range
        );
        let mut nether = state(0.0, -10.0, 0.0, 0.0, 0.0);
        nether.dimension = Dimension::Nether;
        let s = nether.summarize().unwrap();
        assert!(!s.in_build_range);
        assert_eq!(s.dimension, Dimension::Nether);
    }

    #[test]
    fn summarize_rejects_invalid_input() {
        assert_eq!(
            state(f64::NAN, 0.0, 0.0, 0.0, 0.0).summarize(),
            Err(CoordError::NotFinite)
        );
        assert_eq!(
            state(0.0, 0.0, 0.0, f32::NAN, 0.0).summarize(),
            Err(CoordError::NotFinite)
        );
        assert_eq!(
            state(0.0, 0.0, 0.0, 0.0, f32::NEG_INFINITY).summarize(),
            Err(CoordError::NotFinite)
        );
        assert_eq!(
            state(1.0e9, 0.0, 0.0, 0.0, 0.0).summarize(),
            Err(CoordError::OutOfRange)
        );
    }
}
