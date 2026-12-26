//! 3D heightfield surface mesher with greedy merging and cross-chunk hidden-face culling.
//!
//! Vertex coordinates are emitted in **chunk-local model space** (`x, z ∈ [0.0, 16.0]`,
//! `y` = world block elevation) so `f32` retains full sub-millimetre precision even near
//! Minecraft's `±30,000,000` world boundary.

use map_core::{NeighborSurfaces, SurfaceChunk};

use crate::buffer::{MeshBuffer, MeshError, Vertex};
use crate::lod::{LodCell, LodGrid, LodLevel};

/// How vertical perimeter faces are handled when the adjacent chunk is not loaded in cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UnloadedBorderPolicy {
    /// Cull faces bordering unloaded chunks so world edges do not render artificial cliff walls.
    #[default]
    Cull,
    /// Emit vertical skirts down to [`LodCell::floor_y`] along unloaded borders.
    SkirtToFloor,
}

/// Configuration for [`build_surface_mesh`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MeshOptions {
    /// Desired level of detail (`Lod0`..=`Lod4`).
    pub lod: LodLevel,
    /// Policy for chunk boundaries whose neighbour is absent.
    pub unloaded_border: UnloadedBorderPolicy,
}

impl MeshOptions {
    /// Options for `lod` with [`UnloadedBorderPolicy::Cull`].
    pub const fn for_lod(lod: LodLevel) -> Self {
        Self {
            lod,
            unloaded_border: UnloadedBorderPolicy::Cull,
        }
    }
}

/// Clears `out` and populates it with the 3D surface mesh of `center`.
///
/// * Top (`+Y`) faces are merged greedily across 2D rectangles sharing `(top_y, rgba)`.
/// * Cardinal vertical side faces (`-Z`, `+Z`, `-X`, `+X`) are emitted **only** where a cell
///   rises strictly above its neighbour (or borders a void column), and merged in 1D runs.
/// * Bottom (`-Y`) faces are always culled.
///
/// # Errors
///
/// Propagates [`MeshError::VertexLimit`] if `out` was configured with a tight vertex cap.
pub fn build_surface_mesh(
    center: &SurfaceChunk,
    neighbors: &NeighborSurfaces<'_>,
    options: MeshOptions,
    out: &mut MeshBuffer,
) -> Result<(), MeshError> {
    out.clear();
    if center.is_empty() {
        return Ok(());
    }

    let grid = LodGrid::downsample(center, options.lod);
    let north = neighbors.north.map(|s| LodGrid::downsample(s, options.lod));
    let south = neighbors.south.map(|s| LodGrid::downsample(s, options.lod));
    let west = neighbors.west.map(|s| LodGrid::downsample(s, options.lod));
    let east = neighbors.east.map(|s| LodGrid::downsample(s, options.lod));

    emit_greedy_top_faces(&grid, out)?;
    emit_north_faces(&grid, north.as_ref(), options.unloaded_border, out)?;
    emit_south_faces(&grid, south.as_ref(), options.unloaded_border, out)?;
    emit_west_faces(&grid, west.as_ref(), options.unloaded_border, out)?;
    emit_east_faces(&grid, east.as_ref(), options.unloaded_border, out)?;
    Ok(())
}

#[allow(clippy::cast_precision_loss)]
fn coord(blocks: usize) -> f32 {
    blocks as f32
}

#[allow(clippy::cast_precision_loss)]
fn elev(y: i32) -> f32 {
    y as f32
}

fn emit_quad(
    out: &mut MeshBuffer,
    positions: [[f32; 3]; 4],
    normal: [f32; 3],
    color: u32,
) -> Result<(), MeshError> {
    let v0 = out.push_vertex(Vertex {
        position: positions[0],
        normal,
        color,
    })?;
    let v1 = out.push_vertex(Vertex {
        position: positions[1],
        normal,
        color,
    })?;
    let v2 = out.push_vertex(Vertex {
        position: positions[2],
        normal,
        color,
    })?;
    let v3 = out.push_vertex(Vertex {
        position: positions[3],
        normal,
        color,
    })?;
    out.push_triangle(v0, v1, v2)?;
    out.push_triangle(v0, v2, v3)?;
    Ok(())
}

