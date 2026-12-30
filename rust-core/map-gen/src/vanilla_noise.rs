//! Exact Minecraft 26.4.1 `PerlinNoise`, `NormalNoise` (`NoiseStack`), and `SimplexNoise`
//! implementations matching the JVM bytecode bit-for-bit.

use crate::rng::McRandom;

const GRADIENT: [[f32; 3]; 16] = [
    [1.0, 1.0, 0.0],
    [-1.0, 1.0, 0.0],
    [1.0, -1.0, 0.0],
    [-1.0, -1.0, 0.0],
    [1.0, 0.0, 1.0],
    [-1.0, 0.0, 1.0],
    [1.0, 0.0, -1.0],
    [-1.0, 0.0, -1.0],
    [0.0, 1.0, 1.0],
    [0.0, -1.0, 1.0],
    [0.0, 1.0, -1.0],
    [0.0, -1.0, -1.0],
    [1.0, 1.0, 0.0],
    [0.0, -1.0, 1.0],
    [-1.0, 1.0, 0.0],
    [0.0, -1.0, -1.0],
];

const ROUND_OFF: f64 = 33_554_432.0; // 2^25
const HALF_ROUND_OFF: f64 = ROUND_OFF * 0.5;
const INPUT_FACTOR: f64 = 1.018_126_888_217_522_7;
const PERLIN_STD_DEV: f64 = 0.270_224_783_124_521_1;
const TARGET_DEVIATION: f64 = 1.0 / 3.0;

/// Exact `GradientNoise.wrap(double)`.
#[inline]
fn wrap(v: f64) -> f64 {
    if (-HALF_ROUND_OFF..HALF_ROUND_OFF).contains(&v) {
        v
    } else {
        v - (v / ROUND_OFF + 0.5).floor() * ROUND_OFF
    }
}

