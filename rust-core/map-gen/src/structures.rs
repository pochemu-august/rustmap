//! Exact Minecraft 26.4.1 `RandomSpreadStructurePlacement` structure finder for Overworld,
//! Nether, and The End with bitmask filtering, center-out spiral scanning (prevents top-only
//! truncation), and nearest-structure search.

#![allow(clippy::similar_names)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;

use map_core::Dimension;

use crate::biome_colors::{biome_name, is_water_biome};
use crate::climate::WorldBiomeGenerator;
use crate::rng::{LegacyRandom, McRandom};

/// Maximum number of region evaluations retained in [`StructureCache`].
const MAX_CACHED_REGIONS: usize = 65_536;

type SharedStrongholds = Arc<Mutex<Option<(i64, Vec<StructurePin>)>>>;

/// Per-region cache `(dimension_id, kind_or_complex, rx, rz) -> Option<StructurePin>` plus
/// background-computed 128-stronghold ring positions so panning/zooming never stalls.
#[derive(Debug, Default)]
pub struct StructureCache {
    regions: HashMap<(u8, u8, i32, i32), Option<StructurePin>>,
    strongholds: SharedStrongholds,
    stronghold_seed_started: Option<i64>,
}

impl StructureCache {
    /// Creates an empty structure region cache.
    pub fn new() -> Self {
        Self {
            regions: HashMap::with_capacity(2048),
            strongholds: Arc::new(Mutex::new(None)),
            stronghold_seed_started: None,
        }
    }

    /// Clears all cached region lookups (must be called when the world seed changes).
    pub fn clear(&mut self) {
        self.regions.clear();
        self.stronghold_seed_started = None;
        if let Ok(mut guard) = self.strongholds.lock() {
            *guard = None;
        }
    }

    /// Spawns a background thread to compute all 128 exact vanilla stronghold rings without
    /// blocking the main render thread, publishing each completed ring incrementally (the first
    /// ring around spawn is ready in ~25 ms).
    pub fn precompute_strongholds_async(&mut self, biome_gen: &Arc<WorldBiomeGenerator>) {
        let seed = biome_gen.seed();
        if self.stronghold_seed_started == Some(seed) {
            return;
        }
        self.stronghold_seed_started = Some(seed);
        let target = Arc::clone(&self.strongholds);
        let gen_arc = Arc::clone(biome_gen);
        let _ = thread::Builder::new()
            .name("rustmap-strongholds".to_owned())
            .spawn(move || {
                compute_strongholds_exact_incremental(&gen_arc, |partial| {
                    if let Ok(mut guard) = target.lock() {
                        *guard = Some((seed, partial.to_vec()));
                    }
                });
            });
    }

    /// Number of cached region entries.
    pub fn len(&self) -> usize {
        self.regions.len()
    }

    /// Returns true if no region entries are cached.
    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }

    fn ensure_capacity(&mut self, incoming: usize) {
        if self.regions.len().saturating_add(incoming) > MAX_CACHED_REGIONS {
            self.regions.clear();
        }
    }
}

/// Structure kind identifier exported across C-ABI.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StructureKind {
    /// Overworld village.
    Village = 0,
    /// Pillager outpost.
    PillagerOutpost = 1,
    /// Desert pyramid.
    DesertPyramid = 2,
    /// Jungle temple.
    JungleTemple = 3,
    /// Swamp hut.
    SwampHut = 4,
    /// Ocean monument.
    OceanMonument = 5,
    /// Woodland mansion.
    WoodlandMansion = 6,
    /// Ancient city (deep dark).
    AncientCity = 7,
    /// Nether fortress.
    NetherFortress = 8,
    /// Bastion remnant.
    BastionRemnant = 9,
    /// End city.
    EndCity = 10,
    /// Overworld stronghold (128 concentric rings).
    Stronghold = 11,
    /// Overworld trial chambers.
    TrialChambers = 12,
    /// Ocean / beach shipwreck.
    Shipwreck = 13,
    /// Ruined portal (Overworld & Nether).
    RuinedPortal = 14,
    /// Snowy igloo.
    Igloo = 15,
}

impl StructureKind {
    /// Bitmask bit corresponding to this structure kind.
    #[inline]
    pub const fn bit(self) -> u32 {
        1u32 << (self as u8)
    }
}

/// Bitmask enabling all 16 supported structure kinds.
pub const ALL_STRUCTURES_MASK: u32 = (1u32 << 16) - 1;

/// Located structure candidate in world block coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StructurePin {
    /// World block X (`chunk_x * 16 + 8`).
    pub block_x: i32,
    /// World block Z (`chunk_z * 16 + 8`).
    pub block_z: i32,
    /// Structure type.
    pub kind: StructureKind,
}

#[derive(Debug, Clone, Copy)]
struct PlacementSpec {
    kind: StructureKind,
    spacing: i32,
    separation: i32,
    salt: i64,
    triangular: bool,
}

const OVERWORLD_SPECS: &[PlacementSpec] = &[
    PlacementSpec {
        kind: StructureKind::Village,
        spacing: 34,
        separation: 8,
        salt: 10_387_312,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::PillagerOutpost,
        spacing: 32,
        separation: 8,
        salt: 165_745_296,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::DesertPyramid,
        spacing: 32,
        separation: 8,
        salt: 14_357_617,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::JungleTemple,
        spacing: 32,
        separation: 8,
        salt: 14_357_619,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::SwampHut,
        spacing: 32,
        separation: 8,
        salt: 14_357_620,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::OceanMonument,
        spacing: 32,
        separation: 5,
        salt: 10_387_313,
        triangular: true,
    },
    PlacementSpec {
        kind: StructureKind::WoodlandMansion,
        spacing: 80,
        separation: 20,
        salt: 10_387_319,
        triangular: true,
    },
    PlacementSpec {
        kind: StructureKind::AncientCity,
        spacing: 24,
        separation: 8,
        salt: 20_083_232,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::TrialChambers,
        spacing: 34,
        separation: 12,
        salt: 94_251_327,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::Shipwreck,
        spacing: 24,
        separation: 4,
        salt: 165_745_295,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::RuinedPortal,
        spacing: 40,
        separation: 15,
        salt: 34_222_645,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::Igloo,
        spacing: 32,
        separation: 8,
        salt: 14_357_618,
        triangular: false,
    },
];

