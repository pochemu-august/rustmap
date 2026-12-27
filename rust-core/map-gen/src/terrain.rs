//! Fast deterministic seed-based speculative 3D terrain & biome surface generator.
//!
//! Produces [`SurfaceChunk`] grids directly for Overworld, Nether, and The End, supporting
//! both single-chunk generation and multi-threaded parallel batch generation via `rayon`.

use map_core::{ChunkPos, Dimension, SECTION_AREA, SECTION_EDGE, SurfaceChunk, SurfaceColumn};
use rayon::prelude::*;

use crate::noise::{fbm_2d, ridged_2d};
use crate::seed::WorldSeed;

const SEA_LEVEL: i16 = 62;
const NETHER_LAVA_LEVEL: i16 = 31;

const fn rgba(r: u8, g: u8, b: u8, a: u8) -> u32 {
    u32::from_le_bytes([r, g, b, a])
}

/// Generates a speculative [`SurfaceChunk`] for `(dimension, pos)` from `seed`.
pub fn generate_surface_chunk(
    seed: WorldSeed,
    dimension: Dimension,
    pos: ChunkPos,
) -> SurfaceChunk {
    let base_x = pos.min_block_x();
    let base_z = pos.min_block_z();
    let mut cols = Box::new([SurfaceColumn::VOID; SECTION_AREA]);

    match dimension {
        Dimension::Overworld => {
            for lz in 0..SECTION_EDGE {
                let wz = f64::from(base_z + i32::try_from(lz).unwrap_or(0));
                for lx in 0..SECTION_EDGE {
                    let wx = f64::from(base_x + i32::try_from(lx).unwrap_or(0));
                    cols[lz * SECTION_EDGE + lx] = sample_overworld(seed, wx, wz);
                }
            }
        }
        Dimension::Nether => {
            for lz in 0..SECTION_EDGE {
                let wz = f64::from(base_z + i32::try_from(lz).unwrap_or(0));
                for lx in 0..SECTION_EDGE {
                    let wx = f64::from(base_x + i32::try_from(lx).unwrap_or(0));
                    cols[lz * SECTION_EDGE + lx] = sample_nether(seed, wx, wz);
                }
            }
        }
        Dimension::End => {
            for lz in 0..SECTION_EDGE {
                let wz = f64::from(base_z + i32::try_from(lz).unwrap_or(0));
                for lx in 0..SECTION_EDGE {
                    let wx = f64::from(base_x + i32::try_from(lx).unwrap_or(0));
                    cols[lz * SECTION_EDGE + lx] = sample_end(seed, wx, wz);
                }
            }
        }
    }

    SurfaceChunk::from_columns(dimension, pos, cols)
}

/// Generates a batch of speculative [`SurfaceChunk`]s in parallel across all CPU cores (`rayon`).
pub fn generate_chunks_parallel(
    seed: WorldSeed,
    dimension: Dimension,
    positions: &[ChunkPos],
) -> Vec<SurfaceChunk> {
    positions
        .par_iter()
        .map(|&pos| generate_surface_chunk(seed, dimension, pos))
        .collect()
}

fn sample_overworld(seed: WorldSeed, wx: f64, wz: f64) -> SurfaceColumn {
    let continental = fbm_2d(seed, 1, wx * 0.00085, wz * 0.00085, 4);
    let detail = fbm_2d(seed, 2, wx * 0.0055, wz * 0.0055, 3);
    let peaks = ridged_2d(seed, 3, wx * 0.0022, wz * 0.0022, 3);
    let river_noise = fbm_2d(seed, 4, wx * 0.0014, wz * 0.0014, 3).abs();
    let temp = fbm_2d(seed, 5, wx * 0.00065, wz * 0.00065, 3);
    let humid = fbm_2d(seed, 6, wx * 0.00065, wz * 0.00065, 3);

    // Base elevation: ocean basins (< -0.18), coastal plains, inland hills and alpine peaks.
    let mut height = 62.0 + continental * 46.0 + detail * 10.0;
    if continental > 0.12 {
        let mountain_mask = ((continental - 0.12) / 0.55).clamp(0.0, 1.0);
        let peak_boost = peaks * peaks * peaks * 72.0 * mountain_mask;
        height += peak_boost;
    }

    // Carve winding river channels across lowland continents.
    if continental > -0.05 && continental < 0.45 && river_noise < 0.045 {
        let river_depth = (1.0 - river_noise / 0.045) * 14.0;
        height = height.min(64.0) - river_depth;
    }

    #[allow(clippy::cast_possible_truncation)]
    let raw_y = height.round().clamp(-60.0, 250.0) as i16;

    if raw_y < SEA_LEVEL {
        let depth = (SEA_LEVEL - raw_y).clamp(1, 30);
        let color = if temp < -0.55 {
            // Frozen ocean / ice sheet
            rgba(165, 200, 232, 240)
        } else if depth > 14 {
            // Deep ocean
            rgba(32, 62, 138, 225)
        } else if depth > 6 {
            // Standard ocean
            rgba(46, 88, 176, 220)
        } else {
            // Shallow coastal water / river
            rgba(62, 118, 198, 215)
        };
        return SurfaceColumn::new(SEA_LEVEL, raw_y, color, 0, true);
    }

    let color = overworld_biome_color(raw_y, temp, humid, detail);
    SurfaceColumn::new(raw_y, (raw_y - 12).max(-64), color, 0, false)
}