#[inline]
fn smoothstep(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
fn lerp(t: f32, a: f32, b: f32) -> f32 {
    a + t * (b - a)
}

#[inline]
fn grad_dot(hash: u8, x: f32, y: f32, z: f32) -> f32 {
    let g = GRADIENT[(hash & 15) as usize];
    g[0] * x + g[1] * y + g[2] * z
}

/// Exact `net.minecraft.world.level.levelgen.synth.PerlinNoise`.
#[derive(Debug, Clone)]
pub struct PerlinNoise {
    perms: [u8; 256],
    offset_x: f64,
    offset_y: f64,
    offset_z: f64,
}

impl PerlinNoise {
    /// Initializes a single Perlin octave from `rng` (exact `GradientNoise(rng, 256.0)`).
    pub fn new(rng: &mut impl McRandom) -> Self {
        let offset_x = rng.next_double() * 256.0;
        let offset_y = rng.next_double() * 256.0;
        let offset_z = rng.next_double() * 256.0;

        let mut perms = [0u8; 256];
        for (i, slot) in perms.iter_mut().enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            {
                *slot = i as u8;
            }
        }
        for i in 0..256 {
            #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
            let j = rng.next_int_bound(256 - i as i32);
            #[allow(clippy::cast_sign_loss)]
            let swap_idx = i + j as usize;
            perms.swap(i, swap_idx);
        }

        Self {
            perms,
            offset_x,
            offset_y,
            offset_z,
        }
    }

    #[inline]
    fn p(&self, idx: i32) -> i32 {
        #[allow(clippy::cast_sign_loss)]
        {
            i32::from(self.perms[(idx & 0xFF) as usize])
        }
    }

    /// Evaluates 3D Perlin noise (`PerlinNoise.get(double, double, double)`).
    #[inline]
    #[allow(clippy::many_single_char_names, clippy::cast_possible_truncation)]
    pub fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        let dx = wrap(x) + self.offset_x;
        let dy = wrap(y) + self.offset_y;
        let dz = wrap(z) + self.offset_z;

        let ix = dx.floor() as i32;
        let iy = dy.floor() as i32;
        let iz = dz.floor() as i32;

        let fx = (dx - f64::from(ix)) as f32;
        let fy = (dy - f64::from(iy)) as f32;
        let fz = (dz - f64::from(iz)) as f32;

        let a = self.p(ix) + iy;
        let aa = self.p(a) + iz;
        let ab = self.p(a + 1) + iz;
        let b = self.p(ix + 1) + iy;
        let ba = self.p(b) + iz;
        let bb = self.p(b + 1) + iz;

        #[allow(clippy::cast_sign_loss)]
        let g000 = grad_dot(self.p(aa) as u8, fx, fy, fz);
        #[allow(clippy::cast_sign_loss)]
        let g100 = grad_dot(self.p(ba) as u8, fx - 1.0, fy, fz);
        #[allow(clippy::cast_sign_loss)]
        let g010 = grad_dot(self.p(ab) as u8, fx, fy - 1.0, fz);
        #[allow(clippy::cast_sign_loss)]
        let g110 = grad_dot(self.p(bb) as u8, fx - 1.0, fy - 1.0, fz);
        #[allow(clippy::cast_sign_loss)]
        let g001 = grad_dot(self.p(aa + 1) as u8, fx, fy, fz - 1.0);
        #[allow(clippy::cast_sign_loss)]
        let g101 = grad_dot(self.p(ba + 1) as u8, fx - 1.0, fy, fz - 1.0);
        #[allow(clippy::cast_sign_loss)]
        let g011 = grad_dot(self.p(ab + 1) as u8, fx, fy - 1.0, fz - 1.0);
        #[allow(clippy::cast_sign_loss)]
        let g111 = grad_dot(self.p(bb + 1) as u8, fx - 1.0, fy - 1.0, fz - 1.0);

        let u = smoothstep(fx);
        let v = smoothstep(fy);
        let w = smoothstep(fz);

        let x00 = lerp(u, g000, g100);
        let x10 = lerp(u, g010, g110);
        let x01 = lerp(u, g001, g101);
        let x11 = lerp(u, g011, g111);

        let y0 = lerp(v, x00, x10);
        let y1 = lerp(v, x01, x11);

        lerp(w, y0, y1)
    }

    /// Full `f64` 3D Perlin noise evaluation with optional vertical clamping (`yamp`, `ymin`),
    /// matching `ImprovedNoise.noise(x, y, z, yScale, yMax)` and `cubiomes` `samplePerlin`.
    #[inline]
    #[allow(clippy::many_single_char_names, clippy::cast_possible_truncation)]
    pub fn get_f64_clamped(&self, x: f64, y: f64, z: f64, yamp: f64, ymin: f64) -> f64 {
        let dx = wrap(x) + self.offset_x;
        let dy = wrap(y) + self.offset_y;
        let dz = wrap(z) + self.offset_z;

        let ix = dx.floor() as i32;
        let iy = dy.floor() as i32;
        let iz = dz.floor() as i32;

        let fx = dx - f64::from(ix);
        let mut fy = dy - f64::from(iy);
        let fz = dz - f64::from(iz);

        let u = fx * fx * fx * (fx * (fx * 6.0 - 15.0) + 10.0);
        let v = fy * fy * fy * (fy * (fy * 6.0 - 15.0) + 10.0);
        let w = fz * fz * fz * (fz * (fz * 6.0 - 15.0) + 10.0);

        if yamp != 0.0 {
            let yclamp = ymin.min(fy);
            fy -= (yclamp / yamp).floor() * yamp;
        }

        let a = self.p(ix) + iy;
        let aa = self.p(a) + iz;
        let ab = self.p(a + 1) + iz;
        let b = self.p(ix + 1) + iy;
        let ba = self.p(b) + iz;
        let bb = self.p(b + 1) + iz;

        let grad64 = |hash: i32, gx: f64, gy: f64, gz: f64| -> f64 {
            #[allow(clippy::cast_sign_loss)]
            let g = GRADIENT[(hash as usize) & 15];
            f64::from(g[0]) * gx + f64::from(g[1]) * gy + f64::from(g[2]) * gz
        };

        let g000 = grad64(self.p(aa), fx, fy, fz);
        let g100 = grad64(self.p(ba), fx - 1.0, fy, fz);
        let g010 = grad64(self.p(ab), fx, fy - 1.0, fz);
        let g110 = grad64(self.p(bb), fx - 1.0, fy - 1.0, fz);
        let g001 = grad64(self.p(aa + 1), fx, fy, fz - 1.0);
        let g101 = grad64(self.p(ba + 1), fx - 1.0, fy, fz - 1.0);
        let g011 = grad64(self.p(ab + 1), fx, fy - 1.0, fz - 1.0);
        let g111 = grad64(self.p(bb + 1), fx - 1.0, fy - 1.0, fz - 1.0);

        let x00 = g000 + u * (g100 - g000);
        let x10 = g010 + u * (g110 - g010);
        let x01 = g001 + u * (g101 - g001);
        let x11 = g011 + u * (g111 - g011);

        let y0 = x00 + v * (x10 - x00);
        let y1 = x01 + v * (x11 - x01);

        y0 + w * (y1 - y0)
    }
}

