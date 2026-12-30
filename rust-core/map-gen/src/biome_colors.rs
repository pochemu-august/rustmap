//! Natural-toned, high-readability Chunkbase-style biome palette for all 62 vanilla MC 26.4.1 biomes.
//! Tuned so predicted seed terrain blends naturally with real explored Minecraft chunks.

use crate::biome_table::BIOME_NAMES;

/// Returns `[R, G, B]` for a vanilla biome index (`0..BIOME_NAMES.len()`).
#[inline]
pub fn biome_rgb(biome_id: u16) -> [u8; 3] {
    let Some(&name) = BIOME_NAMES.get(usize::from(biome_id)) else {
        return [160, 40, 160];
    };
    match name {
        // Oceans & Rivers (harmonized with vanilla Minecraft water tones)
        "deep_frozen_ocean" => [34, 60, 146],
        "frozen_ocean" => [118, 152, 220],
        "deep_cold_ocean" => [28, 54, 144],
        "cold_ocean" => [42, 82, 186],
        "deep_ocean" => [24, 52, 142],
        "ocean" => [44, 96, 204],
        "deep_lukewarm_ocean" => [28, 86, 158],
        "lukewarm_ocean" => [46, 132, 194],
        "warm_ocean" => [58, 168, 212],
        "frozen_river" => [148, 184, 236],
        "river" => [54, 118, 216],

        // Shores & Swamps
        "beach" => [236, 220, 156],
        "snowy_beach" => [230, 234, 216],
        "stony_shore" => [138, 142, 146],
        "swamp" => [78, 114, 72],
        "mangrove_swamp" => [58, 104, 68],

        // Plains, Meadows & Savannas
        "plains" => [132, 182, 86],
        "sunflower_plains" => [164, 198, 82],
        "meadow" => [124, 174, 106],
        "snowy_plains" => [234, 242, 246],
        "ice_spikes" => [170, 216, 242],
        "savanna" => [178, 174, 92],
        "savanna_plateau" => [162, 154, 88],
        "windswept_savanna" => [170, 152, 98],

        // Forests & Jungles
        "forest" => [68, 138, 56],
        "flower_forest" => [96, 158, 88],
        "birch_forest" => [112, 162, 86],
        "old_growth_birch_forest" => [102, 152, 78],
        "dark_forest" => [48, 88, 38],
        "dappled_forest" => [82, 146, 70],
        "pale_garden" => [114, 122, 112],
        "cherry_grove" => [238, 164, 198],
        "taiga" => [54, 108, 78],
        "snowy_taiga" => [152, 188, 180],
        "old_growth_pine_taiga" => [84, 114, 72],
        "old_growth_spruce_taiga" => [64, 100, 70],
        "jungle" => [58, 154, 38],
        "sparse_jungle" => [88, 168, 50],
        "bamboo_jungle" => [108, 174, 44],

        // Mountains, Hills & Peaks
        "windswept_hills" => [116, 132, 116],
        "windswept_gravelly_hills" => [134, 138, 136],
        "windswept_forest" => [84, 114, 88],
        "grove" => [180, 208, 204],
        "snowy_slopes" => [214, 230, 238],
        "jagged_peaks" => [224, 232, 240],
        "frozen_peaks" => [194, 222, 244],
        "stony_peaks" => [160, 162, 166],

        // Deserts, Badlands & Mushroom
        "desert" => [234, 204, 128],
        "badlands" => [206, 108, 58],
        "wooded_badlands" => [174, 122, 70],
        "eroded_badlands" => [228, 128, 70],
        "mushroom_fields" => [160, 94, 160],

        // Nether
        "nether_wastes" => [146, 56, 48],
        "soul_sand_valley" => [88, 138, 148],
        "crimson_forest" => [184, 38, 56],
        "warped_forest" => [42, 154, 138],
        "basalt_deltas" => [92, 92, 106],

        // The End
        "the_end" => [224, 218, 156],
        "end_highlands" => [206, 198, 136],
        "end_midlands" => [174, 166, 116],
        "end_barrens" => [124, 116, 94],
        "small_end_islands" => [48, 38, 66],

        // Overworld Caves
        "dripstone_caves" => [134, 108, 92],
        "lush_caves" => [118, 156, 72],
        "deep_dark" => [16, 36, 46],
        "sulfur_caves" => [198, 186, 84],
        "ice_caves" => [146, 206, 238],

        _ => [160, 40, 160],
    }
}

/// Returns whether the biome is a water body (oceans / rivers) for subtle shading adjustments.
#[inline]
pub fn is_water_biome(biome_id: u16) -> bool {
    matches!(
        BIOME_NAMES.get(usize::from(biome_id)).copied(),
        Some(
            "deep_frozen_ocean"
                | "frozen_ocean"
                | "deep_cold_ocean"
                | "cold_ocean"
                | "deep_ocean"
                | "ocean"
                | "deep_lukewarm_ocean"
                | "lukewarm_ocean"
                | "warm_ocean"
                | "frozen_river"
                | "river"
        )
    )
}

/// Returns the canonical biome path (e.g. `"plains"`, `"cherry_grove"`), or `"unknown"`.
#[inline]
pub fn biome_name(biome_id: u16) -> &'static str {
    BIOME_NAMES
        .get(usize::from(biome_id))
        .copied()
        .unwrap_or("unknown")
}
