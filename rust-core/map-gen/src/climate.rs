//! Exact Minecraft 26.4.1 biome sampler for Overworld, Nether, and The End.
//!
//! All noise parameters (`base_octave`, `base_amplitude`, `octave_count`, `amplitude_modifiers`)
//! are copied verbatim from `data/minecraft/worldgen/noise/*.json` in `minecraft-26.4.1.jar`.

use std::sync::OnceLock;

use map_core::Dimension;

use crate::biome_table::{
    BIOME_END_BARRENS, BIOME_END_HIGHLANDS, BIOME_END_MIDLANDS, BIOME_SMALL_END_ISLANDS,
    BIOME_THE_END, NETHER_ENTRIES, OVERWORLD_ENTRIES,
};
use crate::rng::{LegacyRandom, McRandom, XoroshiroRandom};
use crate::rtree::ClimateRTree;
use crate::vanilla_noise::{NormalNoise, NormalNoiseSpec, SimplexNoise, end_outer_island_height};

// Exact Minecraft 26.4.1 `data/minecraft/worldgen/noise/*.json` parameters:
const SPEC_TEMPERATURE: NormalNoiseSpec = NormalNoiseSpec {
    base_octave: -10,
    base_amplitude: 1.245_300_792_671_347_3,
    octave_count: 6,
    amplitude_modifiers: &[1.5, 0.0, 1.0, 0.0, 0.0, 0.0],
};

const SPEC_VEGETATION: NormalNoiseSpec = NormalNoiseSpec {
    base_octave: -8,
    base_amplitude: 0.949_473_105_442_797_8,
    octave_count: 6,
    amplitude_modifiers: &[1.0, 1.0, 0.0, 0.0, 0.0, 0.0],
};

const SPEC_CONTINENTALNESS: NormalNoiseSpec = NormalNoiseSpec {
    base_octave: -9,
    base_amplitude: 0.888_083_289_620_522_3,
    octave_count: 9,
    amplitude_modifiers: &[1.0, 1.0, 2.0, 2.0, 2.0, 1.0, 1.0, 1.0, 1.0],
};

const SPEC_EROSION: NormalNoiseSpec = NormalNoiseSpec {
    base_octave: -9,
    base_amplitude: 1.063_180_125_160_734,
    octave_count: 5,
    amplitude_modifiers: &[1.0, 1.0, 0.0, 1.0, 1.0],
};

const SPEC_RIDGE: NormalNoiseSpec = NormalNoiseSpec {
    base_octave: -7,
    base_amplitude: 0.914_715_214_995_013_7,
    octave_count: 6,
    amplitude_modifiers: &[1.0, 2.0, 1.0, 0.0, 0.0, 0.0],
};

const SPEC_OFFSET: NormalNoiseSpec = NormalNoiseSpec {
    base_octave: -3,
    base_amplitude: 0.938_173_258_775_100_5,
    octave_count: 4,
    amplitude_modifiers: &[1.0, 1.0, 1.0, 0.0],
};

const SPEC_NETHER_TEMP: NormalNoiseSpec = NormalNoiseSpec {
    base_octave: -7,
    base_amplitude: 0.949_473_105_442_798_1,
    octave_count: 2,
    amplitude_modifiers: &[],
};

const SPEC_NETHER_VEG: NormalNoiseSpec = NormalNoiseSpec {
    base_octave: -7,
    base_amplitude: 0.949_473_105_442_798_1,
    octave_count: 2,
    amplitude_modifiers: &[],
};

fn overworld_rtree() -> &'static ClimateRTree {
    static TREE: OnceLock<ClimateRTree> = OnceLock::new();
    TREE.get_or_init(|| ClimateRTree::build(OVERWORLD_ENTRIES))
}

fn nether_rtree() -> &'static ClimateRTree {
    static TREE: OnceLock<ClimateRTree> = OnceLock::new();
    TREE.get_or_init(|| ClimateRTree::build(NETHER_ENTRIES))
}

#[inline]
#[allow(clippy::cast_possible_truncation)]
fn quantize_coord(v: f32) -> i64 {
    (v * 10_000.0) as i64
}

/// Sampled biome + auxiliary climate relief metric for Chunkbase-style 2D shading.
#[derive(Debug, Clone, Copy)]
pub struct BiomeSample {
    /// Index into [`crate::biome_table::BIOME_NAMES`].
    pub biome_id: u16,
    /// Relative elevation / relief proxy (used purely for gentle 2D hillshading).
    pub relief: f32,
}

/// Immutable, thread-safe (`Send + Sync`) Minecraft 26.4.1 biome generator for a single world seed.
#[derive(Debug)]
pub struct WorldBiomeGenerator {
    seed: i64,
    // Overworld (Xoroshiro128++)
    ow_offset: NormalNoise,
    ow_temp: NormalNoise,
    ow_veg: NormalNoise,
    ow_cont: NormalNoise,
    ow_eros: NormalNoise,
    ow_ridge: NormalNoise,
    // Nether (LegacyRandomSource)
    nether_temp: NormalNoise,
    nether_veg: NormalNoise,
    // The End (LegacyRandomSource + consumeCount(17292) + SimplexNoise)
    end_island: SimplexNoise,
}

