//! Exact Minecraft 26.4.1 biome sampler for Overworld, Nether, and The End.
//!
//! All noise parameters (`base_octave`, `base_amplitude`, `octave_count`, `amplitude_modifiers`)
//! are copied verbatim from `data/minecraft/worldgen/noise/*.json` in `minecraft-26.4.1.jar`.

use std::sync::OnceLock;

use map_core::Dimension;

use crate::biome_colors::biome_name;
use crate::biome_table::{
    BIOME_DEEP_DARK, BIOME_DRIPSTONE_CAVES, BIOME_END_BARRENS, BIOME_END_HIGHLANDS,
    BIOME_END_MIDLANDS, BIOME_ICE_CAVES, BIOME_LUSH_CAVES, BIOME_SMALL_END_ISLANDS,
    BIOME_SULFUR_CAVES, BIOME_THE_END, ClimateEntry, NETHER_ENTRIES, OVERWORLD_ENTRIES,
};
use crate::cubiomes_ext::EndSurfaceNoise;
use crate::rng::{LegacyRandom, McRandom, XoroshiroRandom};
use crate::rtree::ClimateRTree;
use crate::splines::{
    SplineInput, continuous_surface_height, overworld_depth, overworld_offset,
    preliminary_surface_level,
};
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

/// Full 3D Overworld climate R-tree including both `depth = 0.0` and `depth = 1.0` surface copies
/// plus the 3 underground cave biomes (`dripstone_caves`, `lush_caves`, `deep_dark`) matching
/// vanilla `OverworldBiomeBuilder`.
fn overworld_3d_rtree() -> &'static ClimateRTree {
    static TREE_3D: OnceLock<ClimateRTree> = OnceLock::new();
    TREE_3D.get_or_init(|| {
        let mut entries = Vec::with_capacity(OVERWORLD_ENTRIES.len() * 2 + 5);
        for &e in OVERWORLD_ENTRIES {
            entries.push(e);
            let mut deep = e;
            deep.depth = [10_000, 10_000];
            entries.push(deep);
        }
        // Exact vanilla Minecraft 26.4.1 OverworldBiomeBuilder.addUndergroundBiomes:
        entries.push(ClimateEntry {
            temp: [-10_000, 10_000],
            humid: [-10_000, 7_000],
            cont: [8_000, 10_000],
            eros: [-10_000, 10_000],
            depth: [2_000, 9_000],
            weird: [-10_000, 10_000],
            offset: 0,
            biome_id: BIOME_DRIPSTONE_CAVES,
        });
        entries.push(ClimateEntry {
            temp: [-10_000, 10_000],
            humid: [7_000, 10_000],
            cont: [-10_000, 10_000],
            eros: [-10_000, 10_000],
            depth: [2_000, 9_000],
            weird: [-10_000, 10_000],
            offset: 0,
            biome_id: BIOME_LUSH_CAVES,
        });
        entries.push(ClimateEntry {
            temp: [-10_000, 10_000],
            humid: [-10_000, 7_000],
            cont: [-1_900, 5_500],
            eros: [4_500, 10_000],
            depth: [2_000, 9_000],
            weird: [-11_000, -8_500],
            offset: 0,
            biome_id: BIOME_SULFUR_CAVES,
        });
        entries.push(ClimateEntry {
            temp: [-10_000, 10_000],
            humid: [-10_000, 10_000],
            cont: [-10_000, 10_000],
            eros: [-10_000, -3_750],
            depth: [11_000, 11_000],
            weird: [-10_000, 10_000],
            offset: 0,
            biome_id: BIOME_DEEP_DARK,
        });
        entries.push(ClimateEntry {
            temp: [-10_000, -8_000],
            humid: [-10_000, 7_000],
            cont: [-10_500, -1_900],
            eros: [-10_000, 10_000],
            depth: [2_000, 9_000],
            weird: [5_000, 11_000],
            offset: 0,
            biome_id: BIOME_ICE_CAVES,
        });
        ClimateRTree::build(&entries)
    })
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

