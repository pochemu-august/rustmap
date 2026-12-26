//! Compact paletted 16×16×16 chunk sections and block-light storage.

use core::fmt;

use crate::coords::ChunkPos;
use crate::dimension::Dimension;

/// Edge length of a cubic chunk section in blocks.
pub const SECTION_EDGE: usize = 16;
/// Number of block columns in a chunk (`16 × 16`).
pub const SECTION_AREA: usize = SECTION_EDGE * SECTION_EDGE;
/// Number of voxels in a cubic chunk section (`16 × 16 × 16`).
pub const SECTION_VOLUME: usize = SECTION_AREA * SECTION_EDGE;
/// Number of bytes in a packed 4-bit nibble array covering [`SECTION_VOLUME`] voxels.
pub const PACKED_LIGHT_BYTES: usize = SECTION_VOLUME / 2;

/// [`VoxelMaterial::flags`] bit: the voxel is visible on the map (solid block or fluid).
pub const MAT_VISIBLE: u8 = 0x01;
/// [`VoxelMaterial::flags`] bit: the voxel is a fluid (water / lava).
pub const MAT_FLUID: u8 = 0x02;
/// Maximum Minecraft light level (`0..=15`).
pub const MAX_LIGHT_LEVEL: u8 = 15;

/// Visual and lighting attributes of a voxel palette entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct VoxelMaterial {
    /// Colour packed as little-endian `[R, G, B, A]`.
    pub rgba: u32,
    /// Bitmask of `MAT_*` flags.
    pub flags: u8,
    /// Intrinsic block light emission (`0..=15`).
    pub emission: u8,
}

impl VoxelMaterial {
    /// Invisible air voxel.
    pub const AIR: Self = Self {
        rgba: 0,
        flags: 0,
        emission: 0,
    };

    /// Creates a visible opaque solid material.
    pub const fn solid(rgba: u32, emission: u8) -> Self {
        Self {
            rgba,
            flags: MAT_VISIBLE,
            emission: if emission > MAX_LIGHT_LEVEL {
                MAX_LIGHT_LEVEL
            } else {
                emission
            },
        }
    }

    /// Creates a visible fluid material (e.g. water or lava).
    pub const fn fluid(rgba: u32, emission: u8) -> Self {
        Self {
            rgba,
            flags: MAT_VISIBLE | MAT_FLUID,
            emission: if emission > MAX_LIGHT_LEVEL {
                MAX_LIGHT_LEVEL
            } else {
                emission
            },
        }
    }

    /// Whether this voxel is rendered on the map.
    pub const fn is_visible(self) -> bool {
        (self.flags & MAT_VISIBLE) != 0
    }

    /// Whether this voxel is a fluid.
    pub const fn is_fluid(self) -> bool {
        (self.flags & MAT_FLUID) != 0
    }
}

/// Validation errors when constructing chunk or section data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkError {
    /// Palette was empty or exceeded [`SECTION_VOLUME`].
    InvalidPaletteLen(usize),
    /// Voxel index array length was not [`SECTION_VOLUME`].
    InvalidVoxelCount(usize),
    /// A voxel referenced a palette index `>= palette.len()`.
    PaletteIndexOutOfBounds {
        /// Offending palette index.
        index: u16,
        /// Palette size.
        palette_len: usize,
    },
    /// Section Y lies outside the dimension's vertical range.
    SectionOutOfRange {
        /// Offending section Y.
        section_y: i32,
        /// Minimum valid section Y (inclusive).
        min_section_y: i32,
        /// Maximum valid section Y (exclusive).
        max_section_y: i32,
    },
    /// Two sections in the same chunk had identical `section_y`.
    DuplicateSection(i32),
}

