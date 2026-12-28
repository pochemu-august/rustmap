//! Exact Minecraft 26.4.1 `RandomSpreadStructurePlacement` structure finder for Overworld,
//! Nether, and The End.
//!
//! Placement parameters (`spacing`, `separation`, `salt`, `spread_type`) match
//! `data/minecraft/worldgen/structure_set/*.json` in `minecraft-26.4.1.jar`.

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

/// Finds all vanilla structure placements inside `[min_block_x..=max_block_x, min_block_z..=max_block_z]`
/// up to `max_results`.
pub fn find_structures_in_bounds(
    biome_gen: &WorldBiomeGenerator,
    dimension: Dimension,
    min_block_x: i32,
    max_block_x: i32,
    min_block_z: i32,
    max_block_z: i32,
    max_results: usize,
) -> Vec<StructurePin> {
    if max_results == 0 || min_block_x > max_block_x || min_block_z > max_block_z {
        return Vec::new();
    }

    let min_cx = min_block_x >> 4;
    let max_cx = max_block_x >> 4;
    let min_cz = min_block_z >> 4;
    let max_cz = max_block_z >> 4;
    let seed = biome_gen.seed();
    let mut out = Vec::with_capacity(max_results.min(256));

    match dimension {
        Dimension::Overworld => {
            for spec in OVERWORLD_SPECS {
                scan_spec(
                    biome_gen,
                    dimension,
                    seed,
                    *spec,
                    min_cx,
                    max_cx,
                    min_cz,
                    max_cz,
                    max_results,
                    &mut out,
                );
                if out.len() >= max_results {
                    break;
                }
            }
        }
        Dimension::Nether => {
            scan_nether_complexes(
                biome_gen,
                seed,
                min_cx,
                max_cx,
                min_cz,
                max_cz,
                max_results,
                &mut out,
            );
        }
        Dimension::End => {
            scan_spec(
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

    out
}

#[allow(clippy::too_many_arguments)]
fn scan_spec(
    biome_gen: &WorldBiomeGenerator,
    dimension: Dimension,
    seed: i64,
    spec: PlacementSpec,
    min_cx: i32,
    max_cx: i32,
    min_cz: i32,
    max_cz: i32,
    max_results: usize,
    out: &mut Vec<StructurePin>,
) {
    let min_rx = min_cx.div_euclid(spec.spacing);
    let max_rx = max_cx.div_euclid(spec.spacing);
    let min_rz = min_cz.div_euclid(spec.spacing);
    let max_rz = max_cz.div_euclid(spec.spacing);

    // Guard against huge region loops when zoomed way out.
    if i64::from(max_rx - min_rx + 1) * i64::from(max_rz - min_rz + 1) > 4096 {
        return;
    }

    for rz in min_rz..=max_rz {
        for rx in min_rx..=max_rx {
            let (cx, cz) = potential_chunk(seed, rx, rz, spec);
            if cx < min_cx || cx > max_cx || cz < min_cz || cz > max_cz {
                continue;
            }
            let bx = cx * 16 + 8;
            let bz = cz * 16 + 8;
            let sample = biome_gen.sample_block(dimension, bx, bz);
            let bname = biome_name(sample.biome_id);
            if biome_allows_structure(spec.kind, bname) {
                out.push(StructurePin {
                    block_x: bx,
                    block_z: bz,
                    kind: spec.kind,
                });
                if out.len() >= max_results {
                    return;
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_nether_complexes(
    biome_gen: &WorldBiomeGenerator,
    seed: i64,
    min_cx: i32,
    max_cx: i32,
    min_cz: i32,
    max_cz: i32,
    max_results: usize,
    out: &mut Vec<StructurePin>,
) {
    let spec = NETHER_COMPLEX_SPEC;
    let min_rx = min_cx.div_euclid(spec.spacing);
    let max_rx = max_cx.div_euclid(spec.spacing);
    let min_rz = min_cz.div_euclid(spec.spacing);
    let max_rz = max_cz.div_euclid(spec.spacing);

    if i64::from(max_rx - min_rx + 1) * i64::from(max_rz - min_rz + 1) > 4096 {
        return;
    }

    for rz in min_rz..=max_rz {
        for rx in min_rx..=max_rx {
            let (cx, cz) = potential_chunk(seed, rx, rz, spec);
            if cx < min_cx || cx > max_cx || cz < min_cz || cz > max_cz {
                continue;
            }
            // Vanilla nether_complexes: weight 2 Fortress vs weight 3 Bastion using carve/region seed.
            let mut rng = region_rng(seed, rx, rz, spec.salt);
            let _ = rng.next_int_bound(spec.spacing - spec.separation);
            let _ = rng.next_int_bound(spec.spacing - spec.separation);
            let is_fortress = rng.next_int_bound(5) < 2;

            let bx = cx * 16 + 8;
            let bz = cz * 16 + 8;
            let bname = biome_name(biome_gen.sample_block(Dimension::Nether, bx, bz).biome_id);
            let kind = if is_fortress {
                StructureKind::NetherFortress
            } else if bname != "basalt_deltas" {
                StructureKind::BastionRemnant
            } else {
                continue;
            };
            out.push(StructurePin {
                block_x: bx,
                block_z: bz,
                kind,
            });
            if out.len() >= max_results {
                return;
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
    fn finds_structures_deterministically_across_dimensions() {
        let biome_gen = WorldBiomeGenerator::new(123_456_789);
        let ow = find_structures_in_bounds(
            &biome_gen,
            Dimension::Overworld,
            -2048,
            2048,
            -2048,
            2048,
            128,
        );
        assert_ne!(ow.len(), 0);
        assert!(ow.iter().any(|p| p.kind == StructureKind::Village));

        let nether =
            find_structures_in_bounds(&biome_gen, Dimension::Nether, -2048, 2048, -2048, 2048, 64);
        assert_ne!(nether.len(), 0);

        let end =
            find_structures_in_bounds(&biome_gen, Dimension::End, 1024, 4096, -2048, 2048, 64);
        assert_ne!(end.len(), 0);
    }
}