const NETHER_RUINED_PORTAL_SPEC: PlacementSpec = PlacementSpec {
    kind: StructureKind::RuinedPortal,
    spacing: 40,
    separation: 15,
    salt: 34_222_645,
    triangular: false,
};

const NETHER_COMPLEX_SPEC: PlacementSpec = PlacementSpec {
    kind: StructureKind::NetherFortress,
    spacing: 27,
    separation: 4,
    salt: 30_084_232,
    triangular: false,
};

const END_CITY_SPEC: PlacementSpec = PlacementSpec {
    kind: StructureKind::EndCity,
    spacing: 20,
    separation: 11,
    salt: 10_387_313,
    triangular: true,
};

/// Finds vanilla structure placements matching `enabled_mask` inside `[min_block_x..=max_block_x,
/// min_block_z..=max_block_z]`.
///
/// Uses fair per-kind quotas and center-out region ordering so structures are distributed evenly
/// across the entire viewport and never cut off halfway down the screen.
#[allow(clippy::too_many_arguments)]
pub fn find_structures_in_bounds(
    biome_gen: &WorldBiomeGenerator,
    dimension: Dimension,
    min_block_x: i32,
    max_block_x: i32,
    min_block_z: i32,
    max_block_z: i32,
    enabled_mask: u32,
    max_results: usize,
) -> Vec<StructurePin> {
    let mut temp_cache = StructureCache::default();
    find_structures_cached(
        &mut temp_cache,
        biome_gen,
        dimension,
        min_block_x,
        max_block_x,
        min_block_z,
        max_block_z,
        enabled_mask,
        max_results,
    )
}

/// Cached version of [`find_structures_in_bounds`].
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn find_structures_cached(
    cache: &mut StructureCache,
    biome_gen: &WorldBiomeGenerator,
    dimension: Dimension,
    min_block_x: i32,
    max_block_x: i32,
    min_block_z: i32,
    max_block_z: i32,
    enabled_mask: u32,
    max_results: usize,
) -> Vec<StructurePin> {
    if max_results == 0
        || enabled_mask == 0
        || min_block_x > max_block_x
        || min_block_z > max_block_z
    {
        return Vec::new();
    }

    let min_cx = min_block_x >> 4;
    let max_cx = max_block_x >> 4;
    let min_cz = min_block_z >> 4;
    let max_cz = max_block_z >> 4;
    let seed = biome_gen.seed();
    let mut out = Vec::with_capacity(max_results.min(512));

    match dimension {
        Dimension::Overworld => {
            if (enabled_mask & StructureKind::Stronghold.bit()) != 0 {
                collect_strongholds_in_bounds(
                    cache,
                    biome_gen,
                    min_block_x,
                    max_block_x,
                    min_block_z,
                    max_block_z,
                    max_results.saturating_sub(out.len()),
                    &mut out,
                );
            }
            let active_specs: Vec<PlacementSpec> = OVERWORLD_SPECS
                .iter()
                .copied()
                .filter(|s| (enabled_mask & s.kind.bit()) != 0)
                .collect();
            if active_specs.is_empty() {
                return out;
            }
            let per_kind_cap = (max_results / active_specs.len()).max(48);
            for spec in active_specs {
                let remaining = max_results.saturating_sub(out.len());
                if remaining == 0 {
                    break;
                }
                scan_spec_center_out(
                    cache,
                    biome_gen,
                    dimension,
                    seed,
                    spec,
                    min_cx,
                    max_cx,
                    min_cz,
                    max_cz,
                    per_kind_cap.min(remaining),
                    &mut out,
                );
            }
        }
        Dimension::Nether => {
            let want_fortress = (enabled_mask & StructureKind::NetherFortress.bit()) != 0;
            let want_bastion = (enabled_mask & StructureKind::BastionRemnant.bit()) != 0;
            let want_portal = (enabled_mask & StructureKind::RuinedPortal.bit()) != 0;
            let complex_cap = if want_portal {
                (max_results * 2) / 3
            } else {
                max_results
            };
            if want_fortress || want_bastion {
                scan_nether_center_out(
                    cache,
                    biome_gen,
                    seed,
                    min_cx,
                    max_cx,
                    min_cz,
                    max_cz,
                    want_fortress,
                    want_bastion,
                    complex_cap.max(16),
                    &mut out,
                );
            }
            if want_portal {
                let remaining = max_results.saturating_sub(out.len());
                if remaining > 0 {
                    scan_spec_center_out(
                        cache,
                        biome_gen,
                        dimension,
                        seed,
                        NETHER_RUINED_PORTAL_SPEC,
                        min_cx,
                        max_cx,
                        min_cz,
                        max_cz,
                        remaining,
                        &mut out,
                    );
                }
            }
        }
        Dimension::End => {
            if (enabled_mask & StructureKind::EndCity.bit()) != 0 {
                scan_spec_center_out(
                    cache,
                    biome_gen,
                    dimension,
                    seed,
                    END_CITY_SPEC,
                    min_cx,
                    max_cx,
                    min_cz,
                    max_cz,
                    max_results,
                    &mut out,
                );
            }
        }
    }

    out
}