/// Static JSON parameters for Minecraft 26.4.1 `NormalNoise`.
#[derive(Debug, Clone, Copy)]
pub struct NormalNoiseSpec {
    /// `base_octave` from `worldgen/noise/*.json`.
    pub base_octave: i32,
    /// `base_amplitude` from `worldgen/noise/*.json`.
    pub base_amplitude: f64,
    /// `octave_count` from `worldgen/noise/*.json`.
    pub octave_count: usize,
    /// `amplitude_modifiers` from `worldgen/noise/*.json` (empty means all `1.0`).
    pub amplitude_modifiers: &'static [f64],
}

#[derive(Debug, Clone)]
struct NoiseLayer {
    perlin: PerlinNoise,
    scale: f64,
    amplitude: f32,
}

/// Exact Minecraft 26.4.1 `NormalNoise` instantiated as a flat `NoiseStack`.
#[derive(Debug, Clone)]
pub struct NormalNoise {
    layers: Vec<NoiseLayer>,
}

impl NormalNoise {
    /// Instantiates a `NormalNoise` from `spec` and `rng` matching `NormalNoise.create(rng)`.
    pub fn create(spec: &NormalNoiseSpec, rng: &mut impl McRandom) -> Self {
        let mut freq = 2.0_f64.powi(spec.base_octave);
        #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
        let n = spec.octave_count as i32;
        let mut base_amp =
            spec.base_amplitude * (0.5_f64.powi(-(n - 1)) / (0.5_f64.powi(-n) - 1.0));

        let mut octaves: Vec<(i32, f64, f64)> = Vec::with_capacity(spec.octave_count);
        for i in 0..spec.octave_count {
            let modifier = if spec.amplitude_modifiers.is_empty() {
                1.0
            } else {
                spec.amplitude_modifiers[i]
            };
            let amp = base_amp * modifier;
            if amp != 0.0 {
                #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
                octaves.push((spec.base_octave + i as i32, freq, amp));
            }
            freq *= 2.0;
            base_amp *= 0.5;
        }

        // Exact `computeNormalizationFactor(sumAbsAmps, octaves)` (NormalNoise.Normalization.ENABLED)
        let mut sum_abs_amps = 0.0_f64;
        let mut sum_sq = 0.0_f64;
        for &(_, _, amp) in &octaves {
            let abs_a = amp.abs();
            sum_abs_amps += abs_a;
            let d = PERLIN_STD_DEV * abs_a;
            sum_sq += d * d;
        }
        let est_dev = sum_sq.sqrt();
        let norm_factor = if est_dev == 0.0 {
            0.0
        } else {
            (sum_abs_amps * TARGET_DEVIATION) / (est_dev * 2.0_f64.sqrt())
        };

        let first_factory = rng.fork_positional();
        let second_factory = rng.fork_positional();
        let mut layers = Vec::with_capacity(octaves.len() * 2);

        for &(octave_idx, octave_freq, octave_amp) in &octaves {
            let seed_name = format!("octave_{octave_idx}");
            let mut r1 = first_factory.from_hash_of(&seed_name);
            let mut r2 = second_factory.from_hash_of(&seed_name);
            let p1 = PerlinNoise::new(&mut r1);
            let p2 = PerlinNoise::new(&mut r2);
            #[allow(clippy::cast_possible_truncation)]
            let final_amp = (norm_factor * octave_amp) as f32;

            layers.push(NoiseLayer {
                perlin: p1,
                scale: octave_freq,
                amplitude: final_amp,
            });
            layers.push(NoiseLayer {
                perlin: p2,
                scale: octave_freq * INPUT_FACTOR,
                amplitude: final_amp,
            });
        }

        Self { layers }
    }

