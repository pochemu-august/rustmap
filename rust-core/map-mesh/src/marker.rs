//! 3D directional player marker mesh (arrowhead pointing along `+Z` = Minecraft South, `yaw = 0`).

use crate::buffer::{MeshBuffer, MeshError, Vertex, pack_rgba};

/// Populates `out` with a closed, counter-clockwise 3D directional arrow + vertical plumb diamond
/// centred around `(0, 0, 0)` and pointing along `+Z` (`yaw = 0` in Minecraft).
///
/// Rotating this mesh around `+Y` by `-yaw_radians` aligns the arrow tip with Minecraft's look
/// vector `(-sin(yaw), 0, cos(yaw))`.
///
/// # Errors
///
/// Propagates [`MeshError::VertexLimit`] if `out` was configured with a tight cap.
pub fn build_player_marker(out: &mut MeshBuffer) -> Result<(), MeshError> {
    out.clear();

    let tip_color = pack_rgba(255, 75, 75, 255); // Crimson-red forward nose
    let wing_color = pack_rgba(255, 220, 70, 255); // Bright gold body wings
    let keel_color = pack_rgba(60, 220, 255, 255); // Cyan underside keel

    // Key points of a sleek 3D navigation chevron floating above the player's block:
    let nose = [0.0f32, 1.5, 2.4];
    let crown = [0.0f32, 2.2, -0.4];
    let belly = [0.0f32, 1.0, -0.4];
    let wing_l = [1.4f32, 1.4, -1.6];
    let wing_r = [-1.4f32, 1.4, -1.6];
    let tail = [0.0f32, 1.5, -0.9];

    // Upper forward faces (nose)
    push_lit_tri(out, nose, wing_l, crown, tip_color)?;
    push_lit_tri(out, nose, crown, wing_r, tip_color)?;

    // Upper rear wing faces
    push_lit_tri(out, crown, wing_l, tail, wing_color)?;
    push_lit_tri(out, crown, tail, wing_r, wing_color)?;

    // Underside faces (closed manifold -> viewable from any pitch angle)
    push_lit_tri(out, nose, belly, wing_l, keel_color)?;
    push_lit_tri(out, nose, wing_r, belly, keel_color)?;
    push_lit_tri(out, belly, tail, wing_l, keel_color)?;
    push_lit_tri(out, belly, wing_r, tail, keel_color)?;

    Ok(())
}

fn push_lit_tri(
    out: &mut MeshBuffer,
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
    color: u32,
) -> Result<(), MeshError> {
    let normal = unit_normal(a, b, c);
    let i0 = out.push_vertex(Vertex {
        position: a,
        normal,
        color,
    })?;
    let i1 = out.push_vertex(Vertex {
        position: b,
        normal,
        color,
    })?;
    let i2 = out.push_vertex(Vertex {
        position: c,
        normal,
        color,
    })?;
    out.push_triangle(i0, i1, i2)
}

