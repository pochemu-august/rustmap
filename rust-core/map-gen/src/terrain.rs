//! Procedural Top-Down Terrain View synthesizer (`TileStyle::Terrain`).
//!
//! Renders unexplored seed regions as if chunks were already loaded from above (like Xaero's World
//! Map and `minecraftsearch.com` Terrain View), using multi-resolution LOD detail:
//! - **Coarse LOD (`zoom 5..=6`, 32..64 b/px):** fast continental elevation, ocean bathymetry,
//!   snowlines, and macro forest tinting (`32×32` grid + bilinear upscaling, `< 0.3 ms`/tile).
//! - **Medium LOD (`zoom 2..=4`, 4..16 b/px):** bilinear continuous heightmap, coastal beaches,
//!   steep cliff stone & Badlands terracotta strata, Frozen Ocean icebergs & ice floes with water
//!   drop-shadows, and procedural forest canopies with NW sun crown shadows & clearings.
//! - **Fine LOD (`zoom 0..=1`, 1..2 b/px):** block-level canopy crowns, flower/bamboo/chorus
//!   accents, Nether lava-sea ripples, and subtle block-grid micro-texture harmonized with real
//!   Minecraft `MapColor`s so loaded chunks replace predicted terrain without visual shock.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::similar_names,
    clippy::too_many_lines
)]

use map_core::Dimension;

use crate::biome_colors::{biome_name, biome_rgb, is_water_biome};
use crate::climate::WorldBiomeGenerator;
use crate::tiles::{MAX_ZOOM_LEVEL, TILE_SIZE};

const SEA_LEVEL: f32 = 63.0;