fn emit_greedy_top_faces(grid: &LodGrid, out: &mut MeshBuffer) -> Result<(), MeshError> {
    let n = grid.size();
    let step = grid.lod().step();
    let mut visited = vec![false; n * n];

    for gz in 0..n {
        for gx in 0..n {
            if visited[gz * n + gx] {
                continue;
            }
            let seed = grid.cell(gx, gz);
            if seed.is_void() {
                continue;
            }
            let key = (seed.top_y, seed.rgba);

            let mut width = 1;
            for cand_x in (gx + 1)..n {
                if visited[gz * n + cand_x] {
                    break;
                }
                let c = grid.cell(cand_x, gz);
                if (c.top_y, c.rgba) == key {
                    width += 1;
                } else {
                    break;
                }
            }

            let mut height = 1;
            // Note: any rectangle emitted earlier started at `rz <= gz`; if it reached
            // `cand_z > gz` at `cand_x`, convexity guarantees it also covered `(cand_x, gz)`,
            // which the horizontal pass above already excluded via `visited[gz * n + cand_x]`.
            'rows: for cand_z in (gz + 1)..n {
                for cand_x in gx..(gx + width) {
                    let c = grid.cell(cand_x, cand_z);
                    if (c.top_y, c.rgba) != key {
                        break 'rows;
                    }
                }
                height += 1;
            }

            for mark_z in gz..(gz + height) {
                for mark_x in gx..(gx + width) {
                    visited[mark_z * n + mark_x] = true;
                }
            }

            let x0 = coord(gx * step);
            let x1 = coord((gx + width) * step);
            let z0 = coord(gz * step);
            let z1 = coord((gz + height) * step);
            let y = elev(i32::from(seed.top_y) + 1);

            emit_quad(
                out,
                [[x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0]],
                [0.0, 1.0, 0.0],
                seed.rgba,
            )?;
        }
    }
    Ok(())
}

type SideSpan = (i32, i32, u32);

/// Vertical `(y_bottom, y_top, rgba)` span exposed on one side of `cell`, or `None` if occluded.
fn visible_side(
    cell: LodCell,
    adj: Option<LodCell>,
    policy: UnloadedBorderPolicy,
) -> Option<SideSpan> {
    if cell.is_void() {
        return None;
    }
    let y_top = i32::from(cell.top_y) + 1;
    let y_bot = match adj {
        Some(neighbor) if !neighbor.is_void() => {
            if neighbor.top_y >= cell.top_y {
                return None;
            }
            i32::from(neighbor.top_y) + 1
        }
        Some(_void_neighbor) => i32::from(cell.floor_y),
        None => match policy {
            UnloadedBorderPolicy::Cull => return None,
            UnloadedBorderPolicy::SkirtToFloor => i32::from(cell.floor_y),
        },
    };
    Some((y_bot, y_top, cell.rgba))
}

/// Sweeps `0..len` in bounded `O(len)` steps, coalescing consecutive identical `Some(SideSpan)`
/// items into `[start_cell, end_cell)` runs with zero unbounded loops.
fn emit_merged_runs(
    len: usize,
    mut span_at: impl FnMut(usize) -> Option<SideSpan>,
    mut emit_run: impl FnMut(usize, usize, SideSpan) -> Result<(), MeshError>,
) -> Result<(), MeshError> {
    let mut active: Option<(usize, SideSpan)> = None;
    for idx in 0..len {
        let next = span_at(idx);
        match (active, next) {
            (Some((start, cur)), Some(s)) if cur == s => {
                active = Some((start, cur));
            }
            (Some((start, cur)), other) => {
                emit_run(start, idx, cur)?;
                active = other.map(|s| (idx, s));
            }
            (None, Some(s)) => {
                active = Some((idx, s));
            }
            (None, None) => {}
        }
    }
    if let Some((start, cur)) = active {
        emit_run(start, len, cur)?;
    }
    Ok(())
}