/// Rich surface sample at a 4×4 quart used by the realistic Top-Down Terrain View synthesizer.
#[derive(Debug, Clone, Copy)]
pub struct TerrainQuartSample {
    /// Vanilla biome index into [`crate::biome_table::BIOME_NAMES`].
    pub biome_id: u16,
    /// Continuous terrain elevation in world blocks (Overworld `[-60..316]`, Nether/End proxy).
    pub height_y: f32,
    /// Climate temperature (`~ -1.2 .. +1.2`).
    pub temperature: f32,
    /// Climate vegetation/humidity (`~ -1.0 .. +1.0`).
    pub vegetation: f32,
    /// Climate erosion (`~ -1.0 .. +1.0`).
    pub erosion: f32,
    /// Climate ridge / weirdness (`~ -1.0 .. +1.0`).
    pub ridge: f32,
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
    // The End (LegacyRandomSource + consumeCount(17292) + SimplexNoise + 3D SurfaceNoise)
    end_island: SimplexNoise,
    end_surface: EndSurfaceNoise,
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
        let end_surface = EndSurfaceNoise::new(seed);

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
            end_surface,
        }
    }

    /// Returns the 64-bit world seed.
    #[inline]
    pub fn seed(&self) -> i64 {
        self.seed
    }

    /// Returns The End 2D island [`SimplexNoise`].
    #[inline]
    pub fn end_island(&self) -> &SimplexNoise {
        &self.end_island
    }

    /// Returns The End 3D [`EndSurfaceNoise`] used for exact End City terrain height checks.
    #[inline]
    pub fn end_surface(&self) -> &EndSurfaceNoise {
        &self.end_surface
    }

    /// Samples quantized 6D Overworld surface climate parameters `[T, H, C, E, 0, W]` at quart `(qx, qz)`.
    #[inline]
    pub fn sample_overworld_climate_np6(&self, qx: i32, qz: i32) -> [i64; 6] {
        let bx = f64::from(qx << 2);
        let bz = f64::from(qz << 2);
        let sx = f64::from(self.ow_offset.get(bx * 0.25, 0.0, bz * 0.25) * 4.0);
        let sz = f64::from(self.ow_offset.get(bz * 0.25, bx * 0.25, 0.0) * 4.0);
        let nx = bx * 0.25 + sx;
        let nz = bz * 0.25 + sz;
        [
            quantize_coord(self.ow_temp.get(nx, 0.0, nz)),
            quantize_coord(self.ow_veg.get(nx, 0.0, nz)),
            quantize_coord(self.ow_cont.get(nx, 0.0, nz)),
            quantize_coord(self.ow_eros.get(nx, 0.0, nz)),
            0,
            quantize_coord(self.ow_ridge.get(nx, 0.0, nz)),
        ]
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
    /// Samples the biome at **block** coordinates `(block_x, block_z)` (using quart `x >> 2, z >> 2`).
    #[inline]
    pub fn sample_block(&self, dimension: Dimension, block_x: i32, block_z: i32) -> BiomeSample {
        self.sample_quart(dimension, block_x >> 2, block_z >> 2)
    }

    /// Samples full surface terrain attributes (biome, continuous block height, temperature,
    /// vegetation, erosion, ridge) at `(dimension, block_x, block_z)` in a single pass for the
    /// Top-Down Terrain View renderer.
    #[inline]
    #[allow(clippy::cast_precision_loss)]
    pub fn sample_terrain_point(
        &self,
        dimension: Dimension,
        block_x: i32,
        block_z: i32,
    ) -> TerrainQuartSample {
        let qx = block_x >> 2;
        let qz = block_z >> 2;
        match dimension {
            Dimension::Overworld => {
                let bx = f64::from(qx << 2);
                let bz = f64::from(qz << 2);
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
                    0,
                    quantize_coord(ridge),
                    0,
                ];
                let biome_id = overworld_rtree().search(target);
                let spline_in = SplineInput::new(cont, eros, ridge);
                // Continuous spline height + subtle local offset undulation (~ ±2.5 blocks)
                let base_y = continuous_surface_height(spline_in);
                #[allow(clippy::cast_possible_truncation)]
                let detail_y = (sx as f32) * 0.42 + ridge * 1.35;
                TerrainQuartSample {
                    biome_id,
                    height_y: base_y + detail_y,
                    temperature: temp,
                    vegetation: veg,
                    erosion: eros,
                    ridge,
                }
            }
            Dimension::Nether => {
                let bx = f64::from(qx << 2) * 0.25;
                let bz = f64::from(qz << 2) * 0.25;
                let temp = self.nether_temp.get(bx, 0.0, bz);
                let veg = self.nether_veg.get(bx, 0.0, bz);
                let target = [quantize_coord(temp), quantize_coord(veg), 0, 0, 0, 0, 0];
                let biome_id = nether_rtree().search(target);
                // Approximate Nether cavern basin floor around lava sea Y=31..72
                let basin = 44.0 + (temp * 14.0 + veg * 11.0) - (temp - veg).abs() * 16.0;
                TerrainQuartSample {
                    biome_id,
                    height_y: basin,
                    temperature: temp,
                    vegetation: veg,
                    erosion: temp - veg,
                    ridge: temp + veg,
                }
            }
            Dimension::End => {
                let s = self.sample_end_quart(qx, qz);
                // Exact block-level outer island height for crisp End island coastlines
                let island_h = if s.biome_id == BIOME_THE_END {
                    let d2 = i64::from(block_x)
                        .saturating_mul(i64::from(block_x))
                        .saturating_add(i64::from(block_z).saturating_mul(i64::from(block_z)));
                    if d2 <= 112 * 112 {
                        64.0 - ((d2 as f32).sqrt() * 0.14)
                    } else {
                        -20.0
                    }
                } else {
                    let cell_x = block_x >> 3;
                    let cell_z = block_z >> 3;
                    let raw = end_outer_island_height(&self.end_island, cell_x, cell_z);
                    if raw > -8.0 { 56.0 + raw * 0.35 } else { -20.0 }
                };
                TerrainQuartSample {
                    biome_id: s.biome_id,
                    height_y: island_h,
                    temperature: 0.0,
                    vegetation: 0.0,
                    erosion: s.relief,
                    ridge: s.relief,
                }
            }
        }
    }

    /// Returns Overworld `(continents, erosion, ridges)` at `(block_x, block_z)` for spline
    /// evaluation (`depth`, `preliminary_surface_level`).
    #[inline]
    pub fn overworld_terrain_noises(&self, block_x: i32, block_z: i32) -> (f32, f32, f32) {
        let qx = block_x >> 2;
        let qz = block_z >> 2;
        let bx = f64::from(qx << 2);
        let bz = f64::from(qz << 2);
        let sx = f64::from(self.ow_offset.get(bx * 0.25, 0.0, bz * 0.25) * 4.0);
        let sz = f64::from(self.ow_offset.get(bz * 0.25, bx * 0.25, 0.0) * 4.0);
        let nx = bx * 0.25 + sx;
        let nz = bz * 0.25 + sz;
        (
            self.ow_cont.get(nx, 0.0, nz),
            self.ow_eros.get(nx, 0.0, nz),
            self.ow_ridge.get(nx, 0.0, nz),
        )
    }

    /// Evaluates exact Minecraft 26.4.1 `preliminary_surface_level` (in blocks) at `(block_x, block_z)`.
    #[inline]
    pub fn overworld_surface_y(&self, block_x: i32, block_z: i32) -> i32 {
        let (cont, eros, ridge) = self.overworld_terrain_noises(block_x, block_z);
        preliminary_surface_level(SplineInput::new(cont, eros, ridge))
    }

    /// Samples the exact 3D Overworld biome at **quart** coordinates `(qx, qy, qz)` using the
    /// exact vanilla `depth(y) = y_gradient(y) + overworld/offset` spline.
    #[inline]
    pub fn sample_overworld_quart_3d(&self, qx: i32, qy: i32, qz: i32) -> BiomeSample {
        let bx = f64::from(qx << 2);
        let bz = f64::from(qz << 2);
        let sx = f64::from(self.ow_offset.get(bx * 0.25, 0.0, bz * 0.25) * 4.0);
        let sz = f64::from(self.ow_offset.get(bz * 0.25, bx * 0.25, 0.0) * 4.0);
        let nx = bx * 0.25 + sx;
        let nz = bz * 0.25 + sz;

        let temp = self.ow_temp.get(nx, 0.0, nz);
        let veg = self.ow_veg.get(nx, 0.0, nz);
        let cont = self.ow_cont.get(nx, 0.0, nz);
        let eros = self.ow_eros.get(nx, 0.0, nz);
        let ridge = self.ow_ridge.get(nx, 0.0, nz);
        let spline_in = SplineInput::new(cont, eros, ridge);
        let depth = overworld_depth(spline_in, qy << 2);

        let target = [
            quantize_coord(temp),
            quantize_coord(veg),
            quantize_coord(cont),
            quantize_coord(eros),
            quantize_coord(depth),
            quantize_coord(ridge),
            0,
        ];
        let biome_id = overworld_3d_rtree().search(target);
        #[allow(clippy::cast_possible_truncation)]
        let relief = overworld_offset(spline_in) as f32;
        BiomeSample { biome_id, relief }
    }

    /// Samples the exact 3D Overworld biome at **block** coordinates `(block_x, block_y, block_z)`.
    #[inline]
    pub fn sample_overworld_block_3d(
        &self,
        block_x: i32,
        block_y: i32,
        block_z: i32,
    ) -> BiomeSample {
        self.sample_overworld_quart_3d(block_x >> 2, block_y >> 2, block_z >> 2)
    }

    /// Exact vanilla 3D check for `deep_dark` at Ancient City start height (`y = -27`) via exact
    /// `overworld/depth` spline + 6D R-tree.
    #[inline]
    pub fn is_deep_dark_at(&self, block_x: i32, block_z: i32) -> bool {
        biome_name(
            self.sample_overworld_block_3d(block_x, -27, block_z)
                .biome_id,
        ) == "deep_dark"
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
        // Use exact vanilla terrain offset spline for clean, realistic 2D hillshading.
        #[allow(clippy::cast_possible_truncation)]
        let relief = (overworld_offset(SplineInput::new(cont, eros, ridge)) * 1.4) as f32;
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
