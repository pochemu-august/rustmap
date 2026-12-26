//! Levels of detail (`Lod0`..=`Lod4`) and deterministic 16×16 surface downsampling.

use map_core::{COLUMN_VOID_Y, SECTION_EDGE, SurfaceChunk};

use crate::buffer::pack_rgba;

/// Discrete power-of-two level of detail for a 16×16 chunk surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum LodLevel {
    /// Full resolution: 1×1 block cells (16×16 grid).
    #[default]
    Lod0 = 0,
    /// Half resolution: 2×2 block cells (8×8 grid).
    Lod1 = 1,
    /// Quarter resolution: 4×4 block cells (4×4 grid).
    Lod2 = 2,
    /// Eighth resolution: 8×8 block cells (2×2 grid).
    Lod3 = 3,
    /// Chunk summary: 16×16 block cell (1×1 grid).
    Lod4 = 4,
}

impl LodLevel {
    /// All supported LOD levels from finest to coarsest.
    pub const ALL: [Self; 5] = [Self::Lod0, Self::Lod1, Self::Lod2, Self::Lod3, Self::Lod4];

    /// Parses a numeric LOD level (`0..=4`).
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Lod0),
            1 => Some(Self::Lod1),
            2 => Some(Self::Lod2),
            3 => Some(Self::Lod3),
            4 => Some(Self::Lod4),
            _ => None,
        }
    }

    /// Numeric id (`0..=4`).
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// Side length of one LOD cell in blocks (`1, 2, 4, 8, 16`).
    pub const fn step(self) -> usize {
        1usize << (self as u8)
    }

    /// Number of LOD cells along each horizontal chunk axis (`16, 8, 4, 2, 1`).
    pub const fn grid_size(self) -> usize {
        SECTION_EDGE >> (self as u8)
    }
}

/// Aggregated height, floor, colour and light of a single LOD cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LodCell {
    /// Top block Y, or [`COLUMN_VOID_Y`] when every source column in the cell is void.
    pub top_y: i16,
    /// Lowest contiguous floor Y among non-void source columns in the cell.
    pub floor_y: i16,
    /// Component-averaged RGBA colour of non-void source columns.
    pub rgba: u32,
    /// Maximum block light (`0..=15`) across non-void source columns.
    pub block_light: u8,
}

impl LodCell {
    /// Empty / void cell constant.
    pub const VOID: Self = Self {
        top_y: COLUMN_VOID_Y,
        floor_y: COLUMN_VOID_Y,
        rgba: 0,
        block_light: 0,
    };

    /// Whether this cell contains no geometry.
    pub const fn is_void(self) -> bool {
        self.top_y == COLUMN_VOID_Y
    }
}

/// Downsampled `grid_size × grid_size` view of a [`SurfaceChunk`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LodGrid {
    lod: LodLevel,
    size: usize,
    cells: Vec<LodCell>,
}

impl LodGrid {
    /// Downsamples `surface` to `lod`.
    pub fn downsample(surface: &SurfaceChunk, lod: LodLevel) -> Self {
        let step = lod.step();
        let size = lod.grid_size();
        let mut cells = Vec::with_capacity(size * size);

        for gz in 0..size {
            for gx in 0..size {
                cells.push(aggregate_cell(surface, gx * step, gz * step, step));
            }
        }
        Self { lod, size, cells }
    }

    /// LOD level of this grid.
    pub const fn lod(&self) -> LodLevel {
        self.lod
    }

    /// Number of cells per axis (`16, 8, 4, 2, 1`).
    pub const fn size(&self) -> usize {
        self.size
    }

    /// Cell at grid coordinates `(gx, gz)` (`0..size`).
    ///
    /// # Panics
    ///
    /// Panics if `gx >= self.size()` or `gz >= self.size()`.
    pub fn cell(&self, gx: usize, gz: usize) -> LodCell {
        assert!(gx < self.size && gz < self.size);
        self.cells[gz * self.size + gx]
    }
}