    /// Instantiates a legacy Nether biome noise (`NormalNoise.createForLegacyNetherBiome`).
    pub fn create_legacy_nether(spec: &NormalNoiseSpec, rng: &mut impl McRandom) -> Self {
        let mut freq = 2.0_f64.powi(spec.base_octave);
        #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
        let n = spec.octave_count as i32;
        let mut base_amp =
            spec.base_amplitude * (0.5_f64.powi(-(n - 1)) / (0.5_f64.powi(-n) - 1.0));

        let mut octaves: Vec<(f64, f64)> = Vec::with_capacity(spec.octave_count);
        let mut sum_abs_amps = 0.0_f64;
        let mut sum_sq = 0.0_f64;
        for i in 0..spec.octave_count {
            let modifier = if spec.amplitude_modifiers.is_empty() {
                1.0
            } else {
                spec.amplitude_modifiers[i]
            };
            let amp = base_amp * modifier;
            if amp != 0.0 {
                let abs_a = amp.abs();
                sum_abs_amps += abs_a;
                let d = PERLIN_STD_DEV * abs_a;
                sum_sq += d * d;
                octaves.push((freq, amp));
            }
            freq *= 2.0;
            base_amp *= 0.5;
        }
        let est_dev = sum_sq.sqrt();
        let norm_factor = if est_dev == 0.0 {
            0.0
        } else {
            (sum_abs_amps * TARGET_DEVIATION) / (est_dev * 2.0_f64.sqrt())
        };

        let mut layers = Vec::with_capacity(spec.octave_count * 2);
        for stack_idx in 0..2 {
            let factor = if stack_idx == 0 { 1.0 } else { INPUT_FACTOR };
            let zero_idx = usize::try_from(-spec.base_octave).unwrap_or(0);
            let mut oct_perlins: Vec<Option<PerlinNoise>> = vec![None; spec.octave_count];
            let p0 = PerlinNoise::new(rng);
            if zero_idx < spec.octave_count {
                oct_perlins[zero_idx] = Some(p0);
            }
            for idx in (0..zero_idx).rev() {
                if idx < spec.octave_count {
                    let modifier = if spec.amplitude_modifiers.is_empty() {
                        1.0
                    } else {
                        spec.amplitude_modifiers[idx]
                    };
                    if modifier == 0.0 {
                        rng.consume_count(262);
                    } else {
                        oct_perlins[idx] = Some(PerlinNoise::new(rng));
                    }
                } else {
                    rng.consume_count(262);
                }
            }

            let mut oct_freq = 2.0_f64.powi(spec.base_octave);
            let mut oct_amp = 0.5_f64.powi(-(n - 1)) / (0.5_f64.powi(-n) - 1.0);
            let scale_amp = norm_factor * spec.base_amplitude;
            for (i, maybe_p) in oct_perlins.into_iter().enumerate() {
                let modifier = if spec.amplitude_modifiers.is_empty() {
                    1.0
                } else {
                    spec.amplitude_modifiers[i]
                };
                if let Some(perlin) = maybe_p {
                    #[allow(clippy::cast_possible_truncation)]
                    let final_amp = (scale_amp * oct_amp * modifier) as f32;
                    layers.push(NoiseLayer {
                        perlin,
                        scale: oct_freq * factor,
                        amplitude: final_amp,
                    });
                }
                oct_freq *= 2.0;
                oct_amp *= 0.5;
            }
        }

        Self { layers }
    }

    /// Evaluates the normal noise stack at `(x, y, z)`.
    #[inline]
    pub fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        let mut acc = 0.0_f32;
        for layer in &self.layers {
            acc += layer
                .perlin
                .get(x * layer.scale, y * layer.scale, z * layer.scale)
                * layer.amplitude;
        }
        acc
    }
}

/// Exact `net.minecraft.world.level.levelgen.synth.SimplexNoise` (used for The End outer islands).
#[derive(Debug, Clone)]
pub struct SimplexNoise {
    perms: [u8; 256],
    offset_x: f64,
    offset_y: f64,
}