/// Ultra-fast branchless 2D integer hash returning `[0.0, 1.0]`.
#[inline]
fn hash_unit_2d(seed: u64, x: i64, z: i64) -> f32 {
    let mut h = seed
        .wrapping_add((x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_add((z as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9));
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    ((h >> 40) as u32) as f32 * (1.0 / 16_777_215.0)
}

/// Smooth 2D value noise in `[0.0, 1.0]` at world scale `cell_shift` (`1 << cell_shift` blocks).
#[inline]
fn value_noise_2d(seed: u64, wx: i64, wz: i64, cell_shift: u32) -> f32 {
    let cx = wx >> cell_shift;
    let cz = wz >> cell_shift;
    let mask = (1i64 << cell_shift) - 1;
    let inv = 1.0 / ((1u32 << cell_shift) as f32);
    let tx = ((wx & mask) as f32) * inv;
    let tz = ((wz & mask) as f32) * inv;
    let ux = tx * tx * (3.0 - 2.0 * tx);
    let uz = tz * tz * (3.0 - 2.0 * tz);

    let v00 = hash_unit_2d(seed, cx, cz);
    let v10 = hash_unit_2d(seed, cx + 1, cz);
    let v01 = hash_unit_2d(seed, cx, cz + 1);
    let v11 = hash_unit_2d(seed, cx + 1, cz + 1);
    let a = v00 + (v10 - v00) * ux;
    let b = v01 + (v11 - v01) * ux;
    a + (b - a) * uz
}

/// 2-octave fast FBM noise in `[0.0, 1.0]`.
#[inline]
fn fbm2(seed: u64, wx: i64, wz: i64, coarse_shift: u32, fine_shift: u32) -> f32 {
    let n0 = value_noise_2d(seed, wx, wz, coarse_shift);
    let n1 = value_noise_2d(seed ^ 0x517C_C1B7_2722_0A95, wx, wz, fine_shift);
    n0 * 0.65 + n1 * 0.35
}

#[inline]
fn lerp_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let k = t.clamp(0.0, 1.0);
    let inv = 1.0 - k;
    [
        (f32::from(a[0]) * inv + f32::from(b[0]) * k) as u8,
        (f32::from(a[1]) * inv + f32::from(b[1]) * k) as u8,
        (f32::from(a[2]) * inv + f32::from(b[2]) * k) as u8,
    ]
}

#[inline]
fn scale_rgb(rgb: [u8; 3], mult: f32) -> [u8; 3] {
    [
        (f32::from(rgb[0]) * mult).clamp(0.0, 255.0) as u8,
        (f32::from(rgb[1]) * mult).clamp(0.0, 255.0) as u8,
        (f32::from(rgb[2]) * mult).clamp(0.0, 255.0) as u8,
    ]
}

/// Tree canopy specification `(density_threshold, ground_rgb, canopy_dark_rgb, canopy_light_rgb, snow_dusted)`.
#[derive(Clone, Copy)]
struct CanopySpec {
    threshold: f32,
    ground: [u8; 3],
    crown_dark: [u8; 3],
    crown_light: [u8; 3],
    snow_dusted: bool,
}

#[inline]
fn canopy_spec_for_biome(bname: &str) -> Option<CanopySpec> {
    match bname {
        "forest" | "dappled_forest" => Some(CanopySpec {
            threshold: 0.36,
            ground: [114, 168, 76],
            crown_dark: [42, 98, 34],
            crown_light: [68, 134, 48],
            snow_dusted: false,
        }),
        "flower_forest" => Some(CanopySpec {
            threshold: 0.42,
            ground: [122, 176, 82],
            crown_dark: [50, 112, 42],
            crown_light: [82, 148, 62],
            snow_dusted: false,
        }),
        "birch_forest" | "old_growth_birch_forest" => Some(CanopySpec {
            threshold: 0.38,
            ground: [124, 172, 84],
            crown_dark: [74, 122, 54],
            crown_light: [106, 156, 78],
            snow_dusted: false,
        }),
        "dark_forest" => Some(CanopySpec {
            threshold: 0.20,
            ground: [78, 124, 54],
            crown_dark: [28, 62, 24],
            crown_light: [48, 88, 36],
            snow_dusted: false,
        }),
        "pale_garden" => Some(CanopySpec {
            threshold: 0.24,
            ground: [126, 132, 122],
            crown_dark: [86, 92, 86],
            crown_light: [116, 122, 114],
            snow_dusted: false,
        }),
        "cherry_grove" => Some(CanopySpec {
            threshold: 0.42,
            ground: [128, 178, 102],
            crown_dark: [212, 122, 164],
            crown_light: [246, 176, 208],
            snow_dusted: false,
        }),
        "taiga" => Some(CanopySpec {
            threshold: 0.35,
            ground: [96, 138, 86],
            crown_dark: [34, 72, 50],
            crown_light: [54, 102, 72],
            snow_dusted: false,
        }),
        "old_growth_pine_taiga" | "old_growth_spruce_taiga" => Some(CanopySpec {
            threshold: 0.30,
            ground: [112, 84, 54], // Podzol forest floor!
            crown_dark: [32, 68, 46],
            crown_light: [56, 98, 66],
            snow_dusted: false,
        }),
        "snowy_taiga" | "grove" => Some(CanopySpec {
            threshold: 0.36,
            ground: [232, 240, 245], // Crisp snow floor between dark spruces!
            crown_dark: [36, 70, 56],
            crown_light: [66, 108, 92],
            snow_dusted: true,
        }),
        "windswept_forest" => Some(CanopySpec {
            threshold: 0.48,
            ground: [114, 136, 106],
            crown_dark: [42, 82, 56],
            crown_light: [66, 110, 78],
            snow_dusted: false,
        }),
        "jungle" => Some(CanopySpec {
            threshold: 0.18,
            ground: [76, 158, 46],
            crown_dark: [30, 106, 20],
            crown_light: [58, 148, 36],
            snow_dusted: false,
        }),
        "bamboo_jungle" => Some(CanopySpec {
            threshold: 0.24,
            ground: [104, 144, 56],
            crown_dark: [48, 128, 28],
            crown_light: [114, 182, 46],
            snow_dusted: false,
        }),
        "sparse_jungle" => Some(CanopySpec {
            threshold: 0.52,
            ground: [96, 170, 54],
            crown_dark: [38, 118, 26],
            crown_light: [68, 156, 42],
            snow_dusted: false,
        }),
        "swamp" => Some(CanopySpec {
            threshold: 0.50,
            ground: [86, 112, 68],
            crown_dark: [50, 78, 42],
            crown_light: [74, 106, 58],
            snow_dusted: false,
        }),
        "mangrove_swamp" => Some(CanopySpec {
            threshold: 0.28,
            ground: [64, 96, 74],
            crown_dark: [40, 82, 44],
            crown_light: [68, 116, 58],
            snow_dusted: false,
        }),
        "savanna" | "savanna_plateau" | "windswept_savanna" => Some(CanopySpec {
            threshold: 0.74,
            ground: [170, 166, 92],
            crown_dark: [104, 114, 48],
            crown_light: [136, 144, 66],
            snow_dusted: false,
        }),
        "wooded_badlands" => Some(CanopySpec {
            threshold: 0.54,
            ground: [158, 132, 78],
            crown_dark: [92, 104, 50],
            crown_light: [122, 132, 66],
            snow_dusted: false,
        }),
        _ => None,
    }
}

#[inline]
fn badlands_strata_rgb(y: i32) -> [u8; 3] {
    match y.rem_euclid(17) {
        0..=2 => [206, 108, 56],  // Orange terracotta
        3 | 4 => [156, 92, 68],   // Standard terracotta
        5 | 6 => [186, 134, 46],  // Yellow terracotta
        7..=9 => [202, 104, 54],  // Orange terracotta
        10 | 11 => [118, 74, 54], // Brown terracotta
        12 | 13 => [144, 62, 48], // Red terracotta
        14 => [210, 180, 162],    // White terracotta band
        _ => [138, 134, 128],     // Light gray terracotta band
    }
}

#[inline]
fn canopy_density(seed: u64, wx: i64, wz: i64, zoom: u8) -> f32 {
    if zoom >= 3 {
        // Regional forest clusters (8..16 block crowns)
        fbm2(seed ^ 0xA3B1_9535_4A39_B70D, wx, wz, 4, 3)
    } else {
        // Individual tree crowns (3..8 block crowns) + macro forest clearings
        let macro_patch = value_noise_2d(seed ^ 0xA3B1_9535_4A39_B70D, wx, wz, 4);
        let crown = value_noise_2d(seed ^ 0x27D4_EB2F_1656_67C5, wx, wz, 2);
        macro_patch * 0.48 + crown * 0.52
    }
}

/// Renders a `TILE_SIZE x TILE_SIZE` RGBA8 tile in Realistic Top-Down Terrain View (`alpha = 255`),
/// adapting sample density and procedural micro-detail to `zoom_level` (`0..=6`).
pub fn generate_terrain_tile(
    biome_gen: &WorldBiomeGenerator,
    dimension: Dimension,
    zoom_level: u8,
    tile_x: i32,
    tile_z: i32,
) -> Vec<u8> {
    let zoom = zoom_level.min(MAX_ZOOM_LEVEL);
    let step = 1i64 << zoom;
    let tile_span = (TILE_SIZE as i64) * step;
    let base_x = i64::from(tile_x) * tile_span;
    let base_z = i64::from(tile_z) * tile_span;
    let seed_u64 = biome_gen.seed() as u64;

    // Coarse overview (zoom 5..=6) & close zoom 0 sample on a 33x33 grid (4px cells = 1089 pts);
    // Mid zoom (zoom 1..=4) samples on a 65x65 grid (2px cells = 4225 pts) with +1 border for
    // seamless bilinear height interpolation and zero tile-seam artifacts!
    let cell_px = if zoom == 0 || zoom >= 5 {
        4usize
    } else {
        2usize
    };
    let grid_n = TILE_SIZE / cell_px + 1;
    let cell_world = (cell_px as i64) * step;

    let mut g_biome = vec![0u16; grid_n * grid_n];
    let mut g_height = vec![0.0_f32; grid_n * grid_n];
    let mut g_temp = vec![0.0_f32; grid_n * grid_n];
    let mut g_eros = vec![0.0_f32; grid_n * grid_n];

    for gy in 0..grid_n {
        let wz = (base_z + (gy as i64) * cell_world).clamp(-30_000_000, 30_000_000) as i32;
        let row = gy * grid_n;
        for gx in 0..grid_n {
            let wx = (base_x + (gx as i64) * cell_world).clamp(-30_000_000, 30_000_000) as i32;
            let s = biome_gen.sample_terrain_point(dimension, wx, wz);
            let idx = row + gx;
            g_biome[idx] = s.biome_id;
            g_height[idx] = s.height_y;
            g_temp[idx] = s.temperature;
            g_eros[idx] = s.erosion;
        }
    }

    // Interpolate smooth continuous heightmap + per-pixel attributes across 128x128 pixels.
    let mut heights = vec![0.0_f32; TILE_SIZE * TILE_SIZE];
    let mut biomes = vec![0u16; TILE_SIZE * TILE_SIZE];
    let mut temps = vec![0.0_f32; TILE_SIZE * TILE_SIZE];
    let mut erosions = vec![0.0_f32; TILE_SIZE * TILE_SIZE];
    let inv_cell = 1.0 / (cell_px as f32);

    for py in 0..TILE_SIZE {
        let gy = py / cell_px;
        let fy = ((py % cell_px) as f32) * inv_cell;
        let near_gy = if fy < 0.5 { gy } else { gy + 1 };
        let row0 = gy * grid_n;
        let row1 = (gy + 1) * grid_n;
        let out_row = py * TILE_SIZE;

        for px in 0..TILE_SIZE {
            let gx = px / cell_px;
            let fx = ((px % cell_px) as f32) * inv_cell;
            let near_gx = if fx < 0.5 { gx } else { gx + 1 };

            let h00 = g_height[row0 + gx];
            let h10 = g_height[row0 + gx + 1];
            let h01 = g_height[row1 + gx];
            let h11 = g_height[row1 + gx + 1];
            let h0 = h00 + (h10 - h00) * fx;
            let h1 = h01 + (h11 - h01) * fx;

            let idx = out_row + px;
            let near_idx = near_gy * grid_n + near_gx;
            heights[idx] = h0 + (h1 - h0) * fy;
            biomes[idx] = g_biome[near_idx];
            temps[idx] = g_temp[near_idx];
            erosions[idx] = g_eros[near_idx];
        }
    }

    let mut rgba = vec![0u8; TILE_SIZE * TILE_SIZE * 4];
    let detail_lod = zoom <= 4;
    let fine_lod = zoom <= 1;
    let inv_step_scale = 1.0 / ((step as f32).sqrt());

    for py in 0..TILE_SIZE {
        let wz = base_z + (py as i64) * step;
        let row_off = py * TILE_SIZE;
        let prev_row = py.saturating_sub(1) * TILE_SIZE;
        let next_row = (py + 1).min(TILE_SIZE - 1) * TILE_SIZE;

        for px in 0..TILE_SIZE {
            let wx = base_x + (px as i64) * step;
            let idx = row_off + px;
            let biome_id = biomes[idx];
            let bname = biome_name(biome_id);
            let h = heights[idx];

            // Directional NW sun derivative + slope magnitude in blocks/pixel
            let h_nw = heights[prev_row + px.saturating_sub(1)];
            let h_se = heights[next_row + (px + 1).min(TILE_SIZE - 1)];
            let dh_sun = (h - h_nw) * inv_step_scale;
            let slope_mag = ((h_se - h_nw).abs() * 0.65) * inv_step_scale;

            let rgb = match dimension {
                Dimension::Overworld => shade_overworld_pixel(
                    seed_u64,
                    wx,
                    wz,
                    step,
                    zoom,
                    detail_lod,
                    fine_lod,
                    biome_id,
                    bname,
                    h,
                    temps[idx],
                    erosions[idx],
                    dh_sun,
                    slope_mag,
                ),
                Dimension::Nether => shade_nether_pixel(
                    seed_u64, wx, wz, zoom, detail_lod, fine_lod, biome_id, bname, h, dh_sun,
                ),
                Dimension::End => {
                    shade_end_pixel(seed_u64, wx, wz, fine_lod, biome_id, bname, h, dh_sun)
                }
            };

            let out = idx * 4;
            rgba[out] = rgb[0];
            rgba[out + 1] = rgb[1];
            rgba[out + 2] = rgb[2];
            rgba[out + 3] = 255;
        }
    }

    rgba
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn shade_overworld_pixel(
    seed: u64,
    wx: i64,
    wz: i64,
    step: i64,
    zoom: u8,
    detail_lod: bool,
    fine_lod: bool,
    biome_id: u16,
    bname: &str,
    height_y: f32,
    temp: f32,
    erosion: f32,
    dh_sun: f32,
    slope_mag: f32,
) -> [u8; 3] {
    let water_biome = is_water_biome(biome_id);
    // Depress riverbeds/ocean floors cleanly below sea level while letting islands emerge.
    let effective_y = if water_biome {
        height_y.min(if bname.contains("deep_") {
            42.0
        } else if bname.contains("river") {
            58.5
        } else {
            54.0
        })
    } else {
        height_y
    };

    // 1. Water, Bathymetry & Frozen Ocean Icebergs / Ice Floes
    if effective_y < SEA_LEVEL - 0.25 {
        let depth = (SEA_LEVEL - effective_y).max(0.4);

        // Frozen Ocean / Frozen River ice sheets & 3D icebergs (like left half of MinecraftSearch!)
        if matches!(bname, "frozen_ocean" | "deep_frozen_ocean" | "frozen_river") {
            let ice_field = if detail_lod {
                fbm2(seed ^ 0x4943_455F_464C_4F45, wx, wz, 5, 3)
            } else {
                value_noise_2d(seed ^ 0x4943_455F_464C_4F45, wx, wz, 6)
            };
            let floe_thresh = if bname == "frozen_river" {
                0.28
            } else if bname == "frozen_ocean" {
                0.38
            } else {
                0.53
            };
            if ice_field > floe_thresh {
                let ridge = (ice_field - floe_thresh) / (1.0 - floe_thresh);
                let ice_rgb = if ridge > 0.44 {
                    // Snow-capped iceberg crest with directional lighting
                    let berg_shade =
                        (1.0 + dh_sun * 0.09 + (ridge - 0.44) * 0.22).clamp(0.84, 1.12);
                    scale_rgb([234, 242, 250], berg_shade)
                } else if ridge > 0.16 {
                    // Packed ice / blue-ice shelf
                    [168, 200, 244]
                } else {
                    // Crisp ice floe rim
                    [136, 174, 232]
                };
                return ice_rgb;
            }
            // Subtle dark drop-shadow in the water right to the SE of an ice floe!
            if detail_lod {
                let nw_ice = fbm2(seed ^ 0x4943_455F_464C_4F45, wx - step, wz - step, 5, 3);
                if nw_ice > floe_thresh {
                    return [24, 44, 118];
                }
            }
        }

        // Swamp / Mangrove murky shallow water
        let (shallow_rgb, mid_rgb, deep_rgb) = match bname {
            "warm_ocean" => ([74, 194, 214], [46, 152, 204], [28, 102, 168]),
            "lukewarm_ocean" | "deep_lukewarm_ocean" => {
                ([64, 164, 206], [40, 122, 188], [24, 78, 150])
            }
            "cold_ocean" | "deep_cold_ocean" => ([56, 104, 194], [38, 76, 174], [24, 48, 134]),
            "frozen_ocean" | "deep_frozen_ocean" | "frozen_river" => {
                ([62, 98, 188], [40, 68, 166], [26, 46, 132])
            }
            "swamp" | "mangrove_swamp" => ([76, 106, 88], [56, 86, 78], [42, 66, 64]),
            _ => ([68, 136, 216], [44, 96, 198], [24, 54, 142]),
        };

        let mut water_rgb = if depth < 3.5 {
            // Translucent shallow shelf revealing sandy/gravel seabed
            let sand_tint = if temp < -0.35 {
                [146, 154, 166]
            } else {
                [184, 182, 140]
            };
            let base_shallow = lerp_rgb(sand_tint, shallow_rgb, 0.72);
            lerp_rgb(base_shallow, mid_rgb, depth / 3.5)
        } else if depth < 14.0 {
            lerp_rgb(mid_rgb, deep_rgb, (depth - 3.5) / 10.5)
        } else {
            scale_rgb(deep_rgb, (1.0 - (depth - 14.0) * 0.008).clamp(0.76, 1.0))
        };

        if fine_lod {
            let ripple = (hash_unit_2d(seed ^ 0x7761_7465_7200, wx >> 1, wz >> 1) - 0.5) * 0.04;
            water_rgb = scale_rgb(water_rgb, 1.0 + ripple);
        }
        return water_rgb;
    }

    // 2. Swamp water puddles at sea level (Xaero-style marsh look)
    if detail_lod && matches!(bname, "swamp" | "mangrove_swamp") && effective_y < 64.6 {
        let puddle = value_noise_2d(seed ^ 0x5357_414D_5000, wx, wz, 3);
        if puddle < 0.34 {
            return [62, 94, 82];
        }
    }

    // 3. Base Ground Block Palette (harmonized with Minecraft MapColor & GrassColor)
    let mut base_rgb = biome_rgb(biome_id);
    let mut skip_canopy = false;

    // Natural sandy / snowy / stony beaches right along the shoreline (Y = 62.7 .. 65.2)
    if effective_y < 65.2
        && slope_mag < 2.3
        && !matches!(
            bname,
            "swamp"
                | "mangrove_swamp"
                | "mushroom_fields"
                | "badlands"
                | "eroded_badlands"
                | "wooded_badlands"
                | "ice_spikes"
        )
    {
        let shore_t = ((65.2 - effective_y) / 2.4).clamp(0.0, 1.0);
        if shore_t > 0.25 {
            let shore_rgb = if temp < -0.42 || bname.contains("snowy") || bname.contains("frozen") {
                [230, 235, 224]
            } else if erosion < -0.32 || bname == "stony_shore" || bname.contains("windswept") {
                [142, 144, 148]
            } else {
                [234, 218, 156]
            };
            base_rgb = lerp_rgb(base_rgb, shore_rgb, (shore_t * 1.15).clamp(0.0, 1.0));
            if shore_t > 0.55 {
                skip_canopy = true;
            }
        }
    }

    // Badlands terracotta strata & red sand
    if matches!(bname, "badlands" | "eroded_badlands" | "wooded_badlands") {
        if effective_y > 71.0 || slope_mag > 1.3 {
            base_rgb = badlands_strata_rgb(effective_y.round() as i32);
            if bname != "wooded_badlands" || effective_y < 96.0 {
                skip_canopy = true;
            }
        } else {
            base_rgb = [212, 118, 58]; // Red sand basin
        }
    }

    // Steep rocky mountain cliffs expose stone/andesite
    if slope_mag > 2.4 && !matches!(bname, "badlands" | "eroded_badlands" | "ice_spikes") {
        let rock_t = ((slope_mag - 2.4) * 0.45).clamp(0.0, 0.92);
        let rock_rgb = if temp < -0.4 || effective_y > 148.0 {
            [144, 150, 160]
        } else {
            [126, 128, 132]
        };
        base_rgb = lerp_rgb(base_rgb, rock_rgb, rock_t);
        if rock_t > 0.45 {
            skip_canopy = true;
        }
    }

    // High-altitude snowlines on peaks & cold ridges
    let snow_line = 142.0 + temp * 26.0;
    if effective_y > snow_line && !matches!(bname, "desert" | "badlands" | "eroded_badlands") {
        let snow_t = ((effective_y - snow_line) * 0.08).clamp(0.0, 0.96);
        let snow_rgb = if bname == "frozen_peaks" || bname == "ice_spikes" {
            [196, 224, 246]
        } else {
            [240, 246, 250]
        };
        base_rgb = lerp_rgb(base_rgb, snow_rgb, snow_t);
        if snow_t > 0.5 {
            skip_canopy = true;
        }
    }

    // 4. Procedural Forest Canopies & Tree Crown Drop-Shadows (Zoom 0..=4)
    let mut canopy_mult = 1.0_f32;
    if !skip_canopy && let Some(spec) = canopy_spec_for_biome(bname) {
        if detail_lod {
            let d_here = canopy_density(seed, wx, wz, zoom);
            let shadow_step = step.max(2);
            let d_nw = canopy_density(seed, wx - shadow_step, wz - shadow_step, zoom);
            if d_here > spec.threshold {
                let crown_t = ((d_here - spec.threshold) / (1.0 - spec.threshold)).clamp(0.0, 1.0);
                base_rgb = lerp_rgb(spec.crown_dark, spec.crown_light, crown_t);
                if spec.snow_dusted && crown_t > 0.58 {
                    base_rgb = lerp_rgb(base_rgb, [232, 242, 246], (crown_t - 0.58) * 1.4);
                }
                // Sunlit NW edge of tree crown vs shaded SE edge
                let crown_sun = (d_here - d_nw).clamp(-0.22, 0.22);
                canopy_mult = 1.0 + crown_sun * 0.55;
            } else {
                base_rgb = spec.ground;
                // Crisp tree shadow cast onto ground clearing from a NW tree crown!
                if d_nw > spec.threshold {
                    canopy_mult = 0.79;
                }
            }
        } else {
            // Coarse LOD 5..=6: smooth blend of forest ground & canopy average so macro brightness
            // matches fine zoom without high-frequency aliasing!
            let cover = 1.0 - spec.threshold;
            let avg_crown = lerp_rgb(spec.crown_dark, spec.crown_light, 0.5);
            base_rgb = lerp_rgb(spec.ground, avg_crown, cover * 0.85);
        }
    }

    // 5. Close-up block micro-grain & flower accents (Zoom 0..=1, 1..2 b/px)
    if fine_lod {
        let grain = hash_unit_2d(seed ^ 0x4752_4149_4E00, wx, wz);
        if bname == "flower_forest" && grain > 0.965 {
            base_rgb = match (wx.wrapping_add(wz)).rem_euclid(3) {
                0 => [238, 86, 98],   // Poppy / Tulip
                1 => [246, 212, 74],  // Dandelion
                _ => [186, 118, 232], // Allium
            };
        } else if bname == "sunflower_plains" && grain > 0.955 {
            base_rgb = [244, 206, 56];
        } else {
            canopy_mult *= 0.965 + grain * 0.07;
        }
    }

    // 6. Directional NW Sun Hillshading + Subtle Altitude Contrast
    let sun = (dh_sun * 0.075).clamp(-0.24, 0.24);
    let alt = ((effective_y - SEA_LEVEL) * 0.0012).clamp(-0.05, 0.11);
    let total_shade = ((1.0 + sun + alt) * canopy_mult).clamp(0.62, 1.24);
    let mut lit = scale_rgb(base_rgb, total_shade);

    // Cool atmospheric blue-tint in deep mountain shadows (snow & rock)
    if sun < -0.06
        && (effective_y > snow_line || bname.contains("snowy") || bname.contains("peaks"))
    {
        lit[2] = lit[2].saturating_add(((-sun) * 38.0) as u8);
    }
    lit
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn shade_nether_pixel(
    seed: u64,
    wx: i64,
    wz: i64,
    zoom: u8,
    detail_lod: bool,
    fine_lod: bool,
    biome_id: u16,
    bname: &str,
    basin_y: f32,
    dh_sun: f32,
) -> [u8; 3] {
    // Glowing Nether lava sea in low cavern basins (matches LoadedChunkExtractor Y<=122 floor view!)
    let lava_noise = if detail_lod {
        fbm2(seed ^ 0x4C41_5641_5345_4100, wx, wz, 5, 3)
    } else {
        value_noise_2d(seed ^ 0x4C41_5641_5345_4100, wx, wz, 6)
    };
    let effective_y = basin_y + (lava_noise - 0.5) * 18.0;
    if effective_y < 31.5 {
        let glow = ((31.5 - effective_y) * 0.14).clamp(0.0, 1.0);
        let mut lava = lerp_rgb([214, 86, 22], [248, 146, 38], glow);
        if fine_lod {
            let spark = hash_unit_2d(seed ^ 0x4C41_5641, wx, wz);
            if spark > 0.93 {
                lava = [255, 192, 68];
            }
        }
        return lava;
    }

    let mut base = biome_rgb(biome_id);
    if detail_lod {
        let n = canopy_density(seed ^ 0x4E45_5448_4552, wx, wz, zoom);
        match bname {
            "crimson_forest" if n > 0.42 => base = lerp_rgb([126, 24, 36], [198, 42, 58], n),
            "warped_forest" if n > 0.42 => base = lerp_rgb([24, 114, 108], [52, 174, 154], n),
            "basalt_deltas" if n > 0.46 => base = lerp_rgb([68, 68, 78], [116, 116, 128], n),
            "soul_sand_valley" if n > 0.52 => base = [104, 84, 68], // Soul soil / sand patches
            _ => {}
        }
    }
    let shade = (1.0 + (dh_sun * 0.06).clamp(-0.20, 0.20)).clamp(0.74, 1.18);
    scale_rgb(base, shade)
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn shade_end_pixel(
    seed: u64,
    wx: i64,
    wz: i64,
    fine_lod: bool,
    biome_id: u16,
    bname: &str,
    island_y: f32,
    dh_sun: f32,
) -> [u8; 3] {
    if island_y < 0.0 {
        // Deep outer/inner End void with subtle ring marker at r = 1024
        let d2 = wx.saturating_mul(wx).saturating_add(wz.saturating_mul(wz));
        if (1008 * 1008..=1024 * 1024).contains(&d2) {
            return [46, 38, 72];
        }
        if fine_lod && hash_unit_2d(seed ^ 0x564F_4944, wx >> 1, wz >> 1) > 0.992 {
            return [42, 36, 64];
        }
        return [18, 15, 30];
    }

    let mut base = match bname {
        "the_end" => [224, 218, 158],
        "end_highlands" => [214, 206, 146],
        "end_midlands" => [188, 180, 128],
        _ => biome_rgb(biome_id),
    };
    if fine_lod && bname == "end_highlands" {
        let chorus = hash_unit_2d(seed ^ 0x4348_4F52_5553, wx >> 1, wz >> 1);
        if chorus > 0.955 {
            base = [142, 92, 162]; // Chorus plant bloom!
        }
    }
    let shade = (1.0 + (dh_sun * 0.065).clamp(-0.18, 0.18)).clamp(0.78, 1.16);
    scale_rgb(base, shade)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terrain_tiles_render_opaque_varied_pixels_across_all_dimensions_and_lods() {
        let biome_gen = WorldBiomeGenerator::new(123_456_789);
        for dim in [Dimension::Overworld, Dimension::Nether, Dimension::End] {
            for zoom in [0u8, 3, 6] {
                let rgba = generate_terrain_tile(&biome_gen, dim, zoom, 0, 0);
                assert_eq!(rgba.len(), TILE_SIZE * TILE_SIZE * 4);
                assert!(rgba.chunks_exact(4).all(|px| px[3] == 255));
                let first = &rgba[0..3];
                assert!(
                    rgba.chunks_exact(4).any(|px| &px[0..3] != first),
                    "expected spatial variation for {dim:?} zoom {zoom}"
                );
            }
        }
    }
}
