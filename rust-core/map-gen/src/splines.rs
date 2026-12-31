//! Clean-room Rust implementation of Minecraft 26.4.1 Overworld terrain cubic Hermite splines
//! (`offset`, `factor`), 3D climate `depth(x, y, z)`, and `preliminary_surface_level(x, z)`.
//!
//! Spline control points are extracted directly from `minecraft-26.4.1.jar`
//! (`data/minecraft/worldgen/density_function/overworld/{offset,factor,depth,preliminary_surface_level}.json`).

#![allow(
    clippy::excessive_precision,
    clippy::unreadable_literal,
    clippy::too_many_lines
)]

/// Input coordinate axis for an Overworld terrain spline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplineCoord {
    /// Overworld continentalness noise.
    Continents,
    /// Overworld erosion noise.
    Erosion,
    /// Overworld ridge (weirdness) noise.
    Ridges,
    /// Folded ridge (peaks & valleys): `-3.0 * (||w| - 2/3| - 1/3)`.
    RidgesFolded,
}

/// Control point in a piecewise cubic Hermite spline.
#[derive(Debug, Clone, Copy)]
pub struct SplinePoint {
    /// Input coordinate value.
    pub location: f32,
    /// Nested spline or constant value at `location`.
    pub value: Spline,
    /// First derivative `dy/dx` at `location`.
    pub derivative: f32,
}

/// Piecewise cubic Hermite spline (matching Minecraft `CubicSpline`).
#[derive(Debug, Clone, Copy)]
pub enum Spline {
    /// Constant leaf value.
    Const(f32),
    /// Piecewise cubic Hermite spline along `coord`.
    Cubic {
        /// Coordinate selector.
        coord: SplineCoord,
        /// Sorted control points (at least 1).
        points: &'static [SplinePoint],
    },
}

/// Input climate tuple `(continents, erosion, ridges, ridges_folded)` for spline evaluation.
#[derive(Debug, Clone, Copy)]
pub struct SplineInput {
    /// Continentalness noise value.
    pub continents: f32,
    /// Erosion noise value.
    pub erosion: f32,
    /// Ridge (weirdness) noise value.
    pub ridges: f32,
    /// Folded ridge (peaks & valleys) value.
    pub ridges_folded: f32,
}

impl SplineInput {
    /// Constructs a [`SplineInput`] and computes `ridges_folded` using exact MC 26.4.1 `f64` formula.
    #[inline]
    #[allow(clippy::cast_possible_truncation)]
    pub fn new(continents: f32, erosion: f32, ridges: f32) -> Self {
        // Exact `ridges_folded.json`: -3.0 * (abs(abs(ridges) - 0.6666667) - 0.33333334)
        let r = f64::from(ridges);
        let ridges_folded =
            (-3.0_f64 * ((r.abs() - 0.666_666_7_f64).abs() - 0.333_333_34_f64)) as f32;
        Self {
            continents,
            erosion,
            ridges,
            ridges_folded,
        }
    }

    #[inline]
    fn get(self, coord: SplineCoord) -> f32 {
        match coord {
            SplineCoord::Continents => self.continents,
            SplineCoord::Erosion => self.erosion,
            SplineCoord::Ridges => self.ridges,
            SplineCoord::RidgesFolded => self.ridges_folded,
        }
    }
}