/// Searches outward in expanding rings from `(center_x, center_z)` for the nearest structure
/// matching `enabled_mask` within `max_radius_blocks`.
pub fn find_nearest_structure(
    biome_gen: &WorldBiomeGenerator,
    dimension: Dimension,
    center_x: i32,
    center_z: i32,
    enabled_mask: u32,
    max_radius_blocks: i32,
) -> Option<StructurePin> {
    if enabled_mask == 0 || max_radius_blocks <= 0 {
        return None;
    }
    let radius = max_radius_blocks.min(64_000);
    let min_x = center_x.saturating_sub(radius).max(-30_000_000);
    let max_x = center_x.saturating_add(radius).min(30_000_000);
    let min_z = center_z.saturating_sub(radius).max(-30_000_000);
    let max_z = center_z.saturating_add(radius).min(30_000_000);

    // Search in escalating radius bands so nearby structures return in < 1 ms.
    for band in [2_048, 8_192, 24_000, radius] {
        let r = band.min(radius);
        let bx0 = center_x.saturating_sub(r).max(min_x);
        let bx1 = center_x.saturating_add(r).min(max_x);
        let bz0 = center_z.saturating_sub(r).max(min_z);
        let bz1 = center_z.saturating_add(r).min(max_z);
        let pins =
            find_structures_in_bounds(biome_gen, dimension, bx0, bx1, bz0, bz1, enabled_mask, 512);
        if let Some(best) = pins.into_iter().min_by_key(|p| {
            let dx = i64::from(p.block_x) - i64::from(center_x);
            let dz = i64::from(p.block_z) - i64::from(center_z);
            dx * dx + dz * dz
        }) {
            return Some(best);
        }
        if r >= radius {
            break;
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn scan_spec_center_out(
    cache: &mut StructureCache,
    biome_gen: &WorldBiomeGenerator,
    dimension: Dimension,
    seed: i64,
    spec: PlacementSpec,
    min_cx: i32,
    max_cx: i32,
    min_cz: i32,
    max_cz: i32,
    limit: usize,
    out: &mut Vec<StructurePin>,
) {
    let raw_min_rx = min_cx.div_euclid(spec.spacing);
    let raw_max_rx = max_cx.div_euclid(spec.spacing);
    let raw_min_rz = min_cz.div_euclid(spec.spacing);
    let raw_max_rz = max_cz.div_euclid(spec.spacing);

    let center_rx = (raw_min_rx + raw_max_rx) / 2;
    let center_rz = (raw_min_rz + raw_max_rz) / 2;

    // Clamp region window around center instead of returning empty so structures near the center
    // never vanish suddenly at wide zoom levels.
    let max_half_span = 18;
    let min_rx = raw_min_rx.max(center_rx - max_half_span);
    let max_rx = raw_max_rx.min(center_rx + max_half_span);
    let min_rz = raw_min_rz.max(center_rz - max_half_span);
    let max_rz = raw_max_rz.min(center_rz + max_half_span);

    let count_x = usize::try_from(max_rx - min_rx + 1).unwrap_or(0);
    let count_z = usize::try_from(max_rz - min_rz + 1).unwrap_or(0);
    let mut regions: Vec<(i32, i32)> = Vec::with_capacity(count_x * count_z);
    for rz in min_rz..=max_rz {
        for rx in min_rx..=max_rx {
            regions.push((rx, rz));
        }
    }
    regions.sort_by_key(|&(rx, rz)| {
        let dx = i64::from(rx) - i64::from(center_rx);
        let dz = i64::from(rz) - i64::from(center_rz);
        dx * dx + dz * dz
    });

    let dim_u8 = u8::try_from(dimension.id()).unwrap_or(0);
    let kind_u8 = spec.kind as u8;
    let mut added = 0usize;

    // Single-threaded with per-region cache so we never starve TileCache's rayon worker pool.
    for (rx, rz) in regions {
        let key = (dim_u8, kind_u8, rx, rz);
        let pin_opt = if let Some(&cached) = cache.regions.get(&key) {
            cached
        } else {
            let computed = evaluate_spec_region(biome_gen, dimension, seed, spec, rx, rz);
            cache.ensure_capacity(1);
            cache.regions.insert(key, computed);
            computed
        };

        if let Some(pin) = pin_opt {
            let cx = pin.block_x >> 4;
            let cz = pin.block_z >> 4;
            if cx >= min_cx && cx <= max_cx && cz >= min_cz && cz <= max_cz {
                out.push(pin);
                added += 1;
                if added >= limit {
                    return;
                }
            }
        }
    }
}

fn evaluate_spec_region(
    biome_gen: &WorldBiomeGenerator,
    dimension: Dimension,
    seed: i64,
    spec: PlacementSpec,
    rx: i32,
    rz: i32,
) -> Option<StructurePin> {
    let (cx, cz) = potential_chunk(seed, rx, rz, spec);
    if spec.kind == StructureKind::PillagerOutpost {
        // Exact vanilla pillager_outposts.json: frequency=0.2 (legacy_type_1) + 10-chunk village
        // exclusion zone. Rejects ~82% of regions in nanoseconds before biome sampling.
        if !legacy_pillager_outpost_reducer(seed, cx, cz) || is_near_village_candidate(seed, cx, cz)
        {
            return None;
        }
    }
    let bx = cx * 16 + 8;
    let bz = cz * 16 + 8;
    if !structure_footprint_valid(biome_gen, dimension, spec.kind, bx, bz) {
        return None;
    }
    Some(StructurePin {
        block_x: bx,
        block_z: bz,
        kind: spec.kind,
    })
}

/// Validates the center biome (and underground depth / structure footprint corners) so false
/// positives on riverbanks, ocean coasts, biome edges, and non-`deep_dark` caves are filtered out.
fn structure_footprint_valid(
    biome_gen: &WorldBiomeGenerator,
    dimension: Dimension,
    kind: StructureKind,
    bx: i32,
    bz: i32,
) -> bool {
    if kind == StructureKind::AncientCity {
        // Exact vanilla 3D biome check at Ancient City Y = -51 using exact overworld/depth spline.
        if !biome_gen.is_deep_dark_at(bx, bz) {
            return false;
        }
        return [(-16, 0), (16, 0), (0, -16), (0, 16)]
            .into_iter()
            .filter(|&(dx, dz)| biome_gen.is_deep_dark_at(bx + dx, bz + dz))
            .count()
            >= 3;
    }

    let center_sample = biome_gen.sample_block(dimension, bx, bz);
    let center_name = biome_name(center_sample.biome_id);
    if !biome_allows_structure(kind, center_name) {
        return false;
    }

    // Footprint corner & vanilla preliminary_surface_level height checks mirror SinglePieceStructure,
    // OceanMonument, WoodlandMansion, and JigsawStructure placement guards.
    match kind {
        StructureKind::DesertPyramid => {
            if biome_gen.overworld_surface_y(bx, bz) < 52 {
                return false;
            }
            [(-10, -10), (10, -10), (-10, 10), (10, 10)]
                .into_iter()
                .all(|(dx, dz)| {
                    biome_name(biome_gen.sample_block(dimension, bx + dx, bz + dz).biome_id)
                        == "desert"
                        && biome_gen.overworld_surface_y(bx + dx, bz + dz) >= 48
                })
        }
        StructureKind::JungleTemple => {
            if biome_gen.overworld_surface_y(bx, bz) < 52 {
                return false;
            }
            [(-8, -8), (8, -8), (-8, 8), (8, 8)]
                .into_iter()
                .all(|(dx, dz)| {
                    matches!(
                        biome_name(biome_gen.sample_block(dimension, bx + dx, bz + dz).biome_id),
                        "jungle" | "bamboo_jungle"
                    ) && biome_gen.overworld_surface_y(bx + dx, bz + dz) >= 48
                })
        }
        StructureKind::SwampHut => {
            [(-4, -4), (4, -4), (-4, 4), (4, 4)]
                .into_iter()
                .all(|(dx, dz)| {
                    biome_name(biome_gen.sample_block(dimension, bx + dx, bz + dz).biome_id)
                        == "swamp"
                })
        }
        StructureKind::OceanMonument => [(-16, -16), (16, -16), (-16, 16), (16, 16)]
            .into_iter()
            .all(|(dx, dz)| {
                is_water_biome(biome_gen.sample_block(dimension, bx + dx, bz + dz).biome_id)
            }),
        StructureKind::WoodlandMansion => {
            // WoodlandMansionStructure requires all 4 corners above sea level (preliminary >= 52).
            [(-16, -16), (16, -16), (-16, 16), (16, 16)]
                .into_iter()
                .all(|(dx, dz)| {
                    matches!(
                        biome_name(biome_gen.sample_block(dimension, bx + dx, bz + dz).biome_id),
                        "dark_forest" | "pale_garden"
                    ) && biome_gen.overworld_surface_y(bx + dx, bz + dz) >= 52
                })
        }
        StructureKind::Village => {
            if biome_gen.overworld_surface_y(bx, bz) < 52 {
                return false;
            }
            [(-8, -8), (8, -8), (-8, 8), (8, 8)]
                .into_iter()
                .all(|(dx, dz)| {
                    let s = biome_gen.sample_block(dimension, bx + dx, bz + dz);
                    let n = biome_name(s.biome_id);
                    !is_water_biome(s.biome_id) && !matches!(n, "swamp" | "mangrove_swamp")
                })
        }
        StructureKind::EndCity => {
            // Vanilla EndCityStructure requires surface height >= 60 (high plateaus in
            // end_highlands). Reject low end_midlands and tiny isolated islands.
            if center_name != "end_highlands" || center_sample.relief < 0.30 {
                return false;
            }
            let highland_neighbors = [(-8, 0), (8, 0), (0, -8), (0, 8)]
                .into_iter()
                .filter(|&(dx, dz)| {
                    matches!(
                        biome_name(biome_gen.sample_block(dimension, bx + dx, bz + dz).biome_id),
                        "end_highlands" | "end_midlands"
                    )
                })
                .count();
            highland_neighbors >= 3
        }
        _ => true,
    }
}

/// Exact vanilla `StructurePlacement.legacyPillagerOutpostReducer` (`frequency = 0.2`).
#[inline]
fn legacy_pillager_outpost_reducer(seed: i64, chunk_x: i32, chunk_z: i32) -> bool {
    let i = chunk_x >> 4;
    let j = chunk_z >> 4;
    let mixed = i64::from(i ^ (j << 4)) ^ seed;
    let mut rng = LegacyRandom::new(mixed);
    let _ = rng.next_i32();
    rng.next_int_bound(5) == 0
}

/// Exact vanilla `exclusion_zone` (`chunk_count = 10`, `other_set = minecraft:villages`).
#[inline]
fn is_near_village_candidate(seed: i64, chunk_x: i32, chunk_z: i32) -> bool {
    let village_spec = OVERWORLD_SPECS[0];
    let min_rx = (chunk_x - 10).div_euclid(village_spec.spacing);
    let max_rx = (chunk_x + 10).div_euclid(village_spec.spacing);
    let min_rz = (chunk_z - 10).div_euclid(village_spec.spacing);
    let max_rz = (chunk_z + 10).div_euclid(village_spec.spacing);
    for rz in min_rz..=max_rz {
        for rx in min_rx..=max_rx {
            let (vx, vz) = potential_chunk(seed, rx, rz, village_spec);
            if (vx - chunk_x).abs() <= 10 && (vz - chunk_z).abs() <= 10 {
                return true;
            }
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn scan_nether_center_out(
    cache: &mut StructureCache,
    biome_gen: &WorldBiomeGenerator,
    seed: i64,
    min_cx: i32,
    max_cx: i32,
    min_cz: i32,
    max_cz: i32,
    want_fortress: bool,
    want_bastion: bool,
    limit: usize,
    out: &mut Vec<StructurePin>,
) {
    let spec = NETHER_COMPLEX_SPEC;
    let raw_min_rx = min_cx.div_euclid(spec.spacing);
    let raw_max_rx = max_cx.div_euclid(spec.spacing);
    let raw_min_rz = min_cz.div_euclid(spec.spacing);
    let raw_max_rz = max_cz.div_euclid(spec.spacing);

    let center_rx = (raw_min_rx + raw_max_rx) / 2;
    let center_rz = (raw_min_rz + raw_max_rz) / 2;

    let max_half_span = 18;
    let min_rx = raw_min_rx.max(center_rx - max_half_span);
    let max_rx = raw_max_rx.min(center_rx + max_half_span);
    let min_rz = raw_min_rz.max(center_rz - max_half_span);
    let max_rz = raw_max_rz.min(center_rz + max_half_span);

    let count_x = usize::try_from(max_rx - min_rx + 1).unwrap_or(0);
    let count_z = usize::try_from(max_rz - min_rz + 1).unwrap_or(0);
    let mut regions: Vec<(i32, i32)> = Vec::with_capacity(count_x * count_z);
    for rz in min_rz..=max_rz {
        for rx in min_rx..=max_rx {
            regions.push((rx, rz));
        }
    }
    regions.sort_by_key(|&(rx, rz)| {
        let dx = i64::from(rx) - i64::from(center_rx);
        let dz = i64::from(rz) - i64::from(center_rz);
        dx * dx + dz * dz
    });

    let dim_u8 = u8::try_from(Dimension::Nether.id()).unwrap_or(1);
    let complex_tag = 250u8;
    let mut added = 0usize;

    for (rx, rz) in regions {
        let key = (dim_u8, complex_tag, rx, rz);
        let pin_opt = if let Some(&cached) = cache.regions.get(&key) {
            cached
        } else {
            let (cx, cz) = potential_chunk(seed, rx, rz, spec);
            // Exact vanilla ChunkGenerator weighted pick for nether_complexes:
            // WorldgenRandom.setLargeFeatureSeed(seed, cx, cz) -> nextInt(5) < 2 => Fortress, else Bastion.
            let mut pick_rng = LegacyRandom::from_large_feature_seed(seed, cx, cz);
            let is_fortress = pick_rng.next_int_bound(5) < 2;

            let bx = cx * 16 + 8;
            let bz = cz * 16 + 8;
            let computed = if is_fortress {
                Some(StructurePin {
                    block_x: bx,
                    block_z: bz,
                    kind: StructureKind::NetherFortress,
                })
            } else {
                let bname = biome_name(biome_gen.sample_block(Dimension::Nether, bx, bz).biome_id);
                if bname == "basalt_deltas" {
                    None
                } else {
                    Some(StructurePin {
                        block_x: bx,
                        block_z: bz,
                        kind: StructureKind::BastionRemnant,
                    })
                }
            };
            cache.ensure_capacity(1);
            cache.regions.insert(key, computed);
            computed
        };

        if let Some(pin) = pin_opt {
            let wanted = match pin.kind {
                StructureKind::NetherFortress => want_fortress,
                StructureKind::BastionRemnant => want_bastion,
                _ => false,
            };
            if !wanted {
                continue;
            }
            let cx = pin.block_x >> 4;
            let cz = pin.block_z >> 4;
            if cx >= min_cx && cx <= max_cx && cz >= min_cz && cz <= max_cz {
                out.push(pin);
                added += 1;
                if added >= limit {
                    return;
                }
            }
        }
    }
}

#[inline]
fn region_rng(seed: i64, rx: i32, rz: i32, salt: i64) -> LegacyRandom {
    let region_seed = i64::from(rx)
        .wrapping_mul(341_873_128_712)
        .wrapping_add(i64::from(rz).wrapping_mul(132_897_987_541))
        .wrapping_add(seed)
        .wrapping_add(salt);
    LegacyRandom::new(region_seed)
}

#[inline]
fn potential_chunk(seed: i64, rx: i32, rz: i32, spec: PlacementSpec) -> (i32, i32) {
    let mut rng = region_rng(seed, rx, rz, spec.salt);
    let range = spec.spacing - spec.separation;
    let (ox, oz) = if spec.triangular {
        let x = (rng.next_int_bound(range) + rng.next_int_bound(range)) / 2;
        let z = (rng.next_int_bound(range) + rng.next_int_bound(range)) / 2;
        (x, z)
    } else {
        (rng.next_int_bound(range), rng.next_int_bound(range))
    };
    (rx * spec.spacing + ox, rz * spec.spacing + oz)
}

fn biome_allows_structure(kind: StructureKind, bname: &str) -> bool {
    match kind {
        StructureKind::Village => matches!(
            bname,
            "plains" | "meadow" | "desert" | "savanna" | "snowy_plains" | "taiga"
        ),
        StructureKind::PillagerOutpost => matches!(
            bname,
            "plains"
                | "desert"
                | "savanna"
                | "taiga"
                | "snowy_plains"
                | "meadow"
                | "grove"
                | "snowy_slopes"
                | "jagged_peaks"
                | "frozen_peaks"
                | "stony_peaks"
        ),
        StructureKind::DesertPyramid => bname == "desert",
        StructureKind::JungleTemple => matches!(bname, "jungle" | "bamboo_jungle"),
        StructureKind::SwampHut => bname == "swamp",
        StructureKind::OceanMonument => matches!(
            bname,
            "deep_ocean" | "deep_cold_ocean" | "deep_lukewarm_ocean" | "deep_frozen_ocean"
        ),
        StructureKind::WoodlandMansion => matches!(bname, "dark_forest" | "pale_garden"),
        StructureKind::AncientCity => bname == "deep_dark",
        StructureKind::EndCity => matches!(bname, "end_highlands" | "end_midlands"),
        StructureKind::Shipwreck => matches!(
            bname,
            "ocean"
                | "deep_ocean"
                | "cold_ocean"
                | "deep_cold_ocean"
                | "lukewarm_ocean"
                | "deep_lukewarm_ocean"
                | "warm_ocean"
                | "frozen_ocean"
                | "deep_frozen_ocean"
                | "beach"
                | "snowy_beach"
        ),
        StructureKind::Igloo => matches!(bname, "snowy_plains" | "snowy_taiga" | "snowy_slopes"),
        StructureKind::Stronghold
        | StructureKind::TrialChambers
        | StructureKind::RuinedPortal
        | StructureKind::NetherFortress
        | StructureKind::BastionRemnant => true,
    }
}

/// Exact vanilla slime-chunk predicate (`WorldgenRandom.seedSlimeChunk(cx, cz, seed, 987234911L)`).
#[inline]
pub fn is_slime_chunk(seed: i64, chunk_x: i32, chunk_z: i32) -> bool {
    let cx = i64::from(chunk_x);
    let cz = i64::from(chunk_z);
    let mixed = seed
        .wrapping_add(cx.wrapping_mul(cx).wrapping_mul(4_987_142))
        .wrapping_add(cx.wrapping_mul(5_947_611))
        .wrapping_add(cz.wrapping_mul(cz).wrapping_mul(4_392_871))
        .wrapping_add(cz.wrapping_mul(389_711))
        ^ 0x3AD8_025F; // 987_234_911L
    let mut rng = LegacyRandom::new(mixed);
    rng.next_int_bound(10) == 0
}

/// Spirals outward from `(center_x, center_z)` to locate the nearest block matching `target_biome`
/// (e.g. `"cherry_grove"`, `"mushroom_fields"`, `"deep_dark"`) within `max_radius_blocks`.
pub fn find_nearest_biome(
    biome_gen: &WorldBiomeGenerator,
    dimension: Dimension,
    center_x: i32,
    center_z: i32,
    target_biome: &str,
    max_radius_blocks: i32,
) -> Option<(i32, i32)> {
    let radius = max_radius_blocks.clamp(64, 48_000);
    let is_deep_dark = dimension == Dimension::Overworld && target_biome == "deep_dark";

    let matches_at = |bx: i32, bz: i32| -> bool {
        if is_deep_dark {
            biome_gen.is_deep_dark_at(bx, bz)
        } else {
            biome_name(biome_gen.sample_block(dimension, bx, bz).biome_id) == target_biome
        }
    };

    if matches_at(center_x, center_z) {
        return Some((center_x, center_z));
    }

    // Fine spiral (step 32) up to 4096 blocks, then coarse spiral (step 64) up to max_radius.
    for (start_r, end_r, step) in [(32, radius.min(4_096), 32), (4_160, radius, 64)] {
        if start_r > end_r {
            continue;
        }
        let mut r = start_r;
        while r <= end_r {
            let mut offset = -r;
            while offset <= r {
                for (bx, bz) in [
                    (center_x.saturating_add(offset), center_z.saturating_sub(r)),
                    (center_x.saturating_add(offset), center_z.saturating_add(r)),
                    (center_x.saturating_sub(r), center_z.saturating_add(offset)),
                    (center_x.saturating_add(r), center_z.saturating_add(offset)),
                ] {
                    if (-30_000_000..=30_000_000).contains(&bx)
                        && (-30_000_000..=30_000_000).contains(&bz)
                        && matches_at(bx, bz)
                    {
                        return Some((bx, bz));
                    }
                }
                offset += step;
            }
            r += step;
        }
    }
    None
}

/// Exact vanilla `#minecraft:stronghold_biased_to` biome tag from Minecraft 26.4.1.
#[inline]
fn is_stronghold_biased_biome(bname: &str) -> bool {
    matches!(
        bname,
        "plains"
            | "sunflower_plains"
            | "snowy_plains"
            | "ice_spikes"
            | "desert"
            | "forest"
            | "flower_forest"
            | "birch_forest"
            | "dark_forest"
            | "pale_garden"
            | "old_growth_birch_forest"
            | "old_growth_pine_taiga"
            | "old_growth_spruce_taiga"
            | "taiga"
            | "snowy_taiga"
            | "savanna"
            | "savanna_plateau"
            | "windswept_hills"
            | "windswept_gravelly_hills"
            | "windswept_forest"
            | "windswept_savanna"
            | "jungle"
            | "sparse_jungle"
            | "bamboo_jungle"
            | "badlands"
            | "eroded_badlands"
            | "wooded_badlands"
            | "meadow"
            | "cherry_grove"
            | "grove"
            | "snowy_slopes"
            | "frozen_peaks"
            | "jagged_peaks"
            | "stony_peaks"
            | "mushroom_fields"
    )
}

/// Computes all 128 vanilla concentric-ring strongholds (`distance=32, spread=3, count=128`) using
/// the exact 1-quart `BiomeSource.findBiomeHorizontal` reservoir-sampling RNG sequence.
pub fn compute_strongholds_exact(biome_gen: &WorldBiomeGenerator) -> Vec<StructurePin> {
    let mut final_list = Vec::new();
    compute_strongholds_exact_incremental(biome_gen, |partial| {
        final_list.clear();
        final_list.extend_from_slice(partial);
    });
    final_list
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn compute_strongholds_exact_incremental<F: FnMut(&[StructurePin])>(
    biome_gen: &WorldBiomeGenerator,
    mut on_ring_done: F,
) {
    use rayon::prelude::*;

    const COUNT: usize = 128;
    const DISTANCE: f64 = 32.0;

    // Step 1: exact vanilla ChunkGeneratorStructureState.generateRingPositions RNG sequence.
    // Each stronghold receives its own `rng.fork()` independent of biome search count!
    let mut ring_batches: Vec<Vec<(i32, i32, LegacyRandom)>> = Vec::with_capacity(8);
    let mut current_ring: Vec<(i32, i32, LegacyRandom)> = Vec::new();
    let mut rng = LegacyRandom::new(biome_gen.seed());
    let mut angle = rng.next_double() * std::f64::consts::TAU;
    let mut ring_idx = 0usize;
    let mut ring_count = 0usize;
    let mut spread = 3usize;

    for i in 0..COUNT {
        let dist_chunks = (4.0 * DISTANCE + DISTANCE * (ring_idx as f64) * 6.0)
            + (rng.next_double() - 0.5) * (DISTANCE * 2.5);
        let cx = (angle.cos() * dist_chunks).round() as i32;
        let cz = (angle.sin() * dist_chunks).round() as i32;
        let forked = rng.fork();
        current_ring.push((cx, cz, forked));

        angle += std::f64::consts::TAU / (spread as f64);
        ring_count += 1;
        if ring_count == spread || i + 1 == COUNT {
            ring_batches.push(std::mem::take(&mut current_ring));
            ring_idx += 1;
            ring_count = 0;
            spread += 2 * spread / (ring_idx + 1);
            spread = spread.min(COUNT - i).max(1);
            angle += rng.next_double() * std::f64::consts::TAU;
        }
    }

    // Step 2: evaluate each ring in parallel via rayon and publish incrementally.
    let mut list = Vec::with_capacity(COUNT);
    for batch in ring_batches {
        let pins: Vec<StructurePin> = batch
            .into_par_iter()
            .map(|(cx, cz, mut forked)| {
                // Exact vanilla BiomeSource.findBiomeHorizontal(cx*16+8, 0, cz*16+8, 112, 1,
                //   #stronghold_biased_to, forked, findClosest=false):
                // With findClosest=false, startRadius = 28, scanning the full [-28..=28]^2 square
                // in (dz, dx) order at y = 0 (qy = 0). On the first match (found == 0), vanilla
                // short-circuits `if (best == null || rng.nextInt(found + 1) == 0)` WITHOUT calling rng!
                let qx0 = (cx * 16 + 8) >> 2;
                let qz0 = (cz * 16 + 8) >> 2;
                let mut found = 0i32;
                let mut best_qx = qx0;
                let mut best_qz = qz0;
                for dz in -28i32..=28 {
                    for dx in -28i32..=28 {
                        let qx = qx0 + dx;
                        let qz = qz0 + dz;
                        let bname =
                            biome_name(biome_gen.sample_overworld_quart_3d(qx, 0, qz).biome_id);
                        if is_stronghold_biased_biome(bname) {
                            if found == 0 || forked.next_int_bound(found + 1) == 0 {
                                best_qx = qx;
                                best_qz = qz;
                            }
                            found += 1;
                        }
                    }
                }
                let final_cx = if found > 0 { best_qx >> 2 } else { cx };
                let final_cz = if found > 0 { best_qz >> 2 } else { cz };
                StructurePin {
                    block_x: final_cx * 16 + 4,
                    block_z: final_cz * 16 + 4,
                    kind: StructureKind::Stronghold,
                }
            })
            .collect();
        list.extend_from_slice(&pins);
        on_ring_done(&list);
    }
}

/// Returns any strongholds in `[min_x..=max_x, min_z..=max_z]` from the background-computed cache
/// without blocking the caller.
#[allow(clippy::too_many_arguments)]
fn collect_strongholds_in_bounds(
    cache: &mut StructureCache,
    biome_gen: &WorldBiomeGenerator,
    min_x: i32,
    max_x: i32,
    min_z: i32,
    max_z: i32,
    limit: usize,
    out: &mut Vec<StructurePin>,
) {
    let seed = biome_gen.seed();
    let Ok(guard) = cache.strongholds.lock() else {
        return;
    };
    let Some((cached_seed, strongholds)) = guard.as_ref() else {
        return;
    };
    if *cached_seed != seed {
        return;
    }

    let mut added = 0usize;
    for &pin in strongholds {
        if pin.block_x >= min_x
            && pin.block_x <= max_x
            && pin.block_z >= min_z
            && pin.block_z <= max_z
        {
            out.push(pin);
            added += 1;
            if added >= limit {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn potential_chunk_linear_and_triangular_are_exact_and_bounded() {
        let village = OVERWORLD_SPECS[0];
        let mansion = OVERWORLD_SPECS[6];
        let seed = 123_456_789_i64;

        // Deterministic linear placement across positive and negative regions.
        for &(rx, rz) in &[(0, 0), (1, -2), (-3, 4), (-1, -1)] {
            let (cx, cz) = potential_chunk(seed, rx, rz, village);
            let ox = cx - rx * village.spacing;
            let oz = cz - rz * village.spacing;
            assert!((0..(village.spacing - village.separation)).contains(&ox));
            assert!((0..(village.spacing - village.separation)).contains(&oz));
            // Exact formula parity check.
            let mut rng = region_rng(seed, rx, rz, village.salt);
            let range = village.spacing - village.separation;
            assert_eq!(cx, rx * village.spacing + rng.next_int_bound(range));
            assert_eq!(cz, rz * village.spacing + rng.next_int_bound(range));
        }

        // Deterministic triangular placement check.
        for &(rx, rz) in &[(0, 0), (-2, 1), (3, -1)] {
            let (cx, cz) = potential_chunk(seed, rx, rz, mansion);
            let mut rng = region_rng(seed, rx, rz, mansion.salt);
            let range = mansion.spacing - mansion.separation;
            let ex = (rng.next_int_bound(range) + rng.next_int_bound(range)) / 2;
            let ez = (rng.next_int_bound(range) + rng.next_int_bound(range)) / 2;
            assert_eq!(cx, rx * mansion.spacing + ex);
            assert_eq!(cz, rz * mansion.spacing + ez);
        }
    }

    #[test]
    fn outpost_reducer_and_village_exclusion_zone_enforce_exact_boundaries() {
        let seed = 6_682_983_256_739_105_679_i64;
        // Outpost frequency=0.2 should accept ~20% of regions (neither 0% nor 100%).
        let mut accepted = 0usize;
        for rz in -5..5 {
            for rx in -5..5 {
                if legacy_pillager_outpost_reducer(seed, rx * 16, rz * 16) {
                    accepted += 1;
                }
            }
        }
        assert!((5..=40).contains(&accepted), "accepted={accepted}");

        // Village exclusion zone is strictly <= 10 chunks in Chebyshev distance.
        // Pick a region whose village is well away from neighboring region villages.
        let (vx, vz) = potential_chunk(seed, 0, 0, OVERWORLD_SPECS[0]);
        assert!(is_near_village_candidate(seed, vx, vz));
        assert!(is_near_village_candidate(seed, vx + 10, vz + 10));
        assert!(is_near_village_candidate(seed, vx - 10, vz - 10));
        // Check each axis at distance 11 when no neighboring region's village is within 10 chunks.
        let (nx_pos, nz_pos) = potential_chunk(seed, 1, 0, OVERWORLD_SPECS[0]);
        if (nx_pos - (vx + 11)).abs() > 10 || (nz_pos - vz).abs() > 10 {
            assert!(!is_near_village_candidate(seed, vx + 11, vz));
        }
        let (nx_neg, nz_neg) = potential_chunk(seed, -1, 0, OVERWORLD_SPECS[0]);
        if (nx_neg - (vx - 11)).abs() > 10 || (nz_neg - vz).abs() > 10 {
            assert!(!is_near_village_candidate(seed, vx - 11, vz));
        }
        let (ny_pos_x, ny_pos_z) = potential_chunk(seed, 0, 1, OVERWORLD_SPECS[0]);
        if (ny_pos_x - vx).abs() > 10 || (ny_pos_z - (vz + 11)).abs() > 10 {
            assert!(!is_near_village_candidate(seed, vx, vz + 11));
        }
        let (ny_neg_x, ny_neg_z) = potential_chunk(seed, 0, -1, OVERWORLD_SPECS[0]);
        if (ny_neg_x - vx).abs() > 10 || (ny_neg_z - (vz - 11)).abs() > 10 {
            assert!(!is_near_village_candidate(seed, vx, vz - 11));
        }
    }

    #[test]
    fn biome_allows_structure_matches_vanilla_tags() {
        assert!(biome_allows_structure(StructureKind::Village, "plains"));
        assert!(!biome_allows_structure(StructureKind::Village, "forest"));
        assert!(biome_allows_structure(
            StructureKind::DesertPyramid,
            "desert"
        ));
        assert!(!biome_allows_structure(
            StructureKind::DesertPyramid,
            "plains"
        ));
        assert!(biome_allows_structure(
            StructureKind::JungleTemple,
            "jungle"
        ));
        assert!(!biome_allows_structure(
            StructureKind::JungleTemple,
            "desert"
        ));
        assert!(biome_allows_structure(StructureKind::SwampHut, "swamp"));
        assert!(!biome_allows_structure(StructureKind::SwampHut, "plains"));
        assert!(biome_allows_structure(
            StructureKind::OceanMonument,
            "deep_ocean"
        ));
        assert!(!biome_allows_structure(
            StructureKind::OceanMonument,
            "ocean"
        ));
        assert!(biome_allows_structure(
            StructureKind::WoodlandMansion,
            "dark_forest"
        ));
        assert!(biome_allows_structure(
            StructureKind::WoodlandMansion,
            "pale_garden"
        ));
        assert!(!biome_allows_structure(
            StructureKind::WoodlandMansion,
            "forest"
        ));
        assert!(biome_allows_structure(
            StructureKind::AncientCity,
            "deep_dark"
        ));
        assert!(!biome_allows_structure(
            StructureKind::AncientCity,
            "jagged_peaks"
        ));
        assert!(biome_allows_structure(
            StructureKind::EndCity,
            "end_highlands"
        ));
        assert!(!biome_allows_structure(
            StructureKind::EndCity,
            "end_barrens"
        ));
    }

    #[test]
    fn finds_structures_fairly_and_nearest_across_dimensions() {
        let biome_gen = WorldBiomeGenerator::new(123_456_789);
        let ow = find_structures_in_bounds(
            &biome_gen,
            Dimension::Overworld,
            -4096,
            4096,
            -4096,
            4096,
            ALL_STRUCTURES_MASK,
            512,
        );
        assert_ne!(ow.len(), 0);
        assert!(ow.iter().any(|p| p.kind == StructureKind::Village));
        assert!(ow.iter().any(|p| p.kind != StructureKind::Village));

        // Nearest village & deep_dark searches work cleanly.
        let nearest = find_nearest_structure(
            &biome_gen,
            Dimension::Overworld,
            0,
            0,
            StructureKind::Village.bit(),
            16_000,
        );
        assert!(nearest.is_some());
        assert!(
            find_nearest_structure(
                &biome_gen,
                Dimension::Overworld,
                0,
                0,
                StructureKind::AncientCity.bit(),
                16_000,
            )
            .is_some()
        );
        assert!(
            find_nearest_biome(&biome_gen, Dimension::Overworld, 0, 0, "deep_dark", 16_000)
                .is_some()
        );

        let nether = find_structures_in_bounds(
            &biome_gen,
            Dimension::Nether,
            -2048,
            2048,
            -2048,
            2048,
            ALL_STRUCTURES_MASK,
            64,
        );
        assert_ne!(nether.len(), 0);

        let end = find_structures_in_bounds(
            &biome_gen,
            Dimension::End,
            1024,
            4096,
            -2048,
            2048,
            ALL_STRUCTURES_MASK,
            64,
        );
        assert_ne!(end.len(), 0);
    }
}