impl fmt::Display for ChunkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPaletteLen(len) => write!(f, "invalid section palette length {len}"),
            Self::InvalidVoxelCount(len) => write!(f, "invalid section voxel count {len}"),
            Self::PaletteIndexOutOfBounds { index, palette_len } => {
                write!(f, "palette index {index} out of bounds (len {palette_len})")
            }
            Self::SectionOutOfRange {
                section_y,
                min_section_y,
                max_section_y,
            } => write!(
                f,
                "section Y {section_y} outside [{min_section_y}, {max_section_y})"
            ),
            Self::DuplicateSection(y) => write!(f, "duplicate section Y {y}"),
        }
    }
}

impl std::error::Error for ChunkError {}

/// Linear index into a 16×16×16 section (`y * 256 + z * 16 + x`).
///
/// # Panics
///
/// Panics if any coordinate is `>= 16`.
pub const fn voxel_index(x: usize, y: usize, z: usize) -> usize {
    assert!(x < SECTION_EDGE && y < SECTION_EDGE && z < SECTION_EDGE);
    y * SECTION_AREA + z * SECTION_EDGE + x
}

/// Voxel storage for a single 16×16×16 chunk section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SectionVoxels {
    /// Every voxel in the section has the exact same material.
    Uniform(VoxelMaterial),
    /// Per-voxel indices into a local palette.
    Paletted {
        /// Distinct materials (`1..=4096`).
        palette: Box<[VoxelMaterial]>,
        /// [`SECTION_VOLUME`] indices in YZX order.
        indices: Box<[u16]>,
    },
}

impl SectionVoxels {
    /// Builds validated paletted storage, collapsing 1-entry palettes to [`Self::Uniform`].
    ///
    /// # Errors
    ///
    /// Returns [`ChunkError`] if the palette size, index count or any palette index is invalid.
    pub fn from_paletted(
        palette: Vec<VoxelMaterial>,
        indices: Vec<u16>,
    ) -> Result<Self, ChunkError> {
        let palette_len = palette.len();
        if palette_len == 0 || palette_len > SECTION_VOLUME {
            return Err(ChunkError::InvalidPaletteLen(palette_len));
        }
        if indices.len() != SECTION_VOLUME {
            return Err(ChunkError::InvalidVoxelCount(indices.len()));
        }
        for &index in &indices {
            if usize::from(index) >= palette_len {
                return Err(ChunkError::PaletteIndexOutOfBounds { index, palette_len });
            }
        }
        if palette_len == 1 {
            return Ok(Self::Uniform(palette[0]));
        }
        Ok(Self::Paletted {
            palette: palette.into_boxed_slice(),
            indices: indices.into_boxed_slice(),
        })
    }

    /// Returns the material at local section coordinates `(x, y, z)` (`0..16`).
    pub fn get(&self, x: usize, y: usize, z: usize) -> VoxelMaterial {
        let idx = voxel_index(x, y, z);
        match self {
            Self::Uniform(mat) => *mat,
            Self::Paletted { palette, indices } => palette[usize::from(indices[idx])],
        }
    }

    /// Fast O(palette) check returning `true` when no palette entry is visible.
    pub fn is_all_invisible(&self) -> bool {
        match self {
            Self::Uniform(mat) => !mat.is_visible(),
            Self::Paletted { palette, .. } => palette.iter().all(|m| !m.is_visible()),
        }
    }
}

/// Block-light storage (`0..=15` per voxel) for a 16×16×16 chunk section.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SectionLight {
    /// All 4,096 voxels have block light `0`.
    #[default]
    Dark,
    /// Packed 4-bit nibbles (low nibble = even voxel index, high nibble = odd voxel index).
    Packed(Box<[u8; PACKED_LIGHT_BYTES]>),
}

impl SectionLight {
    /// Unpacks the 4-bit block light value (`0..=15`) at `(x, y, z)`.
    pub fn get(&self, x: usize, y: usize, z: usize) -> u8 {
        match self {
            Self::Dark => 0,
            Self::Packed(bytes) => {
                let idx = voxel_index(x, y, z);
                let byte = bytes[idx >> 1];
                if (idx & 1) == 0 {
                    byte & 0x0F
                } else {
                    byte >> 4
                }
            }
        }
    }