impl Spline {
    /// Evaluates the cubic Hermite spline at `input`, with linear derivative extrapolation
    /// outside `[points[0].location, points[last].location]` (exact vanilla `Multipoint.apply`).
    pub fn eval(&self, input: SplineInput) -> f32 {
        match *self {
            Self::Const(v) => v,
            Self::Cubic { coord, points } => {
                let x = input.get(coord);
                let last = points.len() - 1;
                if x < points[0].location {
                    let p0 = &points[0];
                    return p0.value.eval(input) + p0.derivative * (x - p0.location);
                }
                if x >= points[last].location {
                    let pn = &points[last];
                    return pn.value.eval(input) + pn.derivative * (x - pn.location);
                }
                let mut lo = 0usize;
                let mut hi = last;
                while lo + 1 < hi {
                    let mid = usize::midpoint(lo, hi);
                    if points[mid].location <= x {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                let p0 = &points[lo];
                let p1 = &points[lo + 1];
                let dx = p1.location - p0.location;
                let t = (x - p0.location) / dx;
                let v0 = p0.value.eval(input);
                let v1 = p1.value.eval(input);
                let dv = v1 - v0;
                let a = p0.derivative * dx - dv;
                let b = -p1.derivative * dx + dv;
                let lerped = v0 + t * dv;
                lerped + t * (1.0 - t) * (a + t * (b - a))
            }
        }
    }
}

/// Evaluates `minecraft:overworld/offset` (with `blend_alpha = 1.0`, exact `f64` addition).
#[inline]
pub fn overworld_offset(input: SplineInput) -> f64 {
    -0.50375_f64 + f64::from(OFFSET_SPLINE.eval(input))
}

/// Evaluates `minecraft:overworld/factor` (with `blend_alpha = 1.0`).
#[inline]
pub fn overworld_factor(input: SplineInput) -> f32 {
    FACTOR_SPLINE.eval(input)
}

/// Exact `y_clamped_gradient(y, from_y, to_y, from_val, to_val)`.
#[inline]
fn y_gradient(y: f64, from_y: f64, to_y: f64, from_val: f64, to_val: f64) -> f64 {
    if y <= from_y {
        from_val
    } else if y >= to_y {
        to_val
    } else {
        from_val + ((y - from_y) / (to_y - from_y)) * (to_val - from_val)
    }
}

/// Evaluates exact `minecraft:overworld/depth` at world height `y` (in blocks).
#[inline]
#[allow(clippy::cast_possible_truncation)]
pub fn overworld_depth(input: SplineInput, y: i32) -> f32 {
    let grad = y_gradient(f64::from(y), -64.0, 320.0, 1.5, -1.5);
    (grad + overworld_offset(input)) as f32
}

/// Fast `O(1)` continuous (sub-block) Overworld surface elevation in blocks derived directly from
/// the analytical zero-crossing of the vanilla `preliminary_surface_level` density equation:
/// `128.0 * (1.0 + offset - 0.2734375 / factor)`.
///
/// Unlike [`preliminary_surface_level`] (which steps in 8-block increments for structure checks),
/// this continuous height avoids 8-block terrace banding in top-down terrain shading & bathymetry.
#[inline]
#[allow(clippy::cast_possible_truncation)]
pub fn continuous_surface_height(input: SplineInput) -> f32 {
    let offset = overworld_offset(input);
    let factor = f64::from(overworld_factor(input)).max(0.05);
    let y = ((0.273_437_5 / factor) - offset) * -128.0 + 128.0;
    y.clamp(-60.0, 316.0) as f32
}

/// Evaluates exact `minecraft:overworld/preliminary_surface_level` (in blocks) for `(c, e, w)`.
#[allow(clippy::cast_possible_truncation)]
pub fn preliminary_surface_level(input: SplineInput) -> i32 {
    let offset = overworld_offset(input);
    let factor = f64::from(overworld_factor(input));

    let raw_upper = ((0.273_437_5 / factor) - offset) * -128.0 + 128.0;
    let upper = (raw_upper.clamp(-40.0, 320.0).floor() as i32).div_euclid(8) * 8;

    let mut y = upper;
    while y >= -64 {
        let yf = f64::from(y);
        let depth = y_gradient(yf, -64.0, 320.0, 1.5, -1.5) + offset;
        let scaled = depth * factor;
        let qn = if scaled > 0.0 { scaled } else { scaled * 0.25 };
        let core = (qn * 4.0 - 0.703_125).clamp(-64.0, 64.0);

        let alpha_top = y_gradient(yf, 240.0, 256.0, 1.0, 0.0);
        let top_lerp = -0.078_125 + alpha_top * (core - (-0.078_125));

        let alpha_bot = y_gradient(yf, -64.0, -40.0, 0.0, 1.0);
        let bot_lerp = 0.117_187_5 + alpha_bot * (top_lerp - 0.117_187_5);

        let density = bot_lerp - 0.390_625;
        if density >= 0.0 {
            return y;
        }
        y -= 8;
    }
    -64
}

const OFFSET_SPLINE: Spline = Spline::Cubic {
    coord: SplineCoord::Continents,
    points: &[
        SplinePoint {
            location: -1.1_f32,
            value: Spline::Const(0.044_f32),
            derivative: 0.0_f32,
        },
        SplinePoint {
            location: -1.02_f32,
            value: Spline::Const(-0.2222_f32),
            derivative: 0.0_f32,
        },
        SplinePoint {
            location: -0.51_f32,
            value: Spline::Const(-0.2222_f32),
            derivative: 0.0_f32,
        },
        SplinePoint {
            location: -0.44_f32,
            value: Spline::Const(-0.12_f32),
            derivative: 0.0_f32,
        },
        SplinePoint {
            location: -0.18_f32,
            value: Spline::Const(-0.12_f32),
            derivative: 0.0_f32,
        },
        SplinePoint {
            location: -0.16_f32,
            value: Spline::Cubic {
                coord: SplineCoord::Erosion,
                points: &[
                    SplinePoint {
                        location: -0.85_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.08880186_f32),
                                    derivative: 0.38940096_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.69000006_f32),
                                    derivative: 0.38940096_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.7_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.115760356_f32),
                                    derivative: 0.37788022_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.6400001_f32),
                                    derivative: 0.37788022_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.4_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.2222_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.75_f32,
                                    value: Spline::Const(-0.2222_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.65_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.5954547_f32,
                                    value: Spline::Const(2.9802322e-08_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.6054547_f32,
                                    value: Spline::Const(2.9802322e-08_f32),
                                    derivative: 0.2534563_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.100000024_f32),
                                    derivative: 0.2534563_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.35_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.3_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.05_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.05_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.05_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.060000002_f32),
                                    derivative: 0.007000001_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.1_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.15_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.05_f32),
                                    derivative: 0.1_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.060000002_f32),
                                    derivative: 0.007000001_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.2_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.15_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.7_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.02_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(-0.03_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(-0.03_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.06_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                ],
            },
            derivative: 0.0_f32,
        },
        SplinePoint {
            location: -0.15_f32,
            value: Spline::Cubic {
                coord: SplineCoord::Erosion,
                points: &[
                    SplinePoint {
                        location: -0.85_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.08880186_f32),
                                    derivative: 0.38940096_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.69000006_f32),
                                    derivative: 0.38940096_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.7_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.115760356_f32),
                                    derivative: 0.37788022_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.6400001_f32),
                                    derivative: 0.37788022_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.4_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.2222_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.75_f32,
                                    value: Spline::Const(-0.2222_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.65_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.5954547_f32,
                                    value: Spline::Const(2.9802322e-08_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.6054547_f32,
                                    value: Spline::Const(2.9802322e-08_f32),
                                    derivative: 0.2534563_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.100000024_f32),
                                    derivative: 0.2534563_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.35_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.3_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.05_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.05_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.05_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.060000002_f32),
                                    derivative: 0.007000001_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.1_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.15_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.05_f32),
                                    derivative: 0.1_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.060000002_f32),
                                    derivative: 0.007000001_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.2_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.15_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.7_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.02_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(-0.03_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(-0.03_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.06_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                ],
            },
            derivative: 0.0_f32,
        },
        SplinePoint {
            location: -0.1_f32,
            value: Spline::Cubic {
                coord: SplineCoord::Erosion,
                points: &[
                    SplinePoint {
                        location: -0.85_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.08880186_f32),
                                    derivative: 0.38940096_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.69000006_f32),
                                    derivative: 0.38940096_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.7_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.115760356_f32),
                                    derivative: 0.37788022_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.6400001_f32),
                                    derivative: 0.37788022_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.4_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.2222_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.75_f32,
                                    value: Spline::Const(-0.2222_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.65_f32,
                                    value: Spline::Const(0.0_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.5954547_f32,
                                    value: Spline::Const(2.9802322e-08_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.6054547_f32,
                                    value: Spline::Const(2.9802322e-08_f32),
                                    derivative: 0.2534563_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.100000024_f32),
                                    derivative: 0.2534563_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.35_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.25_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.05_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.05_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.05_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.060000002_f32),
                                    derivative: 0.007000001_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.1_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.1_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.001_f32),
                                    derivative: 0.01_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.003_f32),
                                    derivative: 0.01_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.05_f32),
                                    derivative: 0.094000004_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.060000002_f32),
                                    derivative: 0.007000001_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.2_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.1_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.01_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.01_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.03_f32),
                                    derivative: 0.04_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.1_f32),
                                    derivative: 0.049_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.7_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.02_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(-0.03_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(-0.03_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.03_f32),
                                    derivative: 0.12_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.1_f32),
                                    derivative: 0.049_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                ],
            },
            derivative: 0.0_f32,
        },
        SplinePoint {
            location: 0.25_f32,
            value: Spline::Cubic {
                coord: SplineCoord::Erosion,
                points: &[
                    SplinePoint {
                        location: -0.85_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(0.20235021_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.7161751_f32),
                                    derivative: 0.5138249_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(1.23_f32),
                                    derivative: 0.5138249_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.7_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(0.2_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.44682026_f32),
                                    derivative: 0.43317974_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.88_f32),
                                    derivative: 0.43317974_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.4_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(0.2_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.30829495_f32),
                                    derivative: 0.3917051_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.70000005_f32),
                                    derivative: 0.3917051_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.35_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.25_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.35_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.35_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.35_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.42000002_f32),
                                    derivative: 0.049000014_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.1_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.1_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.0069999998_f32),
                                    derivative: 0.07_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.021_f32),
                                    derivative: 0.07_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.35_f32),
                                    derivative: 0.658_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.42000002_f32),
                                    derivative: 0.049000014_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.2_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.1_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.01_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.01_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.03_f32),
                                    derivative: 0.04_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.1_f32),
                                    derivative: 0.049_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.4_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.1_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.01_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.01_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.03_f32),
                                    derivative: 0.04_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.1_f32),
                                    derivative: 0.049_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.45_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.1_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Cubic {
                                        coord: SplineCoord::RidgesFolded,
                                        points: &[
                                            SplinePoint {
                                                location: -1.0_f32,
                                                value: Spline::Const(-0.1_f32),
                                                derivative: 0.5_f32,
                                            },
                                            SplinePoint {
                                                location: -0.4_f32,
                                                value: Spline::Const(0.01_f32),
                                                derivative: 0.0_f32,
                                            },
                                            SplinePoint {
                                                location: 0.0_f32,
                                                value: Spline::Const(0.01_f32),
                                                derivative: 0.0_f32,
                                            },
                                            SplinePoint {
                                                location: 0.4_f32,
                                                value: Spline::Const(0.03_f32),
                                                derivative: 0.04_f32,
                                            },
                                            SplinePoint {
                                                location: 1.0_f32,
                                                value: Spline::Const(0.1_f32),
                                                derivative: 0.049_f32,
                                            },
                                        ],
                                    },
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.17_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.55_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.1_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Cubic {
                                        coord: SplineCoord::RidgesFolded,
                                        points: &[
                                            SplinePoint {
                                                location: -1.0_f32,
                                                value: Spline::Const(-0.1_f32),
                                                derivative: 0.5_f32,
                                            },
                                            SplinePoint {
                                                location: -0.4_f32,
                                                value: Spline::Const(0.01_f32),
                                                derivative: 0.0_f32,
                                            },
                                            SplinePoint {
                                                location: 0.0_f32,
                                                value: Spline::Const(0.01_f32),
                                                derivative: 0.0_f32,
                                            },
                                            SplinePoint {
                                                location: 0.4_f32,
                                                value: Spline::Const(0.03_f32),
                                                derivative: 0.04_f32,
                                            },
                                            SplinePoint {
                                                location: 1.0_f32,
                                                value: Spline::Const(0.1_f32),
                                                derivative: 0.049_f32,
                                            },
                                        ],
                                    },
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.17_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.58_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.1_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.01_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.01_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.03_f32),
                                    derivative: 0.04_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.1_f32),
                                    derivative: 0.049_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.7_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.02_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(-0.03_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(-0.03_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.03_f32),
                                    derivative: 0.12_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.1_f32),
                                    derivative: 0.049_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                ],
            },
            derivative: 0.0_f32,
        },
        SplinePoint {
            location: 1.0_f32,
            value: Spline::Cubic {
                coord: SplineCoord::Erosion,
                points: &[
                    SplinePoint {
                        location: -0.85_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(0.34792626_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.9239631_f32),
                                    derivative: 0.5760369_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(1.5_f32),
                                    derivative: 0.5760369_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.7_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(0.2_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.5391705_f32),
                                    derivative: 0.4608295_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(1.0_f32),
                                    derivative: 0.4608295_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.4_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(0.2_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.5391705_f32),
                                    derivative: 0.4608295_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(1.0_f32),
                                    derivative: 0.4608295_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.35_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.2_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.5_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.5_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.5_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.6_f32),
                                    derivative: 0.070000015_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.1_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.05_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.01_f32),
                                    derivative: 0.099999994_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.03_f32),
                                    derivative: 0.099999994_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.5_f32),
                                    derivative: 0.94_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.6_f32),
                                    derivative: 0.070000015_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.2_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.05_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.01_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.01_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.03_f32),
                                    derivative: 0.04_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.1_f32),
                                    derivative: 0.049_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.4_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.05_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.01_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.01_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.03_f32),
                                    derivative: 0.04_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.1_f32),
                                    derivative: 0.049_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.45_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.05_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Cubic {
                                        coord: SplineCoord::RidgesFolded,
                                        points: &[
                                            SplinePoint {
                                                location: -1.0_f32,
                                                value: Spline::Const(-0.05_f32),
                                                derivative: 0.5_f32,
                                            },
                                            SplinePoint {
                                                location: -0.4_f32,
                                                value: Spline::Const(0.01_f32),
                                                derivative: 0.0_f32,
                                            },
                                            SplinePoint {
                                                location: 0.0_f32,
                                                value: Spline::Const(0.01_f32),
                                                derivative: 0.0_f32,
                                            },
                                            SplinePoint {
                                                location: 0.4_f32,
                                                value: Spline::Const(0.03_f32),
                                                derivative: 0.04_f32,
                                            },
                                            SplinePoint {
                                                location: 1.0_f32,
                                                value: Spline::Const(0.1_f32),
                                                derivative: 0.049_f32,
                                            },
                                        ],
                                    },
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.17_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.55_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.05_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Cubic {
                                        coord: SplineCoord::RidgesFolded,
                                        points: &[
                                            SplinePoint {
                                                location: -1.0_f32,
                                                value: Spline::Const(-0.05_f32),
                                                derivative: 0.5_f32,
                                            },
                                            SplinePoint {
                                                location: -0.4_f32,
                                                value: Spline::Const(0.01_f32),
                                                derivative: 0.0_f32,
                                            },
                                            SplinePoint {
                                                location: 0.0_f32,
                                                value: Spline::Const(0.01_f32),
                                                derivative: 0.0_f32,
                                            },
                                            SplinePoint {
                                                location: 0.4_f32,
                                                value: Spline::Const(0.03_f32),
                                                derivative: 0.04_f32,
                                            },
                                            SplinePoint {
                                                location: 1.0_f32,
                                                value: Spline::Const(0.1_f32),
                                                derivative: 0.049_f32,
                                            },
                                        ],
                                    },
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.17_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.58_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.05_f32),
                                    derivative: 0.5_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.01_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.01_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.03_f32),
                                    derivative: 0.04_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.1_f32),
                                    derivative: 0.049_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.7_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -1.0_f32,
                                    value: Spline::Const(-0.02_f32),
                                    derivative: 0.015_f32,
                                },
                                SplinePoint {
                                    location: -0.4_f32,
                                    value: Spline::Const(0.01_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.0_f32,
                                    value: Spline::Const(0.01_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.4_f32,
                                    value: Spline::Const(0.03_f32),
                                    derivative: 0.04_f32,
                                },
                                SplinePoint {
                                    location: 1.0_f32,
                                    value: Spline::Const(0.1_f32),
                                    derivative: 0.049_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                ],
            },
            derivative: 0.0_f32,
        },
    ],
};