fn emit_north_faces(
    grid: &LodGrid,
    north: Option<&LodGrid>,
    policy: UnloadedBorderPolicy,
    out: &mut MeshBuffer,
) -> Result<(), MeshError> {
    let n = grid.size();
    let step = grid.lod().step();
    for gz in 0..n {
        let z = coord(gz * step);
        emit_merged_runs(
            n,
            |gx| {
                let adj = if gz > 0 {
                    Some(grid.cell(gx, gz - 1))
                } else {
                    north.map(|g| g.cell(gx, n - 1))
                };
                visible_side(grid.cell(gx, gz), adj, policy)
            },
            |start_x, end_x, (y_bot, y_top, rgba)| {
                let (yb, yt) = (elev(y_bot), elev(y_top));
                let (x0, x1) = (coord(start_x * step), coord(end_x * step));
                emit_quad(
                    out,
                    [[x0, yb, z], [x0, yt, z], [x1, yt, z], [x1, yb, z]],
                    [0.0, 0.0, -1.0],
                    rgba,
                )
            },
        )?;
    }
    Ok(())
}

fn emit_south_faces(
    grid: &LodGrid,
    south: Option<&LodGrid>,
    policy: UnloadedBorderPolicy,
    out: &mut MeshBuffer,
) -> Result<(), MeshError> {
    let n = grid.size();
    let step = grid.lod().step();
    for gz in 0..n {
        let z = coord((gz + 1) * step);
        emit_merged_runs(
            n,
            |gx| {
                let adj = if gz + 1 < n {
                    Some(grid.cell(gx, gz + 1))
                } else {
                    south.map(|g| g.cell(gx, 0))
                };
                visible_side(grid.cell(gx, gz), adj, policy)
            },
            |start_x, end_x, (y_bot, y_top, rgba)| {
                let (yb, yt) = (elev(y_bot), elev(y_top));
                let (x0, x1) = (coord(start_x * step), coord(end_x * step));
                emit_quad(
                    out,
                    [[x1, yb, z], [x1, yt, z], [x0, yt, z], [x0, yb, z]],
                    [0.0, 0.0, 1.0],
                    rgba,
                )
            },
        )?;
    }
    Ok(())
}

fn emit_west_faces(
    grid: &LodGrid,
    west: Option<&LodGrid>,
    policy: UnloadedBorderPolicy,
    out: &mut MeshBuffer,
) -> Result<(), MeshError> {
    let n = grid.size();
    let step = grid.lod().step();
    for gx in 0..n {
        let x = coord(gx * step);
        emit_merged_runs(
            n,
            |gz| {
                let adj = if gx > 0 {
                    Some(grid.cell(gx - 1, gz))
                } else {
                    west.map(|g| g.cell(n - 1, gz))
                };
                visible_side(grid.cell(gx, gz), adj, policy)
            },
            |start_z, end_z, (y_bot, y_top, rgba)| {
                let (yb, yt) = (elev(y_bot), elev(y_top));
                let (z0, z1) = (coord(start_z * step), coord(end_z * step));
                emit_quad(
                    out,
                    [[x, yb, z1], [x, yt, z1], [x, yt, z0], [x, yb, z0]],
                    [-1.0, 0.0, 0.0],
                    rgba,
                )
            },
        )?;
    }
    Ok(())
}