    /// Packs a 4,096-element light array (`0..=15` each, clamped) into [`Self`], returning
    /// [`Self::Dark`] when all values are zero.
    pub fn from_levels(levels: &[u8; SECTION_VOLUME]) -> Self {
        let mut packed = [0u8; PACKED_LIGHT_BYTES];
        let mut any_non_zero = false;
        for (pair_idx, byte) in packed.iter_mut().enumerate() {
            let lo = levels[pair_idx * 2].min(MAX_LIGHT_LEVEL);
            let hi = levels[pair_idx * 2 + 1].min(MAX_LIGHT_LEVEL);
            let combined = lo + (hi << 4);
            *byte = combined;
            if combined != 0 {
                any_non_zero = true;
            }
        }
        if any_non_zero {
            Self::Packed(Box::new(packed))
        } else {
            Self::Dark
        }
    }
}

/// One non-empty 16×16×16 section of a chunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkSection {
    /// Vertical section index (`world_y >> 4`).
    pub section_y: i32,
    /// Voxel materials.
    pub voxels: SectionVoxels,
    /// Block-light levels.
    pub light: SectionLight,
}

/// Decoded sections of a single 16×16 chunk column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkData {
    dimension: Dimension,
    pos: ChunkPos,
    /// Sorted strictly ascending by `section_y`.
    sections: Vec<ChunkSection>,
}

impl ChunkData {
    /// Validates and sorts the provided sections into a [`ChunkData`].
    ///
    /// # Errors
    ///
    /// Returns [`ChunkError::SectionOutOfRange`] if any `section_y` lies outside `dimension`,
    /// or [`ChunkError::DuplicateSection`] if two sections share the same `section_y`.
    pub fn new(
        dimension: Dimension,
        pos: ChunkPos,
        mut sections: Vec<ChunkSection>,
    ) -> Result<Self, ChunkError> {
        let range = dimension.height_range();
        let min_sec = range.min_y >> 4;
        let max_sec = range.max_y >> 4;
        for sec in &sections {
            if sec.section_y < min_sec || sec.section_y >= max_sec {
                return Err(ChunkError::SectionOutOfRange {
                    section_y: sec.section_y,
                    min_section_y: min_sec,
                    max_section_y: max_sec,
                });
            }
        }
        sections.sort_by_key(|s| s.section_y);
        for pair in sections.windows(2) {
            if pair[0].section_y == pair[1].section_y {
                return Err(ChunkError::DuplicateSection(pair[0].section_y));
            }
        }
        Ok(Self {
            dimension,
            pos,
            sections,
        })
    }

    /// Dimension this chunk belongs to.
    pub const fn dimension(&self) -> Dimension {
        self.dimension
    }

    /// Coordinates of this chunk column.
    pub const fn pos(&self) -> ChunkPos {
        self.pos
    }

    /// Non-empty sections ordered ascending by `section_y`.
    pub fn sections(&self) -> &[ChunkSection] {
        &self.sections
    }

    /// Looks up a section by `section_y` via binary search.
    pub fn section(&self, section_y: i32) -> Option<&ChunkSection> {
        self.sections
            .binary_search_by_key(&section_y, |s| s.section_y)
            .ok()
            .map(|idx| &self.sections[idx])
    }

