//! Extraction of 16×16 top-surface height, cliff-floor, colour and light grids from chunks.

use crate::chunk::{ChunkData, MAT_FLUID, MAT_VISIBLE, SECTION_AREA, SECTION_EDGE, VoxelMaterial};
use crate::coords::ChunkPos;
use crate::dimension::Dimension;

/// Sentinel [`SurfaceColumn::top_y`] value indicating an empty (all-air / void) column.
pub const COLUMN_VOID_Y: i16 = i16::MIN;

/// Surface summary of a single `(x, z)` block column inside a chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SurfaceColumn {
    /// World Y of the highest visible block (`<= ceiling`), or [`COLUMN_VOID_Y`] if void.
    pub top_y: i16,
    /// Lowest Y of the contiguous visible pillar connected to `top_y` (stops at air caves/void).
    pub floor_y: i16,
    /// Colour of the top visible block (`[R, G, B, A]` little-endian).
    pub rgba: u32,
    /// Effective night block-light at the top surface (`0..=15`).
    pub block_light: u8,
    /// Material flags (`MAT_VISIBLE`, `MAT_FLUID`).
    pub flags: u8,
}

impl Default for SurfaceColumn {
    fn default() -> Self {
        Self::VOID
    }
}

impl SurfaceColumn {
    /// Empty / void column sentinel.
    pub const VOID: Self = Self {
        top_y: COLUMN_VOID_Y,
        floor_y: COLUMN_VOID_Y,
        rgba: 0,
        block_light: 0,
        flags: 0,
    };

    /// Creates a visible surface column.
    pub const fn new(top_y: i16, floor_y: i16, rgba: u32, block_light: u8, is_fluid: bool) -> Self {
        Self {
            top_y,
            floor_y,
            rgba,
            block_light,
            flags: if is_fluid {
                MAT_VISIBLE | MAT_FLUID
            } else {
                MAT_VISIBLE
            },
        }
    }

    /// Whether the column contains no visible blocks.
    pub const fn is_void(self) -> bool {
        self.top_y == COLUMN_VOID_Y
    }

    /// Whether the top block is a fluid.
    pub const fn is_fluid(self) -> bool {
        (self.flags & MAT_FLUID) != 0
    }
}

/// 16×16 surface grid for one chunk column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfaceChunk {
    dimension: Dimension,
    pos: ChunkPos,
    columns: Box<[SurfaceColumn; SECTION_AREA]>,
    non_void_count: u16,
}

impl SurfaceChunk {
    /// Builds a [`SurfaceChunk`] from a 256-column array (`z * 16 + x` order).
    pub fn from_columns(
        dimension: Dimension,
        pos: ChunkPos,
        columns: Box<[SurfaceColumn; SECTION_AREA]>,
    ) -> Self {
        let count = columns.iter().filter(|c| !c.is_void()).count();
        let non_void_count = u16::try_from(count).unwrap_or(u16::MAX);
        Self {
            dimension,
            pos,
            columns,
            non_void_count,
        }
    }

    /// Creates an all-void [`SurfaceChunk`].
    pub fn empty(dimension: Dimension, pos: ChunkPos) -> Self {
        Self {
            dimension,
            pos,
            columns: Box::new([SurfaceColumn::VOID; SECTION_AREA]),
            non_void_count: 0,
        }
    }

    /// Dimension of this chunk.
    pub const fn dimension(&self) -> Dimension {
        self.dimension
    }

    /// Chunk position.
    pub const fn pos(&self) -> ChunkPos {
        self.pos
    }

    /// Number of non-void columns (`0..=256`).
    pub const fn non_void_count(&self) -> u16 {
        self.non_void_count
    }

    /// Whether every column in this chunk is void.
    pub const fn is_empty(&self) -> bool {
        self.non_void_count == 0
    }

    /// Returns the column at local coordinates `(x, z)` (`0..16`).
    ///
    /// # Panics
    ///
    /// Panics if `x >= 16` or `z >= 16`.
    pub fn column(&self, x: usize, z: usize) -> SurfaceColumn {
        assert!(x < SECTION_EDGE && z < SECTION_EDGE);
        self.columns[z * SECTION_EDGE + x]
    }

