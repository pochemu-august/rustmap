//! Pure safe Rust port of `Cubitect/cubiomes` structure variant solvers, 3D End surface terrain
//! height & End City piece generator (End Ship / Elytra detection), decorator feature finders
//! (Buried Treasure, Mineshaft, Amethyst Geode, Desert Well, End Gateway), and world spawn
//! estimator, adapted and extended for **Minecraft 26.4.1**.
//!
//! Portions derived from `cubiomes` (<https://github.com/Cubitect/cubiomes>),
//! Copyright (c) 2020 Cubitect, distributed under the MIT License (see `THIRD_PARTY_NOTICES.md`).

#![allow(
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::items_after_statements,
    clippy::too_many_arguments,
    clippy::too_many_lines
)]

use crate::biome_colors::biome_name;
use crate::climate::WorldBiomeGenerator;
use crate::rng::{LegacyRandom, McRandom, XoroshiroRandom, get_population_seed};
use crate::splines::{SplineInput, overworld_offset};
use crate::vanilla_noise::{PerlinNoise, SimplexNoise, end_outer_island_height};

/// Variant flag bit 0: Abandoned (Zombie) Village.
pub const VARIANT_ABANDONED_VILLAGE: u8 = 1 << 0;
/// Variant flag bit 1: Igloo with secret underground basement.
pub const VARIANT_IGLOO_BASEMENT: u8 = 1 << 1;
/// Variant flag bit 2: Giant Ruined Portal (5% chance).
pub const VARIANT_PORTAL_GIANT: u8 = 1 << 2;
/// Variant flag bit 3: Underground Ruined Portal.
pub const VARIANT_PORTAL_UNDERGROUND: u8 = 1 << 3;
/// Variant flag bit 4: End City contains an End Ship (with Elytra).
pub const VARIANT_END_SHIP: u8 = 1 << 4;
/// Variant flag bit 5: Badlands (Mesa) surface Mineshaft.
pub const VARIANT_MESA_MINESHAFT: u8 = 1 << 5;
/// Variant flag bit 6: Treasure-room Bastion Remnant.
pub const VARIANT_TREASURE_BASTION: u8 = 1 << 6;
/// Variant flag bit 7: Beached Shipwreck.
pub const VARIANT_BEACHED_SHIPWRECK: u8 = 1 << 7;

// =============================================================================
// 1. 3D End Surface Terrain & End City Viability (`cubiomes` `SurfaceNoise`)
// =============================================================================

const UPPER_DROP: [f64; 33] = [
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    63.0 / 64.0,
    62.0 / 64.0,
    61.0 / 64.0,
    60.0 / 64.0,
    59.0 / 64.0,
    58.0 / 64.0,
    57.0 / 64.0,
    56.0 / 64.0,
    55.0 / 64.0,
    54.0 / 64.0,
    53.0 / 64.0,
    52.0 / 64.0,
    51.0 / 64.0,
    50.0 / 64.0,
    49.0 / 64.0,
    48.0 / 64.0,
    47.0 / 64.0,
    46.0 / 64.0,
];

const LOWER_DROP: [f64; 33] = [
    0.0,
    0.0,
    1.0 / 7.0,
    2.0 / 7.0,
    3.0 / 7.0,
    4.0 / 7.0,
    5.0 / 7.0,
    6.0 / 7.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
    1.0,
];

/// Exact 3D `SurfaceNoise` for The End (`DIM_END`), ported from `cubiomes/biomenoise.c`.
#[derive(Debug, Clone)]
pub struct EndSurfaceNoise {
    octmin: Vec<PerlinNoise>,
    octmax: Vec<PerlinNoise>,
    octmain: Vec<PerlinNoise>,
}

impl EndSurfaceNoise {
    /// Initializes the 16 + 16 + 8 End surface Perlin octaves from `seed`.
    pub fn new(seed: i64) -> Self {
        let mut rng = LegacyRandom::new(seed);
        let mut octmin = Vec::with_capacity(16);
        for _ in 0..16 {
            octmin.push(PerlinNoise::new(&mut rng));
        }
        let mut octmax = Vec::with_capacity(16);
        for _ in 0..16 {
            octmax.push(PerlinNoise::new(&mut rng));
        }
        let mut octmain = Vec::with_capacity(8);
        for _ in 0..8 {
            octmain.push(PerlinNoise::new(&mut rng));
        }
        Self {
            octmin,
            octmax,
            octmain,
        }
    }

    fn sample_between(&self, x: i32, y: i32, z: i32, noise_min: f64, noise_max: f64) -> f64 {
        let xz_scale = 684.412 * 2.0;
        let y_scale = 684.412 * 1.0;
        let mut vmin = 0.0_f64;
        let mut vmax = 0.0_f64;

        let mut persist = 1.0 / 32_768.0;
        let mut amp = 64.0;
        let xf = f64::from(x);
        let yf = f64::from(y);
        let zf = f64::from(z);

        for i in (0..16).rev() {
            let dx = xf * xz_scale * persist;
            let dz = zf * xz_scale * persist;
            let sy = y_scale * persist;
            let dy = yf * sy;

            vmin += self.octmin[i].get_f64_clamped(dx, dy, dz, sy, dy) * amp;
            vmax += self.octmax[i].get_f64_clamped(dx, dy, dz, sy, dy) * amp;
            if vmin - amp > noise_max && vmax - amp > noise_max {
                return noise_max;
            }
            if vmin + amp < noise_min && vmax + amp < noise_min {
                return noise_min;
            }
            amp *= 0.5;
            persist *= 2.0;
        }

        let xz_step = xz_scale / 80.0;
        let y_step = y_scale / 160.0;
        let mut vmain = 0.5_f64;
        persist = 1.0 / 128.0;
        amp = 0.05 * 128.0;

        for i in (0..8).rev() {
            let dx = xf * xz_step * persist;
            let dz = zf * xz_step * persist;
            let sy = y_step * persist;
            let dy = yf * sy;

            vmain += self.octmain[i].get_f64_clamped(dx, dy, dz, sy, dy) * amp;
            if vmain - amp > 1.0 {
                return vmax;
            }
            if vmain + amp < 0.0 {
                return vmin;
            }
            amp *= 0.5;
            persist *= 2.0;
        }

        if vmain <= 0.0 {
            vmin
        } else if vmain >= 1.0 {
            vmax
        } else {
            vmin + vmain * (vmax - vmin)
        }
    }

