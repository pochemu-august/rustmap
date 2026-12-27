//! Fast deterministic 2D value/gradient noise and FBM primitives seeded from [`WorldSeed`].

use crate::seed::{WorldSeed, splitmix64};

/// Smooth quintic fade curve `6t^5 - 15t^4 + 10t^3`.
#[inline]
fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// Deterministic `[-1.0, 1.0]` lattice hash at integer `(ix, iz)` for `salt`.
#[inline]
fn hash_2d(salt: u64, ix: i32, iz: i32) -> f64 {
    #[allow(clippy::cast_sign_loss)]
    let ux = u64::from(ix as u32);
    #[allow(clippy::cast_sign_loss)]
    let uz = u64::from(iz as u32);
    let h = splitmix64(salt ^ ((ux << 32) | uz));
    // Map top 53 bits uniformly into [-1.0, 1.0].
    #[allow(clippy::cast_precision_loss)]
    let unit = (h >> 11) as f64 * (1.0 / ((1u64 << 53) as f64));
    unit * 2.0 - 1.0
}

/// Smooth 2D value noise in `[-1.0, 1.0]`.
#[inline]
pub fn value_noise_2d(salt: u64, x: f64, z: f64) -> f64 {
    let fx = x.floor();
    let fz = z.floor();
    #[allow(clippy::cast_possible_truncation)]
    let ix = fx as i32;
    #[allow(clippy::cast_possible_truncation)]
    let iz = fz as i32;
    let tx = fade(x - fx);
    let tz = fade(z - fz);

    let v00 = hash_2d(salt, ix, iz);
    let v10 = hash_2d(salt, ix.wrapping_add(1), iz);
    let v01 = hash_2d(salt, ix, iz.wrapping_add(1));
    let v11 = hash_2d(salt, ix.wrapping_add(1), iz.wrapping_add(1));

    let nx0 = lerp(v00, v10, tx);
    let nx1 = lerp(v01, v11, tx);
    lerp(nx0, nx1, tz)
}

/// Multi-octave fractal Brownian motion in roughly `[-1.0, 1.0]`.
#[inline]
pub fn fbm_2d(seed: WorldSeed, channel: u64, x: f64, z: f64, octaves: u32) -> f64 {
    #[allow(clippy::cast_sign_loss)]
    let base_salt = splitmix64((seed.0 as u64) ^ splitmix64(channel));
    let mut sum = 0.0;
    let mut amp = 1.0;
    let mut freq = 1.0;
    let mut norm = 0.0;
    for oct in 0..octaves {
        let salt = splitmix64(base_salt.wrapping_add(u64::from(oct).wrapping_mul(0x9E37_79B9)));
        sum += value_noise_2d(salt, x * freq, z * freq) * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2.03;
    }
    if norm > 0.0 { sum / norm } else { 0.0 }
}

/// Ridged multifractal noise in `[0.0, 1.0]` for mountain ridges and river valleys.
#[inline]
pub fn ridged_2d(seed: WorldSeed, channel: u64, x: f64, z: f64, octaves: u32) -> f64 {
    let raw = fbm_2d(seed, channel, x, z, octaves);
    1.0 - raw.abs().min(1.0)
}