fn aggregate_cell(surface: &SurfaceChunk, start_x: usize, start_z: usize, step: usize) -> LodCell {
    let mut count = 0i32;
    let mut sum_top = 0i32;
    let mut min_floor = i16::MAX;
    let mut sum_r = 0u32;
    let mut sum_g = 0u32;
    let mut sum_b = 0u32;
    let mut sum_a = 0u32;
    let mut max_light = 0u8;

    for dz in 0..step {
        for dx in 0..step {
            let col = surface.column(start_x + dx, start_z + dz);
            if col.is_void() {
                continue;
            }
            count += 1;
            sum_top += i32::from(col.top_y);
            min_floor = min_floor.min(col.floor_y);
            let [r, g, b, a] = col.rgba.to_le_bytes();
            sum_r += u32::from(r);
            sum_g += u32::from(g);
            sum_b += u32::from(b);
            sum_a += u32::from(a);
            max_light = max_light.max(col.block_light);
        }
    }

    if count == 0 {
        return LodCell::VOID;
    }

    let ucount = u32::try_from(count).unwrap_or(1);
    let mean_top = i16::try_from(sum_top.div_euclid(count)).unwrap_or(0);
    let r = u8::try_from(sum_r / ucount).unwrap_or(0);
    let g = u8::try_from(sum_g / ucount).unwrap_or(0);
    let b = u8::try_from(sum_b / ucount).unwrap_or(0);
    let a = u8::try_from(sum_a / ucount).unwrap_or(0);

    LodCell {
        top_y: mean_top,
        floor_y: min_floor.min(mean_top),
        rgba: pack_rgba(r, g, b, a),
        block_light: max_light,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map_core::{ChunkPos, Dimension, SECTION_AREA, SurfaceColumn};

    #[test]
    fn lod_metadata_and_roundtrip() {
        let steps = [1, 2, 4, 8, 16];
        let sizes = [16, 8, 4, 2, 1];
        for (idx, lod) in LodLevel::ALL.into_iter().enumerate() {
            let raw = u8::try_from(idx).unwrap();
            assert_eq!(lod.id(), raw);
            assert_eq!(LodLevel::from_u8(raw), Some(lod));
            assert_eq!(lod.step(), steps[idx]);
            assert_eq!(lod.grid_size(), sizes[idx]);
            assert_eq!(lod.step() * lod.grid_size(), 16);
        }
        assert_eq!(LodLevel::from_u8(5), None);
    }

    #[test]
    fn downsample_averages_heights_colours_and_preserves_void() {
        let mut cols = Box::new([SurfaceColumn::VOID; SECTION_AREA]);
        // Populate only top-left 2×2 block (`(0..2, 0..2)`) with 2 non-void columns and 2 void,
        // plus `(6, 10)` so non-zero `(gx = 3, gz = 5)` coordinate scaling is exercised:
        cols[0] = SurfaceColumn::new(60, 50, pack_rgba(100, 200, 40, 255), 5, false);
        cols[1] = SurfaceColumn::new(64, 58, pack_rgba(140, 100, 80, 255), 12, false);
        cols[10 * 16 + 6] = SurfaceColumn::new(80, 75, pack_rgba(10, 20, 30, 255), 3, false);

        let surface = SurfaceChunk::from_columns(Dimension::Overworld, ChunkPos::new(0, 0), cols);
        let grid = LodGrid::downsample(&surface, LodLevel::Lod1);
        assert_eq!(grid.lod(), LodLevel::Lod1);
        assert_eq!(grid.size(), 8);

        let c00 = grid.cell(0, 0);
        assert!(!c00.is_void());
        assert_eq!(c00.top_y, 62);
        assert_eq!(c00.floor_y, 50);
        assert_eq!(c00.rgba, pack_rgba(120, 150, 60, 255));
        assert_eq!(c00.block_light, 12);

        let c35 = grid.cell(3, 5);
        assert_eq!(c35.top_y, 80);
        assert_eq!(c35.floor_y, 75);

        // Adjacent 2×2 cell has only void columns.
        assert!(grid.cell(1, 0).is_void());

        // Lod4 summarizes all 3 non-void columns into 1 cell (`(60 + 64 + 80) / 3 = 68`).
        let g4 = LodGrid::downsample(&surface, LodLevel::Lod4);
        assert_eq!(g4.size(), 1);
        assert_eq!(g4.cell(0, 0).top_y, 68);
        assert_eq!(g4.cell(0, 0).floor_y, 50);
    }

    #[test]
    fn downsample_handles_negative_elevations_accurately() {
        let mut cols = Box::new([SurfaceColumn::VOID; SECTION_AREA]);
        cols[0] = SurfaceColumn::new(-60, -64, pack_rgba(50, 50, 50, 255), 0, false);
        cols[1] = SurfaceColumn::new(-58, -64, pack_rgba(50, 50, 50, 255), 0, false);
        let surface = SurfaceChunk::from_columns(Dimension::Overworld, ChunkPos::new(0, 0), cols);
        let g1 = LodGrid::downsample(&surface, LodLevel::Lod1);
        assert_eq!(g1.cell(0, 0).top_y, -59);
        assert_eq!(g1.cell(0, 0).floor_y, -64);
    }
}