    fn sample_column_end<const N: usize>(
        &self,
        island_noise: &SimplexNoise,
        cell_x: i32,
        cell_z: i32,
        col_y_min: usize,
    ) -> [f64; N] {
        let mut col = [-30.0_f64; N];
        // Include central island contribution `100 - sqrt(64*(x^2+z^2))` + outer islands.
        let r_sq =
            64.0 * (f64::from(cell_x) * f64::from(cell_x) + f64::from(cell_z) * f64::from(cell_z));
        let central = (100.0 - r_sq.sqrt()).clamp(-100.0, 80.0);
        let outer = f64::from(end_outer_island_height(island_noise, cell_x, cell_z));
        let depth = central.max(outer) - 8.0;

        for (offset, slot) in col.iter_mut().enumerate() {
            let y = col_y_min + offset;
            if LOWER_DROP[y] == 0.0 {
                *slot = -30.0;
                continue;
            }
            let noise = self.sample_between(cell_x, y as i32, cell_z, -128.0, 128.0);
            let mut clamped = noise + depth;
            clamped = -3000.0 + UPPER_DROP[y] * (clamped - (-3000.0));
            clamped = -30.0 + LOWER_DROP[y] * (clamped - (-30.0));
            *slot = clamped;
        }
        col
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn lerp3(
    dy: f64,
    dx: f64,
    dz: f64,
    v000: f64,
    v010: f64,
    v100: f64,
    v110: f64,
    v001: f64,
    v011: f64,
    v101: f64,
    v111: f64,
) -> f64 {
    let a00 = v000 + dy * (v010 - v000);
    let a10 = v100 + dy * (v110 - v100);
    let a01 = v001 + dy * (v011 - v001);
    let a11 = v101 + dy * (v111 - v101);
    let b0 = a00 + dx * (a10 - a00);
    let b1 = a01 + dx * (a11 - a01);
    b0 + dz * (b1 - b0)
}

fn surface_height_from_cols<const N: usize>(
    ncol00: &[f64; N],
    ncol01: &[f64; N],
    ncol10: &[f64; N],
    ncol11: &[f64; N],
    col_y_min: i32,
    blocks_per_cell: i32,
    dx: f64,
    dz: f64,
) -> i32 {
    for idx in (0..(N - 1)).rev() {
        let v000 = ncol00[idx];
        let v001 = ncol01[idx];
        let v100 = ncol10[idx];
        let v101 = ncol11[idx];
        let v010 = ncol00[idx + 1];
        let v011 = ncol01[idx + 1];
        let v110 = ncol10[idx + 1];
        let v111 = ncol11[idx + 1];

        for y in (0..blocks_per_cell).rev() {
            let dy = f64::from(y) / f64::from(blocks_per_cell);
            let noise = lerp3(dy, dx, dz, v000, v010, v100, v110, v001, v011, v101, v111);
            if noise > 0.0 {
                return (col_y_min + idx as i32) * blocks_per_cell + y;
            }
        }
    }
    0
}

/// Exact port of `cubiomes` `isViableEndCityTerrain` (`y0 = 15..=18`, rotated 4 corners `>= 60`).
/// Returns `Some(min_corner_y)` when all 4 corners are at `Y >= 60`, else `None`.
pub fn viable_end_city_terrain(
    biome_gen: &WorldBiomeGenerator,
    seed: i64,
    chunk_x: i32,
    chunk_z: i32,
) -> Option<i16> {
    // End City distance guard from `getStructurePos`: chunk origin squared distance >= 1008^2.
    let ox = i64::from(chunk_x * 16);
    let oz = i64::from(chunk_z * 16);
    if ox * ox + oz * oz < 1_008 * 1_008 {
        return None;
    }

    let bx = chunk_x * 16 + 7;
    let bz = chunk_z * 16 + 7;
    let cell_x = bx >> 3;
    let cell_z = bz >> 3;
    let sn = biome_gen.end_surface();
    let en = biome_gen.end_island();

    const Y0: usize = 15;
    const YN: usize = 4; // 15..=18

    let c00 = sn.sample_column_end::<YN>(en, cell_x, cell_z, Y0);
    let c01 = sn.sample_column_end::<YN>(en, cell_x, cell_z + 1, Y0);
    let c10 = sn.sample_column_end::<YN>(en, cell_x + 1, cell_z, Y0);
    let c11 = sn.sample_column_end::<YN>(en, cell_x + 1, cell_z + 1, Y0);

    let frac = |v: i32| f64::from(v & 7) / 8.0;
    let h00 = surface_height_from_cols(&c00, &c01, &c10, &c11, Y0 as i32, 4, frac(bx), frac(bz));
    if h00 < 60 {
        return None;
    }

    let mut rng = LegacyRandom::from_large_feature_seed(seed, chunk_x, chunk_z);
    let rot = rng.next_int_bound(4);
    let (h01, h10, h11) = match rot {
        0 => {
            let c02 = sn.sample_column_end::<YN>(en, cell_x, cell_z + 2, Y0);
            let c12 = sn.sample_column_end::<YN>(en, cell_x + 1, cell_z + 2, Y0);
            let c20 = sn.sample_column_end::<YN>(en, cell_x + 2, cell_z, Y0);
            let c21 = sn.sample_column_end::<YN>(en, cell_x + 2, cell_z + 1, Y0);
            let c22 = sn.sample_column_end::<YN>(en, cell_x + 2, cell_z + 2, Y0);
            (
                surface_height_from_cols(
                    &c01,
                    &c02,
                    &c11,
                    &c12,
                    Y0 as i32,
                    4,
                    frac(bx),
                    frac(bz + 5),
                ),
                surface_height_from_cols(
                    &c10,
                    &c11,
                    &c20,
                    &c21,
                    Y0 as i32,
                    4,
                    frac(bx + 5),
                    frac(bz),
                ),
                surface_height_from_cols(
                    &c11,
                    &c12,
                    &c21,
                    &c22,
                    Y0 as i32,
                    4,
                    frac(bx + 5),
                    frac(bz + 5),
                ),
            )
        }
        1 => {
            let c02 = sn.sample_column_end::<YN>(en, cell_x, cell_z + 2, Y0);
            let c12 = sn.sample_column_end::<YN>(en, cell_x + 1, cell_z + 2, Y0);
            (
                surface_height_from_cols(
                    &c01,
                    &c02,
                    &c11,
                    &c12,
                    Y0 as i32,
                    4,
                    frac(bx),
                    frac(bz + 5),
                ),
                surface_height_from_cols(
                    &c00,
                    &c01,
                    &c10,
                    &c11,
                    Y0 as i32,
                    4,
                    frac(bx - 5),
                    frac(bz),
                ),
                surface_height_from_cols(
                    &c01,
                    &c02,
                    &c11,
                    &c12,
                    Y0 as i32,
                    4,
                    frac(bx - 5),
                    frac(bz + 5),
                ),
            )
        }
        2 => (
            surface_height_from_cols(&c00, &c01, &c10, &c11, Y0 as i32, 4, frac(bx), frac(bz - 5)),
            surface_height_from_cols(&c00, &c01, &c10, &c11, Y0 as i32, 4, frac(bx - 5), frac(bz)),
            surface_height_from_cols(
                &c00,
                &c01,
                &c10,
                &c11,
                Y0 as i32,
                4,
                frac(bx - 5),
                frac(bz - 5),
            ),
        ),
        _ => {
            let c20 = sn.sample_column_end::<YN>(en, cell_x + 2, cell_z, Y0);
            let c21 = sn.sample_column_end::<YN>(en, cell_x + 2, cell_z + 1, Y0);
            (
                surface_height_from_cols(
                    &c00,
                    &c01,
                    &c10,
                    &c11,
                    Y0 as i32,
                    4,
                    frac(bx),
                    frac(bz - 5),
                ),
                surface_height_from_cols(
                    &c10,
                    &c11,
                    &c20,
                    &c21,
                    Y0 as i32,
                    4,
                    frac(bx + 5),
                    frac(bz),
                ),
                surface_height_from_cols(
                    &c10,
                    &c11,
                    &c20,
                    &c21,
                    Y0 as i32,
                    4,
                    frac(bx + 5),
                    frac(bz - 5),
                ),
            )
        }
    };

    let min_h = h00.min(h01).min(h10).min(h11);
    if min_h >= 60 {
        Some(min_h as i16)
    } else {
        None
    }
}

// =============================================================================
// 2. End City Piece Generator -> Exact End Ship (Elytra) Detection
// =============================================================================

#[derive(Clone, Copy)]
struct EndPiece {
    pos: [i32; 3],
    bb0: [i32; 3],
    bb1: [i32; 3],
    rot: i32,
    depth: i32,
}

const END_PIECE_DIMS: [[i32; 3]; 20] = [
    [9, 3, 9],    // 0: BASE_FLOOR
    [11, 1, 11],  // 1: BASE_ROOF
    [4, 5, 1],    // 2: BRIDGE_END
    [4, 6, 7],    // 3: BRIDGE_GENTLE_STAIRS
    [4, 5, 3],    // 4: BRIDGE_PIECE
    [4, 6, 3],    // 5: BRIDGE_STEEP_STAIRS
    [12, 3, 12],  // 6: FAT_TOWER_BASE
    [12, 7, 12],  // 7: FAT_TOWER_MIDDLE
    [16, 5, 16],  // 8: FAT_TOWER_TOP
    [11, 7, 11],  // 9: SECOND_FLOOR_1
    [11, 7, 11],  // 10: SECOND_FLOOR_2
    [13, 1, 13],  // 11: SECOND_ROOF
    [12, 23, 28], // 12: END_SHIP
    [13, 7, 13],  // 13: THIRD_FLOOR_1
    [13, 7, 13],  // 14: THIRD_FLOOR_2
    [15, 1, 15],  // 15: THIRD_ROOF
    [6, 6, 6],    // 16: TOWER_BASE
    [6, 3, 6],    // 17: TOWER_FLOOR
    [6, 3, 6],    // 18: TOWER_PIECE
    [8, 4, 8],    // 19: TOWER_TOP
];

struct EndCityGen {
    pieces: Vec<EndPiece>,
    rng: LegacyRandom,
    has_ship: bool,
    y_carry: i32,
}

impl EndCityGen {
    fn add_piece(
        &mut self,
        prev: Option<EndPiece>,
        rot: i32,
        px: i32,
        py: i32,
        pz: i32,
        typ: usize,
    ) -> EndPiece {
        let [sx, sy, sz] = END_PIECE_DIMS[typ];
        let mut pos = prev.map_or([px, py, pz], |p| p.pos);
        let mut bb0 = pos;
        let mut bb1 = [pos[0], pos[1] + sy, pos[2]];
        match rot & 3 {
            0 => {
                bb1[0] += sx;
                bb1[2] += sz;
            }
            1 => {
                bb0[0] -= sz;
                bb1[2] += sx;
            }
            2 => {
                bb0[0] -= sx;
                bb0[2] -= sz;
            }
            _ => {
                bb1[0] += sz;
                bb0[2] -= sx;
            }
        }
        if let Some(pr) = prev {
            let (dx, dz) = match pr.rot & 3 {
                0 => (px, pz),
                1 => (-pz, px),
                2 => (-px, -pz),
                _ => (pz, -px),
            };
            pos[0] += dx;
            pos[1] += py;
            pos[2] += dz;
            bb0[0] += dx;
            bb0[1] += py;
            bb0[2] += dz;
            bb1[0] += dx;
            bb1[1] += py;
            bb1[2] += dz;
        }
        let piece = EndPiece {
            pos,
            bb0,
            bb1,
            rot: rot & 3,
            depth: 0,
        };
        self.pieces.push(piece);
        piece
    }

    fn gen_recursively(
        &mut self,
        kind: u8, // 0=tower, 1=bridge, 2=house_tower, 3=fat_tower
        current: EndPiece,
        depth: i32,
    ) -> bool {
        if depth > 8 {
            return false;
        }
        let start_len = self.pieces.len();
        let ok = match kind {
            0 => self.gen_tower(current, depth),
            1 => self.gen_bridge(current, depth),
            2 => self.gen_house_tower(current, depth),
            _ => self.gen_fat_tower(current, depth),
        };
        if !ok {
            self.pieces.truncate(start_len);
            return false;
        }
        let gen_depth = self.rng.next_i32();
        let end_len = self.pieces.len();
        for i in start_len..end_len {
            self.pieces[i].depth = gen_depth;
            let p = self.pieces[i];
            for j in 0..start_len {
                let q = self.pieces[j];
                if q.bb1[0] >= p.bb0[0]
                    && q.bb0[0] <= p.bb1[0]
                    && q.bb1[2] >= p.bb0[2]
                    && q.bb0[2] <= p.bb1[2]
                    && q.bb1[1] >= p.bb0[1]
                    && q.bb0[1] <= p.bb1[1]
                {
                    if current.depth != q.depth {
                        self.pieces.truncate(start_len);
                        return false;
                    }
                    break;
                }
            }
        }
        true
    }

    fn gen_tower(&mut self, current: EndPiece, depth: i32) -> bool {
        let rot = current.rot;
        let x = 3 + self.rng.next_int_bound(2);
        let z = 3 + self.rng.next_int_bound(2);
        let mut base = self.add_piece(Some(current), rot, x, -3, z, 16);
        base = self.add_piece(Some(base), rot, 0, 7, 0, 18);
        let mut has_floor = self.rng.next_int_bound(3) == 0;
        let floor_cnt = 1 + self.rng.next_int_bound(3);
        for i in 0..floor_cnt {
            base = self.add_piece(Some(base), rot, 0, 4, 0, 18);
            if i < floor_cnt - 1 && self.rng.next_bits(1) != 0 {
                has_floor = true;
            }
        }
        if has_floor {
            const BINFO: [[i32; 4]; 4] =
                [[0, 1, -1, 0], [1, 6, -1, 1], [3, 0, -1, 5], [2, 5, -1, 6]];
            for row in BINFO {
                if self.rng.next_bits(1) == 0 {
                    continue;
                }
                let brot = (rot + row[0]) & 3;
                let bridge = self.add_piece(Some(base), brot, row[1], row[2], row[3], 2);
                self.gen_recursively(1, bridge, depth + 1);
            }
        } else if depth != 7 {
            return self.gen_recursively(3, base, depth + 1);
        }
        self.add_piece(Some(base), rot, -1, 4, -1, 19);
        true
    }

    fn gen_bridge(&mut self, current: EndPiece, depth: i32) -> bool {
        let rot = current.rot;
        let floor_cnt = 1 + self.rng.next_int_bound(4);
        let mut base = self.add_piece(Some(current), rot, 0, 0, -4, 4);
        if let Some(last) = self.pieces.last_mut() {
            last.depth = -1;
        }
        base.depth = -1;
        let mut y = 0;
        for _ in 0..floor_cnt {
            if self.rng.next_bits(1) != 0 {
                base = self.add_piece(Some(base), rot, 0, y, -4, 4);
                y = 0;
                continue;
            }
            if self.rng.next_bits(1) != 0 {
                base = self.add_piece(Some(base), rot, 0, y, -4, 5);
            } else {
                base = self.add_piece(Some(base), rot, 0, y, -8, 3);
            }
            y = 4;
        }
        if !self.has_ship && self.rng.next_int_bound((10 - depth).max(1)) == 0 {
            let x = -8 + self.rng.next_int_bound(8);
            let z = -70 + self.rng.next_int_bound(10);
            base = self.add_piece(Some(base), rot, x, y, z, 12);
            self.has_ship = true;
        } else {
            self.y_carry = y + 1;
            if !self.gen_recursively(2, base, depth + 1) {
                return false;
            }
        }
        let _ = self.add_piece(Some(base), (rot + 2) & 3, 4, y, 0, 2);
        if let Some(last) = self.pieces.last_mut() {
            last.depth = -1;
        }
        true
    }

    fn gen_house_tower(&mut self, current: EndPiece, depth: i32) -> bool {
        if depth > 8 {
            return false;
        }
        let rot = current.rot;
        let y = self.y_carry;
        let mut base = self.add_piece(Some(current), rot, -3, y, -11, 0);
        let size = self.rng.next_int_bound(3);
        if size == 0 {
            self.add_piece(Some(base), rot, -1, 4, -1, 1);
            return true;
        }
        base = self.add_piece(Some(base), rot, -1, 0, -1, 10);
        if size == 1 {
            base = self.add_piece(Some(base), rot, -1, 8, -1, 11);
        } else {
            base = self.add_piece(Some(base), rot, -1, 4, -1, 14);
            base = self.add_piece(Some(base), rot, -1, 8, -1, 15);
        }
        self.gen_recursively(0, base, depth + 1);
        true
    }

    fn gen_fat_tower(&mut self, current: EndPiece, depth: i32) -> bool {
        let rot = current.rot;
        let mut base = self.add_piece(Some(current), rot, -3, 4, -3, 6);
        base = self.add_piece(Some(base), rot, 0, 4, 0, 7);
        const BINFO: [[i32; 4]; 4] = [[0, 4, -1, 0], [1, 12, -1, 4], [3, 0, -1, 8], [2, 8, -1, 12]];
        for _ in 0..2 {
            if self.rng.next_int_bound(3) == 0 {
                break;
            }
            base = self.add_piece(Some(base), rot, 0, 8, 0, 7);
            for row in BINFO {
                if self.rng.next_bits(1) == 0 {
                    continue;
                }
                let brot = (rot + row[0]) & 3;
                let bridge = self.add_piece(Some(base), brot, row[1], row[2], row[3], 2);
                self.gen_recursively(1, bridge, depth + 1);
            }
        }
        self.add_piece(Some(base), rot, -2, 8, -2, 8);
        true
    }
}

/// Simulates full End City piece generation (`cubiomes` `getEndCityPieces`) and returns `true`
/// if and only if this End City spawns an **End Ship** (containing an Elytra).
pub fn end_city_has_ship(seed: i64, chunk_x: i32, chunk_z: i32) -> bool {
    let mut rng = LegacyRandom::from_large_feature_seed(seed, chunk_x, chunk_z);
    let rot = rng.next_int_bound(4);
    let mut ctx = EndCityGen {
        pieces: Vec::with_capacity(64),
        rng,
        has_ship: false,
        y_carry: 0,
    };
    let bx = chunk_x * 16 + 8;
    let bz = chunk_z * 16 + 8;
    let mut base = ctx.add_piece(None, rot, bx, 0, bz, 0);
    base = ctx.add_piece(Some(base), rot, -1, 0, -1, 9);
    base = ctx.add_piece(Some(base), rot, -1, 4, -1, 13);
    base = ctx.add_piece(Some(base), rot, -1, 8, -1, 15);
    ctx.gen_recursively(0, base, 1);
    ctx.has_ship
}

// =============================================================================
// 3. Jigsaw & Feature Variants (`cubiomes` `getVariant` + `isViableStructurePos`)
// =============================================================================

#[inline]
fn rotate_jigsaw_box(rot: i32, sx: i32, sz: i32) -> (i32, i32, i32, i32) {
    match rot & 3 {
        0 => (0, 0, sx, sz),
        1 => (1 - sz, 0, sz, sx),
        2 => (1 - sx, 1 - sz, sx, sz),
        _ => (0, 1 - sx, sz, sx),
    }
}

#[inline]
fn jigsaw_center_quart(
    chunk_x: i32,
    chunk_z: i32,
    ox: i32,
    oz: i32,
    sx: i32,
    sz: i32,
) -> (i32, i32) {
    let qx = (((i64::from(chunk_x) * 32 + 2 * i64::from(ox) + i64::from(sx) - 1) / 2) >> 2) as i32;
    let qz = (((i64::from(chunk_z) * 32 + 2 * i64::from(oz) + i64::from(sz) - 1) / 2) >> 2) as i32;
    (qx, qz)
}

/// Exact `cubiomes` `getVariant(Ancient_City)` + `isViableStructurePos(Ancient_City)`:
/// evaluates `deep_dark` at `y = -27` (`qy = -7`) at the rotated `city_center` / `city_anchor` center!
pub fn is_viable_ancient_city(
    biome_gen: &WorldBiomeGenerator,
    seed: i64,
    chunk_x: i32,
    chunk_z: i32,
) -> bool {
    let bx = chunk_x * 16;
    let bz = chunk_z * 16;
    let mut rng = LegacyRandom::from_large_feature_seed(seed, chunk_x, chunk_z);
    let rot = rng.next_int_bound(4);
    let _start = 1 + rng.next_int_bound(3);
    let sx = 18;
    let sz = 41;
    let x_gt0 = i32::from(bx > 0);
    let z_gt0 = i32::from(bz > 0);
    let x_lt0 = i32::from(bx < 0);
    let z_lt0 = i32::from(bz < 0);

    let (x0, z0, rsx, rsz) = match rot {
        0 => (-x_gt0, -z_gt0, sx, sz),
        1 => (x_lt0 - sz, -z_gt0, sz, sx),
        2 => (x_lt0 - sx, z_lt0 - sz, sx, sz),
        _ => (-x_gt0, z_lt0 - sx, sz, sx),
    };
    let ax = 13;
    let az = 20;
    let (ox, oz) = match rot {
        0 => (x0 - ax, z0 - az),
        1 => (x0 + az, z0 - ax),
        2 => (x0 + ax, z0 + az),
        _ => (x0 - az, z0 + ax),
    };
    let (qx, qz) = jigsaw_center_quart(chunk_x, chunk_z, ox, oz, rsx, rsz);
    let qy = (-27_i32) >> 2; // -7
    biome_name(biome_gen.sample_overworld_quart_3d(qx, qy, qz).biome_id) == "deep_dark"
}

/// Exact `cubiomes` 1.18+ `Village` check across all 5 biome pools, returning `Some(is_abandoned_zombie)`
/// if viable, or `None` if no village pool matches the rotated `meeting_point` biome sample.
///
/// Deduplicates both `from_large_feature_seed` and repeated `(qx, qz)` biome lookups across the 5
/// pools (~4.7x fewer climate R-tree lookups while producing bit-identical results).
pub fn viable_village_variant(
    biome_gen: &WorldBiomeGenerator,
    seed: i64,
    chunk_x: i32,
    chunk_z: i32,
) -> Option<bool> {
    let mut base_rng = LegacyRandom::from_large_feature_seed(seed, chunk_x, chunk_z);
    let rot = base_rng.next_int_bound(4);
    let mut sampled_quarts: [(i32, i32, u16); 5] = [(0, 0, 0); 5];
    let mut sampled_len = 0usize;

    // 0=plains (+meadow), 1=desert, 2=savanna, 3=taiga, 4=snowy_plains
    for vtype in 0..5 {
        let mut rng = base_rng.clone();
        let (sx, sz, abandoned) = match vtype {
            0 => {
                let t = rng.next_int_bound(204);
                if t < 50 {
                    (9, 9, false)
                } else if t < 100 {
                    (10, 10, false)
                } else if t < 150 {
                    (8, 15, false)
                } else if t < 200 {
                    (11, 11, false)
                } else if t == 200 {
                    (9, 9, true)
                } else if t == 201 {
                    (10, 10, true)
                } else if t == 202 {
                    (8, 15, true)
                } else {
                    (11, 11, true)
                }
            }
            1 => {
                let t = rng.next_int_bound(250);
                if t < 98 {
                    (17, 9, false)
                } else if t < 196 {
                    (12, 12, false)
                } else if t < 245 {
                    (15, 15, false)
                } else if t < 247 {
                    (17, 9, true)
                } else if t < 249 {
                    (12, 12, true)
                } else {
                    (15, 15, true)
                }
            }
            2 => {
                let t = rng.next_int_bound(459);
                if t < 100 {
                    (14, 12, false)
                } else if t < 150 {
                    (11, 11, false)
                } else if t < 300 {
                    (9, 11, false)
                } else if t < 450 {
                    (9, 9, false)
                } else if t < 452 {
                    (14, 12, true)
                } else if t == 452 {
                    (11, 11, true)
                } else if t < 456 {
                    (9, 11, true)
                } else {
                    (9, 9, true)
                }
            }
            3 => {
                let t = rng.next_int_bound(100);
                if t < 49 {
                    (22, 18, false)
                } else if t < 98 {
                    (9, 9, false)
                } else if t == 98 {
                    (22, 18, true)
                } else {
                    (9, 9, true)
                }
            }
            _ => {
                let t = rng.next_int_bound(306);
                if t < 100 {
                    (12, 8, false)
                } else if t < 150 {
                    (11, 9, false)
                } else if t < 300 {
                    (7, 7, false)
                } else if t < 302 {
                    (12, 8, true)
                } else if t == 302 {
                    (11, 9, true)
                } else {
                    (7, 7, true)
                }
            }
        };
        let (ox, oz, rsx, rsz) = rotate_jigsaw_box(rot, sx, sz);
        let (qx, qz) = jigsaw_center_quart(chunk_x, chunk_z, ox, oz, rsx, rsz);

        let mut cached_id = None;
        for &(sqx, sqz, bid) in &sampled_quarts[..sampled_len] {
            if sqx == qx && sqz == qz {
                cached_id = Some(bid);
                break;
            }
        }
        let biome_id = if let Some(bid) = cached_id {
            bid
        } else {
            let bid = biome_gen
                .sample_quart(map_core::Dimension::Overworld, qx, qz)
                .biome_id;
            sampled_quarts[sampled_len] = (qx, qz, bid);
            sampled_len += 1;
            bid
        };

        let bname = biome_name(biome_id);
        let matched = match vtype {
            0 => matches!(bname, "plains" | "meadow"),
            1 => bname == "desert",
            2 => bname == "savanna",
            3 => bname == "taiga",
            _ => bname == "snowy_plains",
        };
        if matched {
            return Some(abandoned);
        }
    }
    None
}

/// Exact `cubiomes` 1.18+ `Outpost` rotated biome sample quart coordinates.
pub fn outpost_sample_quart(seed: i64, chunk_x: i32, chunk_z: i32) -> (i32, i32) {
    let mut rng = LegacyRandom::from_large_feature_seed(seed, chunk_x, chunk_z);
    let (dx, dz) = match rng.next_int_bound(4) {
        0 => (15, 15),
        1 => (-15, 15),
        2 => (-15, -15),
        _ => (15, -15),
    };
    let qx = (((i64::from(chunk_x) * 32 + dx) / 2) >> 2) as i32;
    let qz = (((i64::from(chunk_z) * 32 + dz) / 2) >> 2) as i32;
    (qx, qz)
}

/// Exact `cubiomes` 1.18+ `Bastion` rotated biome sample quart + `is_treasure_bastion` flag.
pub fn bastion_sample_quart(seed: i64, chunk_x: i32, chunk_z: i32) -> ((i32, i32), bool) {
    let mut rng = LegacyRandom::from_large_feature_seed(seed, chunk_x, chunk_z);
    let rot = rng.next_int_bound(4);
    let start = rng.next_int_bound(4);
    let (sx, sz) = match start {
        0 => (46, 46), // units
        1 => (30, 48), // hoglin_stable
        2 => (38, 38), // treasure
        _ => (16, 32), // bridge
    };
    let (ox, oz, rsx, rsz) = rotate_jigsaw_box(rot, sx, sz);
    (
        jigsaw_center_quart(chunk_x, chunk_z, ox, oz, rsx, rsz),
        start == 2,
    )
}

/// Exact `cubiomes` `Trial_Chambers` rotated 3D biome check (`y in -40..=-20`, `!= deep_dark`).
/// Returns `Some(start_y)` if viable.
pub fn viable_trial_chambers(
    biome_gen: &WorldBiomeGenerator,
    seed: i64,
    chunk_x: i32,
    chunk_z: i32,
) -> Option<i16> {
    let mut rng = LegacyRandom::from_large_feature_seed(seed, chunk_x, chunk_z);
    let y = rng.next_int_bound(21) - 40;
    let rot = rng.next_int_bound(4);
    let _start = rng.next_int_bound(2);
    let (ox, oz, rsx, rsz) = rotate_jigsaw_box(rot, 19, 19);
    let (qx, qz) = jigsaw_center_quart(chunk_x, chunk_z, ox, oz, rsx, rsz);
    let bname = biome_name(biome_gen.sample_overworld_quart_3d(qx, y >> 2, qz).biome_id);
    if bname == "deep_dark" {
        None
    } else {
        Some(y as i16)
    }
}

/// Returns `true` if the Igloo at `(chunk_x, chunk_z)` has a secret basement (`50%` chance).
#[inline]
pub fn igloo_has_basement(seed: i64, chunk_x: i32, chunk_z: i32) -> bool {
    let mut rng = LegacyRandom::from_large_feature_seed(seed, chunk_x, chunk_z);
    let _rot = rng.next_int_bound(4);
    rng.next_double() < 0.5
}

/// Computes `VARIANT_PORTAL_GIANT` and `VARIANT_PORTAL_UNDERGROUND` for a Ruined Portal.
pub fn ruined_portal_variant_flags(seed: i64, chunk_x: i32, chunk_z: i32, bname: &str) -> u8 {
    let mut rng = LegacyRandom::from_large_feature_seed(seed, chunk_x, chunk_z);
    let mut flags = 0u8;
    let is_jungle = matches!(bname, "jungle" | "sparse_jungle" | "bamboo_jungle");
    let is_special = matches!(
        bname,
        "desert"
            | "swamp"
            | "mangrove_swamp"
            | "ocean"
            | "deep_ocean"
            | "cold_ocean"
            | "deep_cold_ocean"
            | "lukewarm_ocean"
            | "deep_lukewarm_ocean"
            | "warm_ocean"
            | "frozen_ocean"
            | "deep_frozen_ocean"
            | "nether_wastes"
            | "soul_sand_valley"
            | "crimson_forest"
            | "warped_forest"
            | "basalt_deltas"
    );
    if is_jungle {
        let _airpocket = rng.next_float() < 0.5;
    } else if !is_special {
        // plains or mountain portal category
        let underground = rng.next_float() < 0.5;
        if underground {
            flags |= VARIANT_PORTAL_UNDERGROUND;
        } else {
            let _airpocket = rng.next_float() < 0.5;
        }
    }
    if rng.next_float() < 0.05 {
        flags |= VARIANT_PORTAL_GIANT;
    }
    flags
}

/// Exact `cubiomes` `isViableStructureTerrain` for `DesertPyramid` (21×21), `JungleTemple` (12×15),
/// and `WoodlandMansion` (rotated 5×5 from `cx*16+7, cz*16+7`), verifying all 4 corners have
/// `depth_at_y64 >= 0.48` (`overworld_offset >= -0.02`, i.e. above sea level).
pub fn is_viable_structure_terrain(
    biome_gen: &WorldBiomeGenerator,
    kind_id: u8, // 2=DesertPyramid, 3=JungleTemple, 6=WoodlandMansion
    seed: i64,
    chunk_x: i32,
    chunk_z: i32,
) -> bool {
    let (x0, z0, sx, sz) = match kind_id {
        2 => (chunk_x * 16, chunk_z * 16, 21, 21),
        3 => (chunk_x * 16, chunk_z * 16, 12, 15),
        6 => {
            let mut rng = LegacyRandom::from_large_feature_seed(seed, chunk_x, chunk_z);
            let rot = rng.next_int_bound(4);
            let mut sx = 5;
            let mut sz = 5;
            if rot == 0 {
                sx = -5;
            } else if rot == 1 {
                sx = -5;
                sz = -5;
            } else if rot == 2 {
                sz = -5;
            }
            (chunk_x * 16 + 7, chunk_z * 16 + 7, sx, sz)
        }
        _ => return true,
    };

    for (bx, bz) in [(x0, z0), (x0 + sx, z0 + sz), (x0, z0 + sz), (x0 + sx, z0)] {
        let (cont, eros, ridge) = biome_gen.overworld_terrain_noises(bx, bz);
        let depth_y64 = 0.5 + overworld_offset(SplineInput::new(cont, eros, ridge));
        if depth_y64 < 0.48 {
            return false;
        }
    }
    true
}

/// Exact `cubiomes` 1.18+ `OceanMonument` check: `deep_ocean` at ocean floor `y = 36` (`qy = 9`)
/// at `(cx*16+8, cz*16+8)`, plus `areBiomesViable` radius 29 (`ocean | river`) at `y = 34` (`qy = 8`).
pub fn is_viable_monument(biome_gen: &WorldBiomeGenerator, chunk_x: i32, chunk_z: i32) -> bool {
    let bx = chunk_x * 16 + 8;
    let bz = chunk_z * 16 + 8;
    let center_36 = biome_name(
        biome_gen
            .sample_overworld_quart_3d(bx >> 2, 36 >> 2, bz >> 2)
            .biome_id,
    );
    if !matches!(
        center_36,
        "deep_ocean" | "deep_cold_ocean" | "deep_lukewarm_ocean" | "deep_frozen_ocean"
    ) {
        return false;
    }

    let x1 = (bx - 29) >> 2;
    let x2 = (bx + 29) >> 2;
    let z1 = (bz - 29) >> 2;
    let z2 = (bz + 29) >> 2;
    let qy = (63 - 29) >> 2; // 8

    let is_ocean_or_river = |qx: i32, qz: i32| -> bool {
        let n = biome_name(biome_gen.sample_overworld_quart_3d(qx, qy, qz).biome_id);
        matches!(
            n,
            "ocean"
                | "deep_ocean"
                | "cold_ocean"
                | "deep_cold_ocean"
                | "lukewarm_ocean"
                | "deep_lukewarm_ocean"
                | "warm_ocean"
                | "frozen_ocean"
                | "deep_frozen_ocean"
                | "river"
                | "frozen_river"
        )
    };

    // Fast 4-corner + 4-edge-midpoint reject before full 15x15 quart scan.
    let xm = (x1 + x2) / 2;
    let zm = (z1 + z2) / 2;
    let fast_probes = [
        (x1, z1),
        (x2, z2),
        (x1, z2),
        (x2, z1),
        (xm, z1),
        (xm, z2),
        (x1, zm),
        (x2, zm),
    ];
    for (qx, qz) in fast_probes {
        if !is_ocean_or_river(qx, qz) {
            return false;
        }
    }
    for qz in z1..=z2 {
        for qx in x1..=x2 {
            if fast_probes.contains(&(qx, qz)) {
                continue;
            }
            if !is_ocean_or_river(qx, qz) {
                return false;
            }
        }
    }
    true
}

// =============================================================================
// 4. Per-Chunk & Decorator Structures (`Treasure`, `Mineshaft`, `Geode`, `Well`, `Gateway`)
// =============================================================================

/// Exact `cubiomes` `Treasure` (`salt = 10387320`, `nextFloat < 0.01`, `cx*16+9, cz*16+9`, `beach`).
pub fn check_buried_treasure(
    biome_gen: &WorldBiomeGenerator,
    seed: i64,
    chunk_x: i32,
    chunk_z: i32,
) -> Option<(i32, i32)> {
    let rseed = i64::from(chunk_x)
        .wrapping_mul(341_873_128_712)
        .wrapping_add(i64::from(chunk_z).wrapping_mul(132_897_987_541))
        .wrapping_add(seed)
        .wrapping_add(10_387_320);
    let mut rng = LegacyRandom::new(rseed);
    if rng.next_float() >= 0.01 {
        return None;
    }
    let bname = biome_name(
        biome_gen
            .sample_quart(
                map_core::Dimension::Overworld,
                chunk_x * 4 + 2,
                chunk_z * 4 + 2,
            )
            .biome_id,
    );
    if matches!(bname, "beach" | "snowy_beach") {
        Some((chunk_x * 16 + 9, chunk_z * 16 + 9))
    } else {
        None
    }
}

/// Exact `cubiomes` `Mineshaft` (`chunkGenerateRnd` `nextDouble < 0.004`), returning `(bx, bz, is_mesa)`.
pub fn check_mineshaft(
    biome_gen: &WorldBiomeGenerator,
    seed: i64,
    chunk_x: i32,
    chunk_z: i32,
) -> Option<(i32, i32, bool)> {
    let mut rng = LegacyRandom::from_large_feature_seed(seed, chunk_x, chunk_z);
    if rng.next_double() >= 0.004 {
        return None;
    }
    let bname = biome_name(
        biome_gen
            .sample_quart(
                map_core::Dimension::Overworld,
                chunk_x * 4 + 2,
                chunk_z * 4 + 2,
            )
            .biome_id,
    );
    let is_mesa = matches!(bname, "badlands" | "wooded_badlands" | "eroded_badlands");
    Some((chunk_x * 16 + 8, chunk_z * 16 + 8, is_mesa))
}

/// Exact `cubiomes` 1.18+ `Geode` (`salt = 20002`, `rarity = 1/24`), returning `(bx, y, bz)`.
pub fn check_amethyst_geode(seed: i64, chunk_x: i32, chunk_z: i32) -> Option<(i32, i16, i32)> {
    let bx0 = chunk_x * 16;
    let bz0 = chunk_z * 16;
    let pop = get_population_seed(seed, bx0, bz0);
    let mut xr = XoroshiroRandom::from_seed(pop.wrapping_add(20_002));
    if xr.next_float() >= (1.0 / 24.0) {
        return None;
    }
    let ox = xr.next_int_j(16);
    let oz = xr.next_int_j(16);
    let y = (xr.next_int_j(89) - 58 + 5) as i16;
    Some((bx0 + ox, y, bz0 + oz))
}

/// Exact `cubiomes` 1.18+ `Desert_Well` (`salt = 40002`, `rarity = 1/1000`, `desert`).
pub fn check_desert_well(
    biome_gen: &WorldBiomeGenerator,
    seed: i64,
    chunk_x: i32,
    chunk_z: i32,
) -> Option<(i32, i32)> {
    let bx0 = chunk_x * 16;
    let bz0 = chunk_z * 16;
    let pop = get_population_seed(seed, bx0, bz0);
    let mut xr = XoroshiroRandom::from_seed(pop.wrapping_add(40_002));
    if xr.next_float() >= 0.001 {
        return None;
    }
    let bx = bx0 + xr.next_int_j(16);
    let bz = bz0 + xr.next_int_j(16);
    let bname = biome_name(
        biome_gen
            .sample_quart(map_core::Dimension::Overworld, bx >> 2, bz >> 2)
            .biome_id,
    );
    if bname == "desert" {
        Some((bx, bz))
    } else {
        None
    }
}

/// Exact `cubiomes` 1.18+ `End_Gateway` (`salt = 40000`, `rarity = 1/700`, `end_highlands`).
pub fn check_end_gateway(
    biome_gen: &WorldBiomeGenerator,
    seed: i64,
    chunk_x: i32,
    chunk_z: i32,
) -> Option<(i32, i32)> {
    let bx0 = chunk_x * 16;
    let bz0 = chunk_z * 16;
    if i64::from(bx0) * i64::from(bx0) + i64::from(bz0) * i64::from(bz0) <= 1_024 * 1_024 {
        return None;
    }
    let pop = get_population_seed(seed, bx0, bz0);
    let mut xr = XoroshiroRandom::from_seed(pop.wrapping_add(40_000));
    if xr.next_float() >= (1.0 / 700.0) {
        return None;
    }
    let bx = bx0 + xr.next_int_j(16);
    let bz = bz0 + xr.next_int_j(16);
    let bname = biome_name(
        biome_gen
            .sample_block(map_core::Dimension::End, bx, bz)
            .biome_id,
    );
    if bname == "end_highlands" {
        Some((bx, bz))
    } else {
        None
    }
}

// =============================================================================
// 5. World Spawn Estimator (`cubiomes` `estimateSpawn` + `getSpawn` for 1.21.2+)
// =============================================================================

fn calc_spawn_fitness(biome_gen: &WorldBiomeGenerator, x: i32, z: i32) -> u128 {
    let np = biome_gen.sample_overworld_climate_np6(x >> 2, z >> 2);
    const SPAWN_RANGES: [[i64; 2]; 7] = [
        [-10_000, 10_000],
        [-10_000, 10_000],
        [-1_100, 10_000],
        [-10_000, 10_000],
        [0, 0],
        [-10_000, -1_600],
        [1_600, 10_000],
    ];
    let dist_1d = |v: i64, range: [i64; 2]| -> u128 {
        let a = v - range[1];
        let b = range[0] - v;
        let q = if a > 0 {
            a
        } else if b > 0 {
            b
        } else {
            0
        };
        (q as u128) * (q as u128)
    };
    let mut ds: u128 = 0;
    for i in 0..5 {
        ds += dist_1d(np[i], SPAWN_RANGES[i]);
    }
    let ds1 = ds + dist_1d(np[5], SPAWN_RANGES[5]);
    let ds2 = ds + dist_1d(np[5], SPAWN_RANGES[6]);
    let best_ds = ds1.min(ds2);
    let r2 = (i64::from(x) * i64::from(x) + i64::from(z) * i64::from(z)) as u128;
    // MC 1.21.2+ / 26.4.1 spawn fitness formula from `cubiomes/finders.c:966`:
    best_ds * (2048_u128 * 2048_u128) + r2
}

fn find_fittest_ring(
    biome_gen: &WorldBiomeGenerator,
    pos: &mut (i32, i32),
    fitness: &mut u128,
    max_rad: f64,
    step: f64,
) {
    let origin = *pos;
    let mut rad = step;
    while rad <= max_rad {
        let mut ang = 0.0_f64;
        let ang_step = step / rad;
        while ang <= std::f64::consts::TAU {
            let x = origin.0 + (ang.sin() * rad) as i32;
            let z = origin.1 + (ang.cos() * rad) as i32;
            let fit = calc_spawn_fitness(biome_gen, x, z);
            if fit < *fitness {
                *pos = (x, z);
                *fitness = fit;
            }
            ang += ang_step;
        }
        rad += step;
    }
}

/// Estimates the exact world spawn coordinates `(block_x, block_z)` from the Overworld seed,
/// porting `cubiomes` `estimateSpawn` + `getSpawn` (`11×11` chunk dry-land refinement).
pub fn estimate_world_spawn(biome_gen: &WorldBiomeGenerator) -> (i32, i32) {
    let mut spawn = (0i32, 0i32);
    let mut fitness = calc_spawn_fitness(biome_gen, 0, 0);
    find_fittest_ring(biome_gen, &mut spawn, &mut fitness, 2048.0, 512.0);
    find_fittest_ring(biome_gen, &mut spawn, &mut fitness, 512.0, 32.0);
    spawn.0 = (spawn.0 & !15) + 8;
    spawn.1 = (spawn.1 & !15) + 8;

    // 11x11 chunk spiral dry-land / frozen-ocean snap (`cubiomes` `getSpawn` 1.18+)
    let (mut j, mut k, mut u, mut v) = (0i32, 0i32, 0i32, -1i32);
    for _ in 0..121 {
        if (-5..=5).contains(&j) && (-5..=5).contains(&k) {
            let cx0 = (spawn.0 & !15) + j * 16;
            let cz0 = (spawn.1 & !15) + k * 16;
            for ii in 0..4 {
                for jj in 0..4 {
                    let x = cx0 + ii * 4;
                    let z = cz0 + jj * 4;
                    let y = biome_gen.overworld_surface_y(x, z);
                    let bname = biome_name(
                        biome_gen
                            .sample_block(map_core::Dimension::Overworld, x, z)
                            .biome_id,
                    );
                    if y >= 56
                        || matches!(bname, "frozen_ocean" | "deep_frozen_ocean" | "frozen_river")
                    {
                        return (x, z);
                    }
                }
            }
        }
        if j == k || (j < 0 && j == -k) || (j > 0 && j == 1 - k) {
            let tmp = u;
            u = -v;
            v = tmp;
        }
        j += u;
        k += v;
    }
    spawn
}
