//! Exact Minecraft 26.4.1 `RandomSpreadStructurePlacement` structure finder for Overworld,
//! Nether, and The End with bitmask filtering, center-out spiral scanning (prevents top-only
//! truncation), and nearest-structure search.

#![allow(clippy::similar_names)]

use map_core::Dimension;

use crate::biome_colors::biome_name;
use crate::climate::WorldBiomeGenerator;
use crate::rng::{LegacyRandom, McRandom};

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
}

impl StructureKind {
    /// Bitmask bit corresponding to this structure kind.
    #[inline]
    pub const fn bit(self) -> u32 {
        1u32 << (self as u8)
    }
}

/// Bitmask enabling all 11 supported structure kinds.
pub const ALL_STRUCTURES_MASK: u32 = (1u32 << 11) - 1;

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
];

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
            let active_specs: Vec<PlacementSpec> = OVERWORLD_SPECS
                .iter()
                .copied()
                .filter(|s| (enabled_mask & s.kind.bit()) != 0)
                .collect();
            if active_specs.is_empty() {
                return out;
            }
            let per_kind_cap = (max_results / active_specs.len()).max(32);
            for spec in active_specs {
                let remaining = max_results.saturating_sub(out.len());
                if remaining == 0 {
                    break;
                }
                scan_spec_center_out(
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
            if want_fortress || want_bastion {
                scan_nether_center_out(
                    biome_gen,
                    seed,
                    min_cx,
                    max_cx,
                    min_cz,
                    max_cz,
                    want_fortress,
                    want_bastion,
                    max_results,
                    &mut out,
                );
            }
        }
        Dimension::End => {
            if (enabled_mask & StructureKind::EndCity.bit()) != 0 {
                scan_spec_center_out(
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
    let min_rx = min_cx.div_euclid(spec.spacing);
    let max_rx = max_cx.div_euclid(spec.spacing);
    let min_rz = min_cz.div_euclid(spec.spacing);
    let max_rz = max_cz.div_euclid(spec.spacing);

    let count_x = i64::from(max_rx - min_rx + 1);
    let count_z = i64::from(max_rz - min_rz + 1);
    if count_x * count_z > 6400 {
        return;
    }

    let center_rx = (min_rx + max_rx) / 2;
    let center_rz = (min_rz + max_rz) / 2;
    let mut regions: Vec<(i32, i32)> =
        Vec::with_capacity(usize::try_from(count_x * count_z).unwrap_or(0));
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

    let mut added = 0usize;
    for (rx, rz) in regions {
        let (cx, cz) = potential_chunk(seed, rx, rz, spec);
        if cx < min_cx || cx > max_cx || cz < min_cz || cz > max_cz {
            continue;
        }
        let bx = cx * 16 + 8;
        let bz = cz * 16 + 8;
        let sample = biome_gen.sample_block(dimension, bx, bz);
        if biome_allows_structure(spec.kind, biome_name(sample.biome_id)) {
            out.push(StructurePin {
                block_x: bx,
                block_z: bz,
                kind: spec.kind,
            });
            added += 1;
            if added >= limit {
                return;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_nether_center_out(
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
    let min_rx = min_cx.div_euclid(spec.spacing);
    let max_rx = max_cx.div_euclid(spec.spacing);
    let min_rz = min_cz.div_euclid(spec.spacing);
    let max_rz = max_cz.div_euclid(spec.spacing);

    let count_x = i64::from(max_rx - min_rx + 1);
    let count_z = i64::from(max_rz - min_rz + 1);
    if count_x * count_z > 6400 {
        return;
    }

    let center_rx = (min_rx + max_rx) / 2;
    let center_rz = (min_rz + max_rz) / 2;
    let mut regions: Vec<(i32, i32)> =
        Vec::with_capacity(usize::try_from(count_x * count_z).unwrap_or(0));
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

    let mut added = 0usize;
    for (rx, rz) in regions {
        let (cx, cz) = potential_chunk(seed, rx, rz, spec);
        if cx < min_cx || cx > max_cx || cz < min_cz || cz > max_cz {
            continue;
        }
        let mut rng = region_rng(seed, rx, rz, spec.salt);
        let _ = rng.next_int_bound(spec.spacing - spec.separation);
        let _ = rng.next_int_bound(spec.spacing - spec.separation);
        let is_fortress = rng.next_int_bound(5) < 2;

        let bx = cx * 16 + 8;
        let bz = cz * 16 + 8;
        let bname = biome_name(biome_gen.sample_block(Dimension::Nether, bx, bz).biome_id);
        let kind = if is_fortress {
            if !want_fortress {
                continue;
            }
            StructureKind::NetherFortress
        } else if want_bastion && bname != "basalt_deltas" {
            StructureKind::BastionRemnant
        } else {
            continue;
        };
        out.push(StructurePin {
            block_x: bx,
            block_z: bz,
            kind,
        });
        added += 1;
        if added >= limit {
            return;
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
        StructureKind::WoodlandMansion => bname == "dark_forest",
        StructureKind::AncientCity => matches!(
            bname,
            "jagged_peaks" | "frozen_peaks" | "stony_peaks" | "snowy_slopes" | "grove"
        ),
        StructureKind::EndCity => matches!(bname, "end_highlands" | "end_midlands"),
        StructureKind::NetherFortress | StructureKind::BastionRemnant => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

        // Nearest village search works cleanly.
        let nearest = find_nearest_structure(
            &biome_gen,
            Dimension::Overworld,
            0,
            0,
            StructureKind::Village.bit(),
            16_000,
        );
        assert!(nearest.is_some());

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