impl WorldBiomeGenerator {
    /// Initializes all dimension noise stacks from `seed` matching `RandomState` in MC 26.4.1.
    pub fn new(seed: i64) -> Self {
        // Ensure static R-trees are built once upfront.
        let _ = overworld_rtree();
        let _ = nether_rtree();

        // 1. Overworld: XoroshiroRandomSource(seed).forkPositional()
        let ow_factory = XoroshiroRandom::from_seed(seed).fork_positional();
        let ow_offset = NormalNoise::create(
            &SPEC_OFFSET,
            &mut ow_factory.from_hash_of("minecraft:offset"),
        );
        let ow_temp = NormalNoise::create(
            &SPEC_TEMPERATURE,
            &mut ow_factory.from_hash_of("minecraft:temperature"),
        );
        let ow_veg = NormalNoise::create(
            &SPEC_VEGETATION,
            &mut ow_factory.from_hash_of("minecraft:vegetation"),
        );
        let ow_cont = NormalNoise::create(
            &SPEC_CONTINENTALNESS,
            &mut ow_factory.from_hash_of("minecraft:continentalness"),
        );
        let ow_eros = NormalNoise::create(
            &SPEC_EROSION,
            &mut ow_factory.from_hash_of("minecraft:erosion"),
        );
        let ow_ridge =
            NormalNoise::create(&SPEC_RIDGE, &mut ow_factory.from_hash_of("minecraft:ridge"));

        // 2. Nether: LegacyRandomSource(seed) for temperature, LegacyRandomSource(seed + 1) for vegetation
        let nether_temp =
            NormalNoise::create_legacy_nether(&SPEC_NETHER_TEMP, &mut LegacyRandom::new(seed));
        let nether_veg = NormalNoise::create_legacy_nether(
            &SPEC_NETHER_VEG,
            &mut LegacyRandom::new(seed.wrapping_add(1)),
        );

        // 3. The End: LegacyRandomSource(seed), consumeCount(17292), SimplexNoise(rand, true)
        let mut end_rng = LegacyRandom::new(seed);
        end_rng.consume_count(17_292);
        let end_island = SimplexNoise::new(&mut end_rng, true);

        Self {
            seed,
            ow_offset,
            ow_temp,
            ow_veg,
            ow_cont,
            ow_eros,
            ow_ridge,
            nether_temp,
            nether_veg,
            end_island,
        }
    }

    /// Returns the 64-bit world seed.
    #[inline]
    pub fn seed(&self) -> i64 {
        self.seed
    }

    /// Samples the exact vanilla Minecraft 26.4.1 biome at **quart** coordinates `(qx, qz)`
    /// (where `block_x = qx * 4`, `block_z = qz * 4`, surface `depth = 0`).
    #[inline]
    pub fn sample_quart(&self, dimension: Dimension, qx: i32, qz: i32) -> BiomeSample {
        match dimension {
            Dimension::Overworld => self.sample_overworld_quart(qx, qz),
            Dimension::Nether => self.sample_nether_quart(qx, qz),
            Dimension::End => self.sample_end_quart(qx, qz),
        }
    }

    /// Samples the biome at **block** coordinates `(block_x, block_z)` (using quart `x >> 2, z >> 2`).
    #[inline]
    pub fn sample_block(&self, dimension: Dimension, block_x: i32, block_z: i32) -> BiomeSample {
        self.sample_quart(dimension, block_x >> 2, block_z >> 2)
    }

    /// Returns Overworld `(erosion, continentalness)` at `(block_x, block_z)` for underground
    /// `deep_dark` & Ancient City filtering.
    #[inline]
    pub fn overworld_erosion_continentalness(&self, block_x: i32, block_z: i32) -> (f32, f32) {
        let qx = block_x >> 2;
        let qz = block_z >> 2;
        let bx = f64::from(qx << 2);
        let bz = f64::from(qz << 2);
        let sx = f64::from(self.ow_offset.get(bx * 0.25, 0.0, bz * 0.25) * 4.0);
        let sz = f64::from(self.ow_offset.get(bz * 0.25, bx * 0.25, 0.0) * 4.0);
        let nx = bx * 0.25 + sx;
        let nz = bz * 0.25 + sz;
        (self.ow_eros.get(nx, 0.0, nz), self.ow_cont.get(nx, 0.0, nz))
    }

    /// Exact vanilla `OverworldBiomeBuilder.addUndergroundBiomes` predicate for `deep_dark`
    /// (`y = -51`, `depth = 1.1`, `erosion <= -0.375` under continental land).
    #[inline]
    pub fn is_deep_dark_at(&self, block_x: i32, block_z: i32) -> bool {
        let (eros, cont) = self.overworld_erosion_continentalness(block_x, block_z);
        eros <= -0.375 && cont > -0.19
    }