fn emit_east_faces(
    grid: &LodGrid,
    east: Option<&LodGrid>,
    policy: UnloadedBorderPolicy,
    out: &mut MeshBuffer,
) -> Result<(), MeshError> {
    let n = grid.size();
    let step = grid.lod().step();
    for gx in 0..n {
        let x = coord((gx + 1) * step);
        emit_merged_runs(
            n,
            |gz| {
                let adj = if gx + 1 < n {
                    Some(grid.cell(gx + 1, gz))
                } else {
                    east.map(|g| g.cell(0, gz))
                };
                visible_side(grid.cell(gx, gz), adj, policy)
            },
            |start_z, end_z, (y_bot, y_top, rgba)| {
                let (yb, yt) = (elev(y_bot), elev(y_top));
                let (z0, z1) = (coord(start_z * step), coord(end_z * step));
                emit_quad(
                    out,
                    [[x, yb, z0], [x, yt, z0], [x, yt, z1], [x, yb, z1]],
                    [1.0, 0.0, 0.0],
                    rgba,
                )
            },
        )?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;
    use crate::buffer::pack_rgba;
    use map_core::{ChunkPos, Dimension, SECTION_AREA, SECTION_EDGE, SurfaceColumn};

    fn flat_surface(x: i32, z: i32, top_y: i16, floor_y: i16, rgba: u32) -> SurfaceChunk {
        let col = SurfaceColumn::new(top_y, floor_y, rgba, 0, false);
        SurfaceChunk::from_columns(
            Dimension::Overworld,
            ChunkPos::new(x, z),
            Box::new([col; SECTION_AREA]),
        )
    }

    /// Asserts every triangle has non-zero area and CCW outward winding matching its vertex normal.
    fn assert_ccw_normals(buf: &MeshBuffer) {
        let verts = buf.vertices();
        for tri in buf.indices().chunks_exact(3) {
            let v0 = verts[usize::try_from(tri[0]).unwrap()];
            let v1 = verts[usize::try_from(tri[1]).unwrap()];
            let v2 = verts[usize::try_from(tri[2]).unwrap()];
            assert_eq!(v0.normal, v1.normal);
            assert_eq!(v1.normal, v2.normal);

            let d1 = [
                v1.position[0] - v0.position[0],
                v1.position[1] - v0.position[1],
                v1.position[2] - v0.position[2],
            ];
            let d2 = [
                v2.position[0] - v0.position[0],
                v2.position[1] - v0.position[1],
                v2.position[2] - v0.position[2],
            ];
            let cross = [
                d1[1] * d2[2] - d1[2] * d2[1],
                d1[2] * d2[0] - d1[0] * d2[2],
                d1[0] * d2[1] - d1[1] * d2[0],
            ];
            let dot = cross[0] * v0.normal[0] + cross[1] * v0.normal[1] + cross[2] * v0.normal[2];
            assert!(
                dot > 0.5,
                "triangle winding mismatch: cross={cross:?}, normal={:?}, dot={dot}",
                v0.normal
            );
        }
    }

    #[test]
    fn empty_surface_emits_nothing_and_clears_existing_buffer() {
        let mut buf = MeshBuffer::new();
        let flat = flat_surface(0, 0, 64, 0, pack_rgba(10, 20, 30, 255));
        build_surface_mesh(
            &flat,
            &NeighborSurfaces::default(),
            MeshOptions::default(),
            &mut buf,
        )
        .unwrap();
        assert!(!buf.is_empty());

        let empty = SurfaceChunk::empty(Dimension::End, ChunkPos::new(0, 0));
        build_surface_mesh(
            &empty,
            &NeighborSurfaces::default(),
            MeshOptions::default(),
            &mut buf,
        )
        .unwrap();
        assert!(buf.is_empty());
        assert_eq!(buf.vertex_count(), 0);
    }

    #[test]
    fn flat_chunk_with_cull_policy_merges_into_single_top_quad() {
        let green = pack_rgba(60, 180, 60, 255);
        let center = flat_surface(0, 0, 64, 0, green);
        let mut buf = MeshBuffer::new();
        build_surface_mesh(
            &center,
            &NeighborSurfaces::default(),
            MeshOptions::for_lod(LodLevel::Lod0),
            &mut buf,
        )
        .unwrap();

        assert_eq!(buf.vertex_count(), 4);
        assert_eq!(buf.triangle_count(), 2);
        assert_ccw_normals(&buf);
        for v in buf.vertices() {
            assert_eq!(v.position[1], 65.0);
            assert_eq!(v.normal, [0.0, 1.0, 0.0]);
            assert_eq!(v.color, green);
        }
    }

    #[test]
    fn lod1_exact_coordinates_and_non_uniform_border_culling() {
        // Exercises Lod1 (`step = 2`, `grid_size = 8`) with non-zero coordinates AND position-
        // specific notches on the exact border rows/columns of all 4 neighbour chunks so any
        // off-by-one or `* step` vs `/ step` / `+ step` error changes the emitted vertex positions!
        let c_main = pack_rgba(140, 140, 140, 255);
        let center = flat_surface(0, 0, 70, 60, c_main);

        // North neighbour: height 70 everywhere EXCEPT its south-most border row `z = 14..16`
        // at `x = 4..8` (`gx = 2..4`), where height drops to 64 -> exposes a North quad on center
        // strictly at `z = 0.0, x ∈ [4.0, 8.0], y ∈ [65.0, 71.0]`!
        let mut north_cols = Box::new([SurfaceColumn::new(70, 60, c_main, 0, false); SECTION_AREA]);
        for z in 14..16 {
            for x in 4..8 {
                north_cols[z * SECTION_EDGE + x] = SurfaceColumn::new(64, 60, c_main, 0, false);
            }
        }
        // Make interior rows of north neighbour lower (`y = 50`) so reading `z = 0` instead of
        // `z = n - 1` would wrongly expose the entire North border!
        for z in 0..14 {
            for x in 0..16 {
                north_cols[z * SECTION_EDGE + x] = SurfaceColumn::new(50, 50, c_main, 0, false);
            }
        }
        let north =
            SurfaceChunk::from_columns(Dimension::Overworld, ChunkPos::new(0, -1), north_cols);

        // South neighbour: height 70 on its north-most border `z = 0..2` EXCEPT `x = 6..12`
        // (`gx = 3..6`) at height 62 -> South quad at `z = 16.0, x ∈ [6.0, 12.0], y ∈ [63.0, 71.0]`;
        // interior rows `z = 2..16` at height 50.
        let mut south_cols = Box::new([SurfaceColumn::new(50, 50, c_main, 0, false); SECTION_AREA]);
        for z in 0..2 {
            for x in 0..16 {
                let h = if (6..12).contains(&x) { 62 } else { 70 };
                south_cols[z * SECTION_EDGE + x] = SurfaceColumn::new(h, 50, c_main, 0, false);
            }
        }
        let south =
            SurfaceChunk::from_columns(Dimension::Overworld, ChunkPos::new(0, 1), south_cols);

        // West neighbour: height 70 on its east-most border `x = 14..16` EXCEPT `z = 2..6`
        // (`gz = 1..3`) at height 66 -> West quad at `x = 0.0, z ∈ [2.0, 6.0], y ∈ [67.0, 71.0]`;
        // interior columns `x = 0..14` at height 50.
        let mut west_cols = Box::new([SurfaceColumn::new(50, 50, c_main, 0, false); SECTION_AREA]);
        for z in 0..16 {
            for x in 14..16 {
                let h = if (2..6).contains(&z) { 66 } else { 70 };
                west_cols[z * SECTION_EDGE + x] = SurfaceColumn::new(h, 50, c_main, 0, false);
            }
        }
        let west =
            SurfaceChunk::from_columns(Dimension::Overworld, ChunkPos::new(-1, 0), west_cols);

        // East neighbour: height 70 on its west-most border `x = 0..2` EXCEPT `z = 8..14`
        // (`gz = 4..7`) at height 60 -> East quad at `x = 16.0, z ∈ [8.0, 14.0], y ∈ [61.0, 71.0]`;
        // interior columns `x = 2..16` at height 50.
        let mut east_cols = Box::new([SurfaceColumn::new(50, 50, c_main, 0, false); SECTION_AREA]);
        for z in 0..16 {
            for x in 0..2 {
                let h = if (8..14).contains(&z) { 60 } else { 70 };
                east_cols[z * SECTION_EDGE + x] = SurfaceColumn::new(h, 50, c_main, 0, false);
            }
        }
        let east = SurfaceChunk::from_columns(Dimension::Overworld, ChunkPos::new(1, 0), east_cols);

        let nb = NeighborSurfaces {
            north: Some(&north),
            south: Some(&south),
            west: Some(&west),
            east: Some(&east),
        };
        let mut buf = MeshBuffer::new();
        build_surface_mesh(&center, &nb, MeshOptions::for_lod(LodLevel::Lod1), &mut buf).unwrap();

        // Exactly 1 top quad + 1 North notch + 1 South notch + 1 West notch + 1 East notch = 5 quads!
        assert_eq!(buf.vertex_count(), 20);
        assert_eq!(buf.triangle_count(), 10);
        assert_ccw_normals(&buf);

        let bounds_for_normal = |normal: [f32; 3]| {
            let mut min = [f32::INFINITY; 3];
            let mut max = [f32::NEG_INFINITY; 3];
            for v in buf.vertices().iter().filter(|v| v.normal == normal) {
                for axis in 0..3 {
                    min[axis] = min[axis].min(v.position[axis]);
                    max[axis] = max[axis].max(v.position[axis]);
                }
            }
            (min, max)
        };

        assert_eq!(
            bounds_for_normal([0.0, 1.0, 0.0]),
            ([0.0, 71.0, 0.0], [16.0, 71.0, 16.0])
        );
        assert_eq!(
            bounds_for_normal([0.0, 0.0, -1.0]),
            ([4.0, 65.0, 0.0], [8.0, 71.0, 0.0])
        );
        assert_eq!(
            bounds_for_normal([0.0, 0.0, 1.0]),
            ([6.0, 63.0, 16.0], [12.0, 71.0, 16.0])
        );
        assert_eq!(
            bounds_for_normal([-1.0, 0.0, 0.0]),
            ([0.0, 67.0, 2.0], [0.0, 71.0, 6.0])
        );
        assert_eq!(
            bounds_for_normal([1.0, 0.0, 0.0]),
            ([16.0, 61.0, 8.0], [16.0, 71.0, 14.0])
        );
    }

    #[test]
    fn lod1_t_shape_and_l_shape_islands_verify_visited_and_interior_sides() {
        // Builds an inverted-T island in Lod1 (`step = 2`) over void:
        //   - Stem at `gx = 3, gz = 1` (`x = 6..8, z = 2..4`)
        //   - Crossbar at `gx = 2..5, gz = 2..4` (`x = 4..10, z = 4..8`)
        // Greedy top pass visits `(3, 1)` first and extends vertically down through `(3, 2)` and
        // `(3, 3)` (`1×3` strip: `x ∈ [6, 8], z ∈ [2, 8]`), marking `(3, 2..4)` visited!
        // When the scan reaches `(2, 2)`, horizontal expansion MUST stop at already-visited `(3, 2)`,
        // emitting left wing `x ∈ [4, 6], z ∈ [4, 8]` and right wing `x ∈ [8, 10], z ∈ [4, 8]`
        // with ZERO overlapping top geometry (exact top area = 7 Lod1 cells × 4 = 28.0)!
        let col = SurfaceColumn::new(50, 46, pack_rgba(200, 180, 90, 255), 0, false);
        let mut cols = Box::new([SurfaceColumn::VOID; SECTION_AREA]);
        let mut fill_lod1_cell = |gx: usize, gz: usize| {
            for dz in 0..2 {
                for dx in 0..2 {
                    cols[(gz * 2 + dz) * SECTION_EDGE + (gx * 2 + dx)] = col;
                }
            }
        };
        fill_lod1_cell(3, 1);
        for gz in 2..4 {
            for gx in 2..5 {
                fill_lod1_cell(gx, gz);
            }
        }
        // Also add an L-shape in the bottom-right (`(5, 5), (6, 5), (5, 6)`) at `top_y = 50` (so
        // row 1 has width 2 and row 2 breaks at `cand_x = 6`), plus an adjacent taller step at
        // `(7, 5)` (`top_y = 54`) so two consecutive visible side spans along `gz = 5` differ!
        fill_lod1_cell(5, 5);
        fill_lod1_cell(6, 5);
        fill_lod1_cell(5, 6);
        for dz in 0..2 {
            for dx in 0..2 {
                cols[(5 * 2 + dz) * SECTION_EDGE + (7 * 2 + dx)] =
                    SurfaceColumn::new(54, 46, pack_rgba(240, 120, 60, 255), 0, false);
            }
        }

        let chunk = SurfaceChunk::from_columns(Dimension::End, ChunkPos::new(0, 0), cols);
        let mut buf = MeshBuffer::new();
        build_surface_mesh(
            &chunk,
            &NeighborSurfaces::default(),
            MeshOptions {
                lod: LodLevel::Lod1,
                unloaded_border: UnloadedBorderPolicy::SkirtToFloor,
            },
            &mut buf,
        )
        .unwrap();
        assert_ccw_normals(&buf);

        // Total top area = `(7 + 3 + 1) * 4 = 44.0` across 6 greedy top quads (3 for T, 2 for L, 1 for step).
        let mut top_quads = 0usize;
        let mut top_area = 0.0f32;
        let verts = buf.vertices();
        for tri in buf.indices().chunks_exact(3) {
            let v0 = verts[usize::try_from(tri[0]).unwrap()];
            if v0.normal == [0.0, 1.0, 0.0] {
                top_quads += 1;
                let v1 = verts[usize::try_from(tri[1]).unwrap()];
                let v2 = verts[usize::try_from(tri[2]).unwrap()];
                let ax = v1.position[0] - v0.position[0];
                let az = v1.position[2] - v0.position[2];
                let bx = v2.position[0] - v0.position[0];
                let bz = v2.position[2] - v0.position[2];
                top_area += 0.5 * (ax * bz - az * bx).abs();
            }
        }
        assert_eq!(top_quads, 12); // 6 quads × 2 triangles each
        assert_eq!(top_area, 44.0);

        // `(7, 5)`'s North wall (`x ∈ [14, 16], z = 10`) must reach `y = 55.0`!
        let has_stepped_north = verts
            .iter()
            .any(|v| v.normal == [0.0, 0.0, -1.0] && v.position == [16.0, 55.0, 10.0]);
        assert!(has_stepped_north);

        // Check interior side coordinates of the T-stem `(gx=3, gz=1)` (`x ∈ [6, 8], z ∈ [2, 4]`):
        // Its North wall must sit at `z = 2.0, x ∈ [6.0, 8.0], y ∈ [46.0, 51.0]`.
        let has_stem_north = verts
            .iter()
            .any(|v| v.normal == [0.0, 0.0, -1.0] && v.position == [6.0, 46.0, 2.0]);
        assert!(has_stem_north);
        // Its West wall must sit at `x = 6.0, z ∈ [2.0, 4.0]`.
        let has_stem_west = verts
            .iter()
            .any(|v| v.normal == [-1.0, 0.0, 0.0] && v.position == [6.0, 46.0, 4.0]);
        assert!(has_stem_west);
        // Its East wall must sit at `x = 8.0, z ∈ [2.0, 4.0]`.
        let has_stem_east = verts
            .iter()
            .any(|v| v.normal == [1.0, 0.0, 0.0] && v.position == [8.0, 46.0, 2.0]);
        assert!(has_stem_east);
        // L-shape South wall of `(6, 5)` sits at `z = 12.0, x ∈ [12.0, 14.0]`.
        let has_l_south = verts
            .iter()
            .any(|v| v.normal == [0.0, 0.0, 1.0] && v.position == [14.0, 46.0, 12.0]);
        assert!(has_l_south);
    }

    #[test]
    fn cross_chunk_hidden_face_culling_and_lod_hierarchy() {
        let base_c = pack_rgba(80, 80, 80, 255);
        let peak_c = pack_rgba(220, 220, 250, 255);
        let mut cols = Box::new([SurfaceColumn::new(64, 60, base_c, 0, false); SECTION_AREA]);
        for z in 4..6 {
            for x in 4..6 {
                cols[z * SECTION_EDGE + x] = SurfaceColumn::new(70, 60, peak_c, 0, false);
            }
        }
        cols[10 * SECTION_EDGE + 10] = SurfaceColumn::VOID;

        let chunk = SurfaceChunk::from_columns(Dimension::Overworld, ChunkPos::new(0, 0), cols);

        let mut lod0 = MeshBuffer::new();
        build_surface_mesh(
            &chunk,
            &NeighborSurfaces::default(),
            MeshOptions::for_lod(LodLevel::Lod0),
            &mut lod0,
        )
        .unwrap();
        assert_ccw_normals(&lod0);

        let mut lod2 = MeshBuffer::new();
        build_surface_mesh(
            &chunk,
            &NeighborSurfaces::default(),
            MeshOptions::for_lod(LodLevel::Lod2),
            &mut lod2,
        )
        .unwrap();
        assert_ccw_normals(&lod2);
        assert!(lod2.vertex_count() < lod0.vertex_count());

        let mut lod4 = MeshBuffer::new();
        build_surface_mesh(
            &chunk,
            &NeighborSurfaces::default(),
            MeshOptions::for_lod(LodLevel::Lod4),
            &mut lod4,
        )
        .unwrap();
        assert_ccw_normals(&lod4);
        assert_eq!(lod4.vertex_count(), 4);
    }

    #[test]
    fn checkerboard_prevents_invalid_merges_and_respects_vertex_limit() {
        let c1 = pack_rgba(200, 50, 50, 255);
        let c2 = pack_rgba(50, 50, 200, 255);
        let mut cols = Box::new([SurfaceColumn::VOID; SECTION_AREA]);
        for z in 0..16 {
            for x in 0..16 {
                let odd = ((x + z) & 1) == 1;
                let y = if odd { 65 } else { 64 };
                let c = if odd { c1 } else { c2 };
                cols[z * SECTION_EDGE + x] = SurfaceColumn::new(y, 60, c, 0, false);
            }
        }
        let chunk = SurfaceChunk::from_columns(Dimension::Overworld, ChunkPos::new(0, 0), cols);

        let mut full = MeshBuffer::new();
        build_surface_mesh(
            &chunk,
            &NeighborSurfaces::default(),
            MeshOptions::for_lod(LodLevel::Lod0),
            &mut full,
        )
        .unwrap();
        let mut top_area = 0.0f32;
        let verts = full.vertices();
        for tri in full.indices().chunks_exact(3) {
            let v0 = verts[usize::try_from(tri[0]).unwrap()];
            if v0.normal == [0.0, 1.0, 0.0] {
                let v1 = verts[usize::try_from(tri[1]).unwrap()];
                let v2 = verts[usize::try_from(tri[2]).unwrap()];
                let ax = v1.position[0] - v0.position[0];
                let az = v1.position[2] - v0.position[2];
                let bx = v2.position[0] - v0.position[0];
                let bz = v2.position[2] - v0.position[2];
                top_area += 0.5 * (ax * bz - az * bx).abs();
            }
        }
        assert_eq!(top_area, 256.0);
        assert_ccw_normals(&full);

        let mut capped = MeshBuffer::with_vertex_limit(8);
        assert_eq!(
            build_surface_mesh(
                &chunk,
                &NeighborSurfaces::default(),
                MeshOptions::for_lod(LodLevel::Lod0),
                &mut capped
            ),
            Err(MeshError::VertexLimit(8))
        );
    }
}