    /// Queries the block light (`0..=15`) at local `(x, z)` and world `y`.
    pub fn block_light_at(&self, x: usize, y: i32, z: usize) -> u8 {
        let sec_y = y >> 4;
        let local_y = usize::try_from(y & 15).unwrap_or(0);
        self.section(sec_y)
            .map_or(0, |sec| sec.light.get(x, local_y, z))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_constructors_clamp_emission_and_set_flags() {
        assert!(!VoxelMaterial::AIR.is_visible());
        assert!(!VoxelMaterial::AIR.is_fluid());

        let stone = VoxelMaterial::solid(0xFF80_8080, 20);
        assert!(stone.is_visible());
        assert!(!stone.is_fluid());
        assert_eq!(stone.emission, 15);

        let torch = VoxelMaterial::solid(0xFFFF_DD88, 14);
        assert_eq!(torch.emission, 14);

        let water = VoxelMaterial::fluid(0xC0FF_4422, 0);
        assert!(water.is_visible());
        assert!(water.is_fluid());
        assert_eq!(water.emission, 0);

        let lava = VoxelMaterial::fluid(0xFF00_55FF, 15);
        assert_eq!(lava.emission, 15);
        let over_lava = VoxelMaterial::fluid(0xFF00_55FF, 16);
        assert_eq!(over_lava.emission, 15);
    }

    #[test]
    fn section_voxels_validation_and_lookup() {
        assert_eq!(
            SectionVoxels::from_paletted(vec![], vec![0; SECTION_VOLUME]),
            Err(ChunkError::InvalidPaletteLen(0))
        );
        assert_eq!(
            SectionVoxels::from_paletted(
                vec![VoxelMaterial::AIR; SECTION_VOLUME + 1],
                vec![0; SECTION_VOLUME]
            ),
            Err(ChunkError::InvalidPaletteLen(SECTION_VOLUME + 1))
        );
        assert_eq!(
            SectionVoxels::from_paletted(vec![VoxelMaterial::AIR], vec![0; 10]),
            Err(ChunkError::InvalidVoxelCount(10))
        );
        assert_eq!(
            SectionVoxels::from_paletted(vec![VoxelMaterial::AIR, VoxelMaterial::solid(1, 0)], {
                let mut idx = vec![0; SECTION_VOLUME];
                idx[42] = 2;
                idx
            }),
            Err(ChunkError::PaletteIndexOutOfBounds {
                index: 2,
                palette_len: 2
            })
        );

        // Single-entry palette collapses to Uniform.
        let uniform =
            SectionVoxels::from_paletted(vec![VoxelMaterial::AIR], vec![0; SECTION_VOLUME])
                .unwrap();
        assert!(matches!(uniform, SectionVoxels::Uniform(_)));
        assert!(uniform.is_all_invisible());

        let grass = VoxelMaterial::solid(0xFF22_AA22, 0);
        let mut indices = vec![0u16; SECTION_VOLUME];
        indices[voxel_index(3, 7, 11)] = 1;
        let pal = SectionVoxels::from_paletted(vec![VoxelMaterial::AIR, grass], indices).unwrap();
        assert!(!pal.is_all_invisible());
        assert_eq!(pal.get(3, 7, 11), grass);
        assert_eq!(pal.get(3, 7, 10), VoxelMaterial::AIR);

        let two_air = SectionVoxels::from_paletted(
            vec![VoxelMaterial::AIR, VoxelMaterial::AIR],
            vec![0; SECTION_VOLUME],
        )
        .unwrap();
        assert!(two_air.is_all_invisible());

        // Maximum valid palette size (`SECTION_VOLUME == 4096`) must succeed.
        let max_pal: Vec<VoxelMaterial> = (0..SECTION_VOLUME)
            .map(|i| VoxelMaterial::solid(u32::try_from(i).unwrap(), 0))
            .collect();
        let max_idx: Vec<u16> = (0..SECTION_VOLUME)
            .map(|i| u16::try_from(i).unwrap())
            .collect();
        let full_unique = SectionVoxels::from_paletted(max_pal, max_idx).unwrap();
        assert_eq!(full_unique.get(15, 15, 15), VoxelMaterial::solid(4095, 0));
    }

    #[test]
    fn section_light_nibbles_roundtrip() {
        let dark = SectionLight::from_levels(&[0u8; SECTION_VOLUME]);
        assert_eq!(dark, SectionLight::Dark);
        assert_eq!(dark.get(5, 5, 5), 0);

        let mut levels = [0u8; SECTION_VOLUME];
        levels[voxel_index(0, 0, 0)] = 9; // even index (low nibble)
        levels[voxel_index(1, 0, 0)] = 13; // odd index (high nibble)
        levels[voxel_index(15, 15, 15)] = 99; // clamped to 15
        let packed = SectionLight::from_levels(&levels);
        assert_eq!(packed.get(0, 0, 0), 9);
        assert_eq!(packed.get(1, 0, 0), 13);
        assert_eq!(packed.get(2, 0, 0), 0);
        assert_eq!(packed.get(15, 15, 15), 15);
    }

    #[test]
    fn chunk_data_sorts_sections_and_validates_bounds() {
        let mk_sec = |y: i32| ChunkSection {
            section_y: y,
            voxels: SectionVoxels::Uniform(VoxelMaterial::solid(1, 0)),
            light: SectionLight::Dark,
        };

        // Overworld valid range is -4..20 (-64..320).
        assert_eq!(
            ChunkData::new(Dimension::Overworld, ChunkPos::new(0, 0), vec![mk_sec(-5)]),
            Err(ChunkError::SectionOutOfRange {
                section_y: -5,
                min_section_y: -4,
                max_section_y: 20,
            })
        );
        assert_eq!(
            ChunkData::new(Dimension::Overworld, ChunkPos::new(0, 0), vec![mk_sec(20)]),
            Err(ChunkError::SectionOutOfRange {
                section_y: 20,
                min_section_y: -4,
                max_section_y: 20,
            })
        );
        assert_eq!(
            ChunkData::new(
                Dimension::Overworld,
                ChunkPos::new(0, 0),
                vec![mk_sec(2), mk_sec(2)]
            ),
            Err(ChunkError::DuplicateSection(2))
        );

        let mut light_levels = [0u8; SECTION_VOLUME];
        light_levels[voxel_index(4, 2, 9)] = 11;
        let sec_lit = ChunkSection {
            section_y: -4,
            voxels: SectionVoxels::Uniform(VoxelMaterial::solid(1, 0)),
            light: SectionLight::from_levels(&light_levels),
        };
        let chunk = ChunkData::new(
            Dimension::Overworld,
            ChunkPos::new(1, -2),
            vec![mk_sec(19), sec_lit, mk_sec(0)],
        )
        .unwrap();

        assert_eq!(chunk.dimension(), Dimension::Overworld);
        assert_eq!(chunk.pos(), ChunkPos::new(1, -2));
        let ys: Vec<i32> = chunk.sections().iter().map(|s| s.section_y).collect();
        assert_eq!(ys, vec![-4, 0, 19]);
        assert!(chunk.section(0).is_some());
        assert!(chunk.section(1).is_none());
        // section_y = -4 starts at y = -64, so local_y = 2 is world y = -62.
        assert_eq!(chunk.block_light_at(4, -62, 9), 11);
        assert_eq!(chunk.block_light_at(4, 50, 9), 0);
    }

    #[test]
    fn chunk_errors_display() {
        assert_eq!(
            ChunkError::InvalidPaletteLen(0).to_string(),
            "invalid section palette length 0"
        );
        assert_eq!(
            ChunkError::InvalidVoxelCount(5).to_string(),
            "invalid section voxel count 5"
        );
        assert_eq!(
            ChunkError::PaletteIndexOutOfBounds {
                index: 3,
                palette_len: 2
            }
            .to_string(),
            "palette index 3 out of bounds (len 2)"
        );
        assert_eq!(
            ChunkError::SectionOutOfRange {
                section_y: 20,
                min_section_y: -4,
                max_section_y: 20
            }
            .to_string(),
            "section Y 20 outside [-4, 20)"
        );
        assert_eq!(
            ChunkError::DuplicateSection(4).to_string(),
            "duplicate section Y 4"
        );
    }
}