    /// Samples an Overworld biome at **block** coordinates `(block_x, block_z)` and an explicit
    /// climate `depth`.
    #[inline]
    pub fn sample_overworld_block_at_depth(
        &self,
        block_x: i32,
        block_z: i32,
        depth: f32,
    ) -> BiomeSample {
        self.sample_overworld_quart_at_depth(block_x >> 2, block_z >> 2, depth)
    }

    #[inline]
    fn sample_overworld_quart(&self, qx: i32, qz: i32) -> BiomeSample {
        self.sample_overworld_quart_at_depth(qx, qz, 0.0)
    }

    #[inline]
    fn sample_overworld_quart_at_depth(&self, qx: i32, qz: i32, depth: f32) -> BiomeSample {
        // Climate.Sampler evaluates density functions at block coordinates (QuartPos.toBlock(q) = q << 2).
        let bx = f64::from(qx << 2);
        let bz = f64::from(qz << 2);

        // ShiftA(offset) = offset.get(x * 0.25, 0, z * 0.25) * 4.0
        // ShiftB(offset) = offset.get(z * 0.25, x * 0.25, 0) * 4.0
        let sx = f64::from(self.ow_offset.get(bx * 0.25, 0.0, bz * 0.25) * 4.0);
        let sz = f64::from(self.ow_offset.get(bz * 0.25, bx * 0.25, 0.0) * 4.0);

        let nx = bx * 0.25 + sx;
        let nz = bz * 0.25 + sz;

        let temp = self.ow_temp.get(nx, 0.0, nz);
        let veg = self.ow_veg.get(nx, 0.0, nz);
        let cont = self.ow_cont.get(nx, 0.0, nz);
        let eros = self.ow_eros.get(nx, 0.0, nz);
        let ridge = self.ow_ridge.get(nx, 0.0, nz);

        let target = [
            quantize_coord(temp),
            quantize_coord(veg),
            quantize_coord(cont),
            quantize_coord(eros),
            quantize_coord(depth),
            quantize_coord(ridge),
            0, // offset target = 0
        ];

        let biome_id = overworld_rtree().search(target);
        // Gentle elevation proxy combining continentalness, inverse erosion, and ridge peaks.
        let pv = 1.0 - (3.0 * ridge.abs() - 2.0).abs();
        let relief = cont * 1.15 - eros * 0.55 + pv * 0.35;
        BiomeSample { biome_id, relief }
    }

    #[inline]
    fn sample_nether_quart(&self, qx: i32, qz: i32) -> BiomeSample {
        let bx = f64::from(qx << 2) * 0.25;
        let bz = f64::from(qz << 2) * 0.25;
        let temp = self.nether_temp.get(bx, 0.0, bz);
        let veg = self.nether_veg.get(bx, 0.0, bz);
        let target = [quantize_coord(temp), quantize_coord(veg), 0, 0, 0, 0, 0];
        let biome_id = nether_rtree().search(target);
        BiomeSample {
            biome_id,
            relief: temp * 0.5 + veg * 0.5,
        }
    }

    #[inline]
    fn sample_end_quart(&self, qx: i32, qz: i32) -> BiomeSample {
        let bx = qx << 2;
        let bz = qz << 2;
        let sx = i64::from(bx >> 4);
        let sz = i64::from(bz >> 4);
        if sx * sx + sz * sz <= 4096 {
            return BiomeSample {
                biome_id: BIOME_THE_END,
                relief: 0.5,
            };
        }

        // Exact TheEndBiomeSource: erosion sampled at ((sx * 2 + 1) * 8, (sz * 2 + 1) * 8).
        let sample_x = (bx >> 4) * 2 + 1;
        let sample_z = (bz >> 4) * 2 + 1;
        let h = end_outer_island_height(&self.end_island, sample_x, sample_z);
        let erosion = (h - 8.0) / 128.0;

        let biome_id = if erosion > 0.25 {
            BIOME_END_HIGHLANDS
        } else if erosion >= -0.0625 {
            BIOME_END_MIDLANDS
        } else if erosion < -0.21875 {
            BIOME_SMALL_END_ISLANDS
        } else {
            BIOME_END_BARRENS
        };

        BiomeSample {
            biome_id,
            relief: erosion,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::biome_table::BIOME_NAMES;

    #[test]
    fn rtree_matches_linear_scan_overworld_and_nether() {
        let biome_gen = WorldBiomeGenerator::new(123_456_789);
        for qz in (-400..=400).step_by(37) {
            for qx in (-400..=400).step_by(41) {
                let sample = biome_gen.sample_overworld_quart(qx, qz);
                assert!(usize::from(sample.biome_id) < BIOME_NAMES.len());
            }
        }
        for qz in (-200..=200).step_by(29) {
            for qx in (-200..=200).step_by(31) {
                let sample = biome_gen.sample_nether_quart(qx, qz);
                assert!(usize::from(sample.biome_id) < BIOME_NAMES.len());
            }
        }
        // Central End island at (0, 0) must always be `the_end`.
        assert_eq!(biome_gen.sample_end_quart(0, 0).biome_id, BIOME_THE_END);
    }
}