    /// Raw 256-element column slice (`z * 16 + x`).
    pub fn columns(&self) -> &[SurfaceColumn; SECTION_AREA] {
        &self.columns
    }
}

/// Extracts the visible top surface of `chunk`, optionally ignoring all blocks above
/// `max_y_inclusive` (used for dynamic Nether Y-slicing, `None` for automatic mode).
///
/// For ceiling dimensions (`Dimension::Nether`) when `max_y_inclusive` is `None`, automatically
/// skips the solid bedrock/netherrack roof (`y <= 122`) until the first air cavity and extracts
/// the real cave/terrain floor beneath it (Xaero-style Nether map).
pub fn extract_surface(chunk: &ChunkData, max_y_inclusive: Option<i32>) -> SurfaceChunk {
    let range = chunk.dimension().height_range();
    let ceiling = max_y_inclusive.unwrap_or(i32::MAX);
    if ceiling < range.min_y {
        return SurfaceChunk::empty(chunk.dimension(), chunk.pos());
    }

    let nether_auto_cave = chunk.dimension().has_ceiling() && max_y_inclusive.is_none();
    let mut cols = Box::new([SurfaceColumn::VOID; SECTION_AREA]);
    for z in 0..SECTION_EDGE {
        for x in 0..SECTION_EDGE {
            cols[z * SECTION_EDGE + x] = if nether_auto_cave {
                scan_nether_cave_column(chunk, x, z, range.min_y, 122)
            } else {
                scan_column(chunk, x, z, range.min_y, ceiling)
            };
        }
    }
    SurfaceChunk::from_columns(chunk.dimension(), chunk.pos(), cols)
}

fn scan_nether_cave_column(
    chunk: &ChunkData,
    x: usize,
    z: usize,
    min_y: i32,
    roof_start_y: i32,
) -> SurfaceColumn {
    let mut saw_air = false;
    let mut top_hit: Option<(i32, VoxelMaterial)> = None;

    for world_y in (min_y..=roof_start_y).rev() {
        let sec_y = world_y >> 4;
        let mat = match chunk.section(sec_y) {
            Some(sec) => {
                let local_y = usize::try_from(world_y & 15).unwrap_or(0);
                sec.voxels.get(x, local_y, z)
            }
            None => VoxelMaterial::AIR,
        };

        if !saw_air {
            if !mat.is_visible() {
                saw_air = true;
            }
        } else if mat.is_visible() {
            top_hit = Some((world_y, mat));
            break;
        }
    }

    let Some((top_y, top_mat)) = top_hit else {
        // Solid wall column with no open cavern — show darkened mid-level slice so walls remain
        // clearly distinguishable from open caverns without turning the whole map bedrock-gray.
        if let Some(sec) = chunk.section(4) {
            let mat = sec.voxels.get(x, 0, z);
            if mat.is_visible() {
                let red = ((mat.rgba & 0xFF) * 65) / 100;
                let green = (((mat.rgba >> 8) & 0xFF) * 65) / 100;
                let blue = (((mat.rgba >> 16) & 0xFF) * 65) / 100;
                let dark_rgba = 0xFF00_0000 | (blue << 16) | (green << 8) | red;
                return SurfaceColumn::new(64, 64, dark_rgba, 0, mat.is_fluid());
            }
        }
        return SurfaceColumn::VOID;
    };

    let light_self = chunk.block_light_at(x, top_y, z);
    let light_above = chunk.block_light_at(x, top_y + 1, z);
    let block_light = top_mat.emission.max(light_self).max(light_above);

    SurfaceColumn::new(
        i16::try_from(top_y).unwrap_or(COLUMN_VOID_Y),
        i16::try_from(top_y).unwrap_or(COLUMN_VOID_Y),
        top_mat.rgba,
        block_light,
        top_mat.is_fluid(),
    )
}