const FACTOR_SPLINE: Spline = Spline::Cubic {
    coord: SplineCoord::Continents,
    points: &[
        SplinePoint {
            location: -0.19_f32,
            value: Spline::Const(3.95_f32),
            derivative: 0.0_f32,
        },
        SplinePoint {
            location: -0.15_f32,
            value: Spline::Cubic {
                coord: SplineCoord::Erosion,
                points: &[
                    SplinePoint {
                        location: -0.6_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.2_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.2_f32,
                                    value: Spline::Const(6.25_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.5_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.05_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.05_f32,
                                    value: Spline::Const(2.67_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.35_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.2_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.2_f32,
                                    value: Spline::Const(6.25_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.25_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.2_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.2_f32,
                                    value: Spline::Const(6.25_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.1_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.05_f32,
                                    value: Spline::Const(2.67_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.05_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.03_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.2_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.2_f32,
                                    value: Spline::Const(6.25_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.35_f32,
                        value: Spline::Const(6.25_f32),
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.45_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -0.9_f32,
                                    value: Spline::Const(6.25_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.69_f32,
                                    value: Spline::Cubic {
                                        coord: SplineCoord::Ridges,
                                        points: &[
                                            SplinePoint {
                                                location: 0.0_f32,
                                                value: Spline::Const(6.25_f32),
                                                derivative: 0.0_f32,
                                            },
                                            SplinePoint {
                                                location: 0.1_f32,
                                                value: Spline::Const(0.625_f32),
                                                derivative: 0.0_f32,
                                            },
                                        ],
                                    },
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.55_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -0.9_f32,
                                    value: Spline::Const(6.25_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.69_f32,
                                    value: Spline::Cubic {
                                        coord: SplineCoord::Ridges,
                                        points: &[
                                            SplinePoint {
                                                location: 0.0_f32,
                                                value: Spline::Const(6.25_f32),
                                                derivative: 0.0_f32,
                                            },
                                            SplinePoint {
                                                location: 0.1_f32,
                                                value: Spline::Const(0.625_f32),
                                                derivative: 0.0_f32,
                                            },
                                        ],
                                    },
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.62_f32,
                        value: Spline::Const(6.25_f32),
                        derivative: 0.0_f32,
                    },
                ],
            },
            derivative: 0.0_f32,
        },
        SplinePoint {
            location: -0.1_f32,
            value: Spline::Cubic {
                coord: SplineCoord::Erosion,
                points: &[
                    SplinePoint {
                        location: -0.6_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.2_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.2_f32,
                                    value: Spline::Const(5.47_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.5_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.05_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.05_f32,
                                    value: Spline::Const(2.67_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.35_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.2_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.2_f32,
                                    value: Spline::Const(5.47_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.25_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.2_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.2_f32,
                                    value: Spline::Const(5.47_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.1_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.05_f32,
                                    value: Spline::Const(2.67_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.05_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.03_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.2_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.2_f32,
                                    value: Spline::Const(5.47_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.35_f32,
                        value: Spline::Const(5.47_f32),
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.45_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -0.9_f32,
                                    value: Spline::Const(5.47_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.69_f32,
                                    value: Spline::Cubic {
                                        coord: SplineCoord::Ridges,
                                        points: &[
                                            SplinePoint {
                                                location: 0.0_f32,
                                                value: Spline::Const(5.47_f32),
                                                derivative: 0.0_f32,
                                            },
                                            SplinePoint {
                                                location: 0.1_f32,
                                                value: Spline::Const(0.625_f32),
                                                derivative: 0.0_f32,
                                            },
                                        ],
                                    },
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.55_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -0.9_f32,
                                    value: Spline::Const(5.47_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.69_f32,
                                    value: Spline::Cubic {
                                        coord: SplineCoord::Ridges,
                                        points: &[
                                            SplinePoint {
                                                location: 0.0_f32,
                                                value: Spline::Const(5.47_f32),
                                                derivative: 0.0_f32,
                                            },
                                            SplinePoint {
                                                location: 0.1_f32,
                                                value: Spline::Const(0.625_f32),
                                                derivative: 0.0_f32,
                                            },
                                        ],
                                    },
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.62_f32,
                        value: Spline::Const(5.47_f32),
                        derivative: 0.0_f32,
                    },
                ],
            },
            derivative: 0.0_f32,
        },
        SplinePoint {
            location: 0.03_f32,
            value: Spline::Cubic {
                coord: SplineCoord::Erosion,
                points: &[
                    SplinePoint {
                        location: -0.6_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.2_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.2_f32,
                                    value: Spline::Const(5.08_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.5_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.05_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.05_f32,
                                    value: Spline::Const(2.67_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.35_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.2_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.2_f32,
                                    value: Spline::Const(5.08_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.25_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.2_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.2_f32,
                                    value: Spline::Const(5.08_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.1_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.05_f32,
                                    value: Spline::Const(2.67_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.05_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.03_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.2_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.2_f32,
                                    value: Spline::Const(5.08_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.35_f32,
                        value: Spline::Const(5.08_f32),
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.45_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -0.9_f32,
                                    value: Spline::Const(5.08_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.69_f32,
                                    value: Spline::Cubic {
                                        coord: SplineCoord::Ridges,
                                        points: &[
                                            SplinePoint {
                                                location: 0.0_f32,
                                                value: Spline::Const(5.08_f32),
                                                derivative: 0.0_f32,
                                            },
                                            SplinePoint {
                                                location: 0.1_f32,
                                                value: Spline::Const(0.625_f32),
                                                derivative: 0.0_f32,
                                            },
                                        ],
                                    },
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.55_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -0.9_f32,
                                    value: Spline::Const(5.08_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.69_f32,
                                    value: Spline::Cubic {
                                        coord: SplineCoord::Ridges,
                                        points: &[
                                            SplinePoint {
                                                location: 0.0_f32,
                                                value: Spline::Const(5.08_f32),
                                                derivative: 0.0_f32,
                                            },
                                            SplinePoint {
                                                location: 0.1_f32,
                                                value: Spline::Const(0.625_f32),
                                                derivative: 0.0_f32,
                                            },
                                        ],
                                    },
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.62_f32,
                        value: Spline::Const(5.08_f32),
                        derivative: 0.0_f32,
                    },
                ],
            },
            derivative: 0.0_f32,
        },
        SplinePoint {
            location: 0.06_f32,
            value: Spline::Cubic {
                coord: SplineCoord::Erosion,
                points: &[
                    SplinePoint {
                        location: -0.6_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.2_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.2_f32,
                                    value: Spline::Const(4.69_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.5_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.05_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.05_f32,
                                    value: Spline::Const(2.67_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.35_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.2_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.2_f32,
                                    value: Spline::Const(4.69_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.25_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.2_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.2_f32,
                                    value: Spline::Const(4.69_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: -0.1_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.05_f32,
                                    value: Spline::Const(2.67_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.05_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.03_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::Ridges,
                            points: &[
                                SplinePoint {
                                    location: -0.2_f32,
                                    value: Spline::Const(6.3_f32),
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.2_f32,
                                    value: Spline::Const(4.69_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.05_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: 0.45_f32,
                                    value: Spline::Cubic {
                                        coord: SplineCoord::Ridges,
                                        points: &[
                                            SplinePoint {
                                                location: -0.2_f32,
                                                value: Spline::Const(6.3_f32),
                                                derivative: 0.0_f32,
                                            },
                                            SplinePoint {
                                                location: 0.2_f32,
                                                value: Spline::Const(4.69_f32),
                                                derivative: 0.0_f32,
                                            },
                                        ],
                                    },
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.7_f32,
                                    value: Spline::Const(1.56_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.4_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: 0.45_f32,
                                    value: Spline::Cubic {
                                        coord: SplineCoord::Ridges,
                                        points: &[
                                            SplinePoint {
                                                location: -0.2_f32,
                                                value: Spline::Const(6.3_f32),
                                                derivative: 0.0_f32,
                                            },
                                            SplinePoint {
                                                location: 0.2_f32,
                                                value: Spline::Const(4.69_f32),
                                                derivative: 0.0_f32,
                                            },
                                        ],
                                    },
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: 0.7_f32,
                                    value: Spline::Const(1.56_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.45_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -0.7_f32,
                                    value: Spline::Cubic {
                                        coord: SplineCoord::Ridges,
                                        points: &[
                                            SplinePoint {
                                                location: -0.2_f32,
                                                value: Spline::Const(6.3_f32),
                                                derivative: 0.0_f32,
                                            },
                                            SplinePoint {
                                                location: 0.2_f32,
                                                value: Spline::Const(4.69_f32),
                                                derivative: 0.0_f32,
                                            },
                                        ],
                                    },
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.15_f32,
                                    value: Spline::Const(1.37_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.55_f32,
                        value: Spline::Cubic {
                            coord: SplineCoord::RidgesFolded,
                            points: &[
                                SplinePoint {
                                    location: -0.7_f32,
                                    value: Spline::Cubic {
                                        coord: SplineCoord::Ridges,
                                        points: &[
                                            SplinePoint {
                                                location: -0.2_f32,
                                                value: Spline::Const(6.3_f32),
                                                derivative: 0.0_f32,
                                            },
                                            SplinePoint {
                                                location: 0.2_f32,
                                                value: Spline::Const(4.69_f32),
                                                derivative: 0.0_f32,
                                            },
                                        ],
                                    },
                                    derivative: 0.0_f32,
                                },
                                SplinePoint {
                                    location: -0.15_f32,
                                    value: Spline::Const(1.37_f32),
                                    derivative: 0.0_f32,
                                },
                            ],
                        },
                        derivative: 0.0_f32,
                    },
                    SplinePoint {
                        location: 0.58_f32,
                        value: Spline::Const(4.69_f32),
                        derivative: 0.0_f32,
                    },
                ],
            },
            derivative: 0.0_f32,
        },
    ],
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splines_produce_finite_reasonable_surface_levels() {
        let ocean_in = SplineInput::new(-0.7, 0.0, 0.0);
        let ocean_y = preliminary_surface_level(ocean_in);
        assert!(
            ocean_y < 60,
            "expected deep ocean below sea level, got {ocean_y}"
        );

        let plains_in = SplineInput::new(0.2, 0.3, 0.4);
        let plains_y = preliminary_surface_level(plains_in);
        assert!(
            (52..=112).contains(&plains_y),
            "expected plains preliminary surface near sea level, got {plains_y}"
        );

        let peak_in = SplineInput::new(0.5, -0.8, 0.7);
        let peak_y = preliminary_surface_level(peak_in);
        assert!(
            peak_y > plains_y,
            "expected mountains ({peak_y}) above plains ({plains_y})"
        );

        let d_deep = overworld_depth(peak_in, -51);
        assert!(d_deep > 1.1, "expected deep_dark depth > 1.1, got {d_deep}");
    }
}