fn unit_normal(p0: [f32; 3], p1: [f32; 3], p2: [f32; 3]) -> [f32; 3] {
    let first_edge = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
    let second_edge = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
    let nx = first_edge[1] * second_edge[2] - first_edge[2] * second_edge[1];
    let ny = first_edge[2] * second_edge[0] - first_edge[0] * second_edge[2];
    let nz = first_edge[0] * second_edge[1] - first_edge[1] * second_edge[0];
    let len = (nx * nx + ny * ny + nz * nz).sqrt();
    [nx / len, ny / len, nz / len]
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;

    #[test]
    fn marker_is_closed_manifold_pointing_positive_z_with_unit_outward_normals() {
        let mut buf = MeshBuffer::new();
        build_player_marker(&mut buf).unwrap();
        assert_eq!(buf.triangle_count(), 8);
        assert_eq!(buf.vertex_count(), 24);

        // Interior centroid of the marker lies near `(0.0, 1.5, -0.3)`. Every face normal must
        // be unit-length, strictly orthogonal to both triangle edges, and point outward!
        let interior = [0.0f32, 1.5, -0.3];
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut min_z = f32::INFINITY;
        let mut max_z = f32::NEG_INFINITY;

        for tri in buf.indices().chunks_exact(3) {
            let v0 = buf.vertices()[usize::try_from(tri[0]).unwrap()];
            let v1 = buf.vertices()[usize::try_from(tri[1]).unwrap()];
            let v2 = buf.vertices()[usize::try_from(tri[2]).unwrap()];
            let n = v0.normal;
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!((len - 1.0).abs() < 1.0e-5, "non-unit normal len={len}");

            // Exact orthogonality to both edges kills any sign/operator mutation in `unit_normal`!
            let e1 = [
                v1.position[0] - v0.position[0],
                v1.position[1] - v0.position[1],
                v1.position[2] - v0.position[2],
            ];
            let e2 = [
                v2.position[0] - v0.position[0],
                v2.position[1] - v0.position[1],
                v2.position[2] - v0.position[2],
            ];
            let dot_e1 = n[0] * e1[0] + n[1] * e1[1] + n[2] * e1[2];
            let dot_e2 = n[0] * e2[0] + n[1] * e2[1] + n[2] * e2[2];
            assert!(
                dot_e1.abs() < 1.0e-5,
                "normal not orthogonal to e1: {dot_e1}"
            );
            assert!(
                dot_e2.abs() < 1.0e-5,
                "normal not orthogonal to e2: {dot_e2}"
            );

            let outward = [
                v0.position[0] - interior[0],
                v0.position[1] - interior[1],
                v0.position[2] - interior[2],
            ];
            let dot = outward[0] * n[0] + outward[1] * n[1] + outward[2] * n[2];
            assert!(dot > 0.05, "inward-facing triangle normal={n:?}, dot={dot}");

            for v in [v0, v1, v2] {
                min_x = min_x.min(v.position[0]);
                max_x = max_x.max(v.position[0]);
                min_y = min_y.min(v.position[1]);
                max_y = max_y.max(v.position[1]);
                min_z = min_z.min(v.position[2]);
                max_z = max_z.max(v.position[2]);
            }
        }

        assert!((min_x - (-1.4)).abs() < 1.0e-5);
        assert!((max_x - 1.4).abs() < 1.0e-5);
        assert!((min_y - 1.0).abs() < 1.0e-5);
        assert!((max_y - 2.2).abs() < 1.0e-5);
        assert!((min_z - (-1.6)).abs() < 1.0e-5);
        assert!((max_z - 2.4).abs() < 1.0e-5);
        // Verify crown (`z = -0.4`), belly (`z = -0.4`), and tail (`z = -0.9`) positions exist:
        assert!(
            buf.vertices()
                .iter()
                .any(|v| v.position == [0.0, 2.2, -0.4])
        );
        assert!(
            buf.vertices()
                .iter()
                .any(|v| v.position == [0.0, 1.0, -0.4])
        );
        assert!(
            buf.vertices()
                .iter()
                .any(|v| v.position == [0.0, 1.5, -0.9])
        );
        assert!(
            buf.vertices()
                .iter()
                .any(|v| v.position == [1.4, 1.4, -1.6])
        );
        assert!(
            buf.vertices()
                .iter()
                .any(|v| v.position == [-1.4, 1.4, -1.6])
        );

        // Also test unit_normal directly on a skewed non-zero triangle where `p0` has non-zero XYZ:
        let skew_n = unit_normal([1.0, 2.0, 3.0], [2.0, 4.0, 3.0], [1.0, 2.0, 6.0]);
        assert!((skew_n[0] - 0.894_427_2).abs() < 1.0e-5);
        assert!((skew_n[1] - (-0.447_213_6)).abs() < 1.0e-5);
        assert!(skew_n[2].abs() < 1.0e-5);

        let mut tiny = MeshBuffer::with_vertex_limit(2);
        assert_eq!(
            build_player_marker(&mut tiny),
            Err(MeshError::VertexLimit(2))
        );
    }
}