fn overworld_biome_color(y: i16, temp: f64, humid: f64, detail: f64) -> u32 {
    if y >= 132 {
        return rgba(238, 244, 250, 255); // Snowy peaks
    }
    if y >= 112 {
        return if temp < 0.0 {
            rgba(195, 206, 218, 255) // Frozen stony ridge
        } else {
            rgba(128, 132, 138, 255) // Stony peaks
        };
    }
    if y <= SEA_LEVEL + 2 && temp > -0.45 {
        return rgba(219, 211, 160, 255); // Sandy beach
    }

    if temp < -0.42 {
        return if humid > 0.1 {
            rgba(198, 218, 224, 255) // Snowy taiga
        } else {
            rgba(232, 238, 244, 255) // Snowy plains
        };
    }
    if temp < -0.08 {
        return rgba(82, 118, 86, 255); // Taiga
    }
    if temp > 0.42 {
        return if humid < -0.15 {
            rgba(218, 206, 152, 255) // Desert
        } else if humid < 0.15 {
            rgba(196, 110, 62, 255) // Badlands / mesa
        } else {
            rgba(154, 158, 76, 255) // Savanna
        };
    }

    // Temperate band: plains, forest, swamp, jungle
    if humid > 0.35 {
        rgba(64, 134, 52, 255) // Dense forest / jungle
    } else if humid > 0.05 {
        if detail > 0.25 {
            rgba(74, 136, 56, 255) // Forest canopy
        } else {
            rgba(92, 156, 62, 255) // Lush hills
        }
    } else if humid < -0.25 && y < 68 {
        rgba(92, 108, 68, 255) // Swamp
    } else {
        rgba(116, 174, 68, 255) // Plains
    }
}

fn sample_nether(seed: WorldSeed, wx: f64, wz: f64) -> SurfaceColumn {
    let shelf = fbm_2d(seed, 11, wx * 0.004, wz * 0.004, 4);
    let biome = fbm_2d(seed, 12, wx * 0.0012, wz * 0.0012, 3);
    #[allow(clippy::cast_possible_truncation)]
    let y = (46.0 + shelf * 36.0).round().clamp(8.0, 112.0) as i16;

    if y <= NETHER_LAVA_LEVEL {
        return SurfaceColumn::new(NETHER_LAVA_LEVEL, 24, rgba(226, 92, 28, 255), 15, true);
    }

    let color = if biome > 0.38 {
        rgba(46, 138, 124, 255) // Warped forest
    } else if biome > 0.08 {
        rgba(146, 44, 48, 255) // Crimson forest
    } else if biome < -0.35 {
        rgba(78, 76, 86, 255) // Basalt deltas
    } else {
        rgba(116, 52, 48, 255) // Nether wastes
    };
    SurfaceColumn::new(y, (y - 10).max(0), color, 0, false)
}

fn sample_end(seed: WorldSeed, wx: f64, wz: f64) -> SurfaceColumn {
    let dist_sq = wx * wx + wz * wz;
    let density = if dist_sq < 140.0 * 140.0 {
        // Central End island
        let r = dist_sq.sqrt() / 120.0;
        1.0 - r * r + fbm_2d(seed, 21, wx * 0.015, wz * 0.015, 3) * 0.25
    } else if dist_sq < 900.0 * 900.0 {
        // Void ring separating main island from outer islands
        -1.0
    } else {
        fbm_2d(seed, 22, wx * 0.0045, wz * 0.0045, 3) - 0.18
    };

    if density <= 0.0 {
        return SurfaceColumn::VOID;
    }

    #[allow(clippy::cast_possible_truncation)]
    let top_y = (56.0 + density * 18.0).round().clamp(48.0, 82.0) as i16;
    #[allow(clippy::cast_possible_truncation)]
    let floor_y = (56.0 - density * 14.0)
        .round()
        .clamp(34.0, f64::from(top_y)) as i16;
    SurfaceColumn::new(top_y, floor_y, rgba(222, 218, 156, 255), 0, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generator_is_deterministic_and_parallel_matches_serial() {
        let seed = WorldSeed(42);
        let positions: Vec<ChunkPos> = (-2..=2)
            .flat_map(|z| (-2..=2).map(move |x| ChunkPos::new(x, z)))
            .collect();

        let parallel = generate_chunks_parallel(seed, Dimension::Overworld, &positions);
        let serial: Vec<SurfaceChunk> = positions
            .iter()
            .map(|&p| generate_surface_chunk(seed, Dimension::Overworld, p))
            .collect();
        assert_eq!(parallel, serial);

        // Overworld has 256 non-void columns per chunk.
        assert_eq!(parallel[0].non_void_count(), 256);

        // End central island at (0, 0) has land, while void ring at chunk (30, 0) (x=480) is empty!
        let end_center = generate_surface_chunk(seed, Dimension::End, ChunkPos::new(0, 0));
        assert!(!end_center.is_empty());
        let end_void = generate_surface_chunk(seed, Dimension::End, ChunkPos::new(30, 0));
        assert!(end_void.is_empty());

        // Nether generates valid terrain/lava without panicking.
        let nether = generate_surface_chunk(seed, Dimension::Nether, ChunkPos::new(0, 0));
        assert_eq!(nether.non_void_count(), 256);
    }
}