impl SimplexNoise {
    /// Creates `SimplexNoise(rng, zero_offset)`.
    pub fn new(rng: &mut impl McRandom, zero_offset: bool) -> Self {
        let mult = if zero_offset { 0.0 } else { 256.0 };
        let offset_x = rng.next_double() * mult;
        let offset_y = rng.next_double() * mult;
        let _offset_z = rng.next_double() * mult;

        let mut perms = [0u8; 256];
        for (i, slot) in perms.iter_mut().enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            {
                *slot = i as u8;
            }
        }
        for i in 0..256 {
            #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
            let j = rng.next_int_bound(256 - i as i32);
            #[allow(clippy::cast_sign_loss)]
            let swap_idx = i + j as usize;
            perms.swap(i, swap_idx);
        }

        Self {
            perms,
            offset_x,
            offset_y,
        }
    }

    #[inline]
    fn p(&self, idx: i32) -> i32 {
        #[allow(clippy::cast_sign_loss)]
        {
            i32::from(self.perms[(idx & 0xFF) as usize])
        }
    }

    /// Evaluates 2D Simplex noise (`SimplexNoise.get(double, double)`).
    #[allow(clippy::many_single_char_names, clippy::cast_possible_truncation)]
    pub fn get_2d(&self, x: f64, y: f64) -> f32 {
        let f2 = 0.5 * (3.0_f64.sqrt() - 1.0);
        let g2 = (3.0 - 3.0_f64.sqrt()) / 6.0;

        let sx = x + self.offset_x;
        let sy = y + self.offset_y;

        let s = (sx + sy) * f2;
        let i = (sx + s).floor() as i32;
        let j = (sy + s).floor() as i32;
        let t = f64::from(i + j) * g2;
        let x0 = sx - (f64::from(i) - t);
        let y0 = sy - (f64::from(j) - t);

        let (i1, j1) = if x0 > y0 { (1, 0) } else { (0, 1) };
        let x1 = x0 - f64::from(i1) + g2;
        let y1 = y0 - f64::from(j1) + g2;
        let x2 = x0 - 1.0 + 2.0 * g2;
        let y2 = y0 - 1.0 + 2.0 * g2;

        let ii = i & 255;
        let jj = j & 255;
        let gi0 = self.p(ii + self.p(jj)) % 12;
        let gi1 = self.p(ii + i1 + self.p(jj + j1)) % 12;
        let gi2 = self.p(ii + 1 + self.p(jj + 1)) % 12;

        let n0 = corner_2d(gi0, x0, y0);
        let n1 = corner_2d(gi1, x1, y1);
        let n2 = corner_2d(gi2, x2, y2);

        (70.0 * (n0 + n1 + n2)) as f32
    }
}

#[inline]
#[allow(clippy::cast_sign_loss)]
fn corner_2d(gi: i32, x: f64, y: f64) -> f64 {
    let t = 0.5 - x * x - y * y;
    if t < 0.0 {
        0.0
    } else {
        let t2 = t * t;
        let g = GRADIENT[(gi & 15) as usize];
        t2 * t2 * (f64::from(g[0]) * x + f64::from(g[1]) * y)
    }
}

/// Exact `EndIslandFunction.getHeightValue(islandNoise, x, z)` (without central island).
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
pub fn end_outer_island_height(noise: &SimplexNoise, x: i32, z: i32) -> f32 {
    let hx = x / 2;
    let hz = z / 2;
    let rx = x % 2;
    let rz = z % 2;
    let mut height = -100.0_f32;

    for dx in -12..=12 {
        for dz in -12..=12 {
            let cx = i64::from(hx + dx);
            let cz = i64::from(hz + dz);
            if cx * cx + cz * cz > 4096 && noise.get_2d(cx as f64, cz as f64) < -0.9 {
                let mult = ((cx as f32).abs() * 3439.0 + (cz as f32).abs() * 147.0) % 13.0 + 9.0;
                let ox = (rx - dx * 2) as f32;
                let oz = (rz - dz * 2) as f32;
                let val = (100.0 - (ox * ox + oz * oz).sqrt() * mult).clamp(-100.0, 80.0);
                height = height.max(val);
            }
        }
    }
    height
}