fn scan_column(chunk: &ChunkData, x: usize, z: usize, min_y: i32, ceiling: i32) -> SurfaceColumn {
    let mut top_hit: Option<(i32, VoxelMaterial)> = None;

    for sec in chunk.sections().iter().rev() {
        let sec_min_y = sec.section_y * 16;
        if sec_min_y > ceiling {
            continue;
        }
        let sec_max_y = (sec_min_y + 15).min(ceiling);
        let top_local = usize::try_from(sec_max_y - sec_min_y).unwrap_or(0);
        for local_y in (0..=top_local).rev() {
            let mat = sec.voxels.get(x, local_y, z);
            if mat.is_visible() {
                let world_y = sec_min_y + i32::try_from(local_y).unwrap_or(0);
                top_hit = Some((world_y, mat));
                break;
            }
        }
        if top_hit.is_some() {
            break;
        }
    }

    let Some((top_y, top_mat)) = top_hit else {
        return SurfaceColumn::VOID;
    };

    // Walk downwards through contiguous visible blocks so floating islands stop at their real
    // underside rather than stretching down to the dimension bottom.
    let mut floor_y = top_y;
    for probe_y in (min_y..top_y).rev() {
        let sec_y = probe_y >> 4;
        let Some(sec) = chunk.section(sec_y) else {
            break;
        };
        let local_y = usize::try_from(probe_y & 15).unwrap_or(0);
        if sec.voxels.get(x, local_y, z).is_visible() {
            floor_y = probe_y;
        } else {
            break;
        }
    }

    let light_self = chunk.block_light_at(x, top_y, z);
    let light_above = chunk.block_light_at(x, top_y + 1, z);
    let block_light = top_mat.emission.max(light_self).max(light_above);

    SurfaceColumn::new(
        i16::try_from(top_y).unwrap_or(COLUMN_VOID_Y),
        i16::try_from(floor_y).unwrap_or(COLUMN_VOID_Y),
        top_mat.rgba,
        block_light,
        top_mat.is_fluid(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::{ChunkSection, SECTION_VOLUME, SectionLight, SectionVoxels, voxel_index};

    #[test]
    fn extracts_floating_island_cliff_floor_light_and_slice() {
        let stone = VoxelMaterial::solid(0xFF77_7777, 0);
        let grass = VoxelMaterial::solid(0xFF33_BB44, 0);
        let water = VoxelMaterial::fluid(0xC0FF_3311, 0);
        let glow = VoxelMaterial::solid(0xFF55_EEFF, 15);
        let palette = vec![VoxelMaterial::AIR, stone, grass, water, glow];

        // Section y = 4 covers world Y 64..=79.
        let mut idx = vec![0u16; SECTION_VOLUME];
        // Column (2, 3): floating pillar Y = 66..=70 (stone 66..=69, grass 70), air below 66!
        for ly in 2..=5 {
            idx[voxel_index(2, ly, 3)] = 1;
        }
        idx[voxel_index(2, 6, 3)] = 2;

        // Column (5, 5): water at Y = 64.
        idx[voxel_index(5, 0, 5)] = 3;
        // Column (7, 1): glowstone at Y = 79 (top of section).
        idx[voxel_index(7, 15, 1)] = 4;

        let mut light = [0u8; SECTION_VOLUME];
        // Torch-like light right above grass at Y = 71 (ly = 7).
        light[voxel_index(2, 7, 3)] = 13;

        let sec4 = ChunkSection {
            section_y: 4,
            voxels: SectionVoxels::from_paletted(palette, idx).unwrap(),
            light: SectionLight::from_levels(&light),
        };
        // Empty air section above (section 5) should be skipped cleanly.
        let sec5_air = ChunkSection {
            section_y: 5,
            voxels: SectionVoxels::Uniform(VoxelMaterial::AIR),
            light: SectionLight::Dark,
        };

        let chunk = ChunkData::new(
            Dimension::Overworld,
            ChunkPos::new(0, 0),
            vec![sec4, sec5_air],
        )
        .unwrap();

        let surf = extract_surface(&chunk, None);
        assert!(!surf.is_empty());
        assert_eq!(surf.non_void_count(), 3);
        assert_eq!(surf.dimension(), Dimension::Overworld);
        assert_eq!(surf.pos(), ChunkPos::new(0, 0));

        let c_island = surf.column(2, 3);
        assert!(!c_island.is_void());
        assert!(!c_island.is_fluid());
        assert_eq!(c_island.top_y, 70);
        assert_eq!(c_island.floor_y, 66);
        assert_eq!(c_island.rgba, grass.rgba);
        assert_eq!(c_island.block_light, 13);

        let c_water = surf.column(5, 5);
        assert!(c_water.is_fluid());
        assert_eq!(c_water.top_y, 64);
        assert_eq!(c_water.floor_y, 64);

        let c_glow = surf.column(7, 1);
        assert_eq!(c_glow.top_y, 79);
        assert_eq!(c_glow.block_light, 15);

        assert!(surf.column(0, 0).is_void());
        assert_eq!(surf.columns()[0], SurfaceColumn::default());
        assert_eq!(surf.columns()[3 * SECTION_EDGE + 2], c_island);

        // Y-slice right at section bottom (`Y = 64`) keeps water at `Y = 64` (`sec_min_y == ceiling`)!
        let at_sec_bottom = extract_surface(&chunk, Some(64));
        assert_eq!(at_sec_bottom.non_void_count(), 1);
        assert_eq!(at_sec_bottom.column(5, 5).top_y, 64);

        // Y-slice at Y = 69 cuts off grass (70) and glowstone (79), revealing stone (69)!
        let sliced = extract_surface(&chunk, Some(69));
        assert_eq!(sliced.non_void_count(), 2);
        assert_eq!(sliced.column(2, 3).top_y, 69);
        assert_eq!(sliced.column(2, 3).floor_y, 66);
        assert_eq!(sliced.column(2, 3).rgba, stone.rgba);
        assert!(sliced.column(7, 1).is_void());

        // Slice at exact dimension min_y (`-64`) keeps blocks at `-64`, whereas `-65` is empty.
        let min_sec = ChunkSection {
            section_y: -4,
            voxels: SectionVoxels::Uniform(stone),
            light: SectionLight::Dark,
        };
        let min_chunk =
            ChunkData::new(Dimension::Overworld, ChunkPos::new(0, 0), vec![min_sec]).unwrap();
        let at_min = extract_surface(&min_chunk, Some(-64));
        assert_eq!(at_min.non_void_count(), 256);
        assert_eq!(at_min.column(0, 0).top_y, -64);

        let below = extract_surface(&min_chunk, Some(-65));
        assert!(below.is_empty());
        assert_eq!(below.non_void_count(), 0);
    }

    #[test]
    fn contiguous_pillar_crosses_section_boundary_and_top_of_world_light() {
        let stone = VoxelMaterial::solid(0xFF88_8888, 0);
        // Solid sections at y = 0 (0..=15) and y = 1 (16..=31), plus block at top of Overworld (y = 319).
        let sec0 = ChunkSection {
            section_y: 0,
            voxels: SectionVoxels::Uniform(stone),
            light: SectionLight::Dark,
        };
        let sec1 = ChunkSection {
            section_y: 1,
            voxels: SectionVoxels::Uniform(stone),
            light: SectionLight::Dark,
        };
        let chunk =
            ChunkData::new(Dimension::Overworld, ChunkPos::new(1, 2), vec![sec0, sec1]).unwrap();
        let surf = extract_surface(&chunk, None);
        assert_eq!(surf.non_void_count(), 256);
        assert_eq!(surf.column(0, 0).top_y, 31);
        assert_eq!(surf.column(0, 0).floor_y, 0);

        // Top-of-world y = 319 must not query y = 320 out of range.
        let mut top_light = [0u8; SECTION_VOLUME];
        top_light[voxel_index(0, 15, 0)] = 7;
        let sec19 = ChunkSection {
            section_y: 19,
            voxels: SectionVoxels::Uniform(stone),
            light: SectionLight::from_levels(&top_light),
        };
        let top_chunk =
            ChunkData::new(Dimension::Overworld, ChunkPos::new(0, 0), vec![sec19]).unwrap();
        let top_surf = extract_surface(&top_chunk, None);
        assert_eq!(top_surf.column(0, 0).top_y, 319);
        assert_eq!(top_surf.column(0, 0).floor_y, 304);
        assert_eq!(top_surf.column(0, 0).block_light, 7);
    }
}
