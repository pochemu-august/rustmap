//! GPU-ready vertex format and an index-validated triangle buffer.

use bytemuck::{Pod, Zeroable};
use core::fmt;

/// Packs an RGBA colour so that its in-memory byte order is `R, G, B, A`
/// (matches `GL_UNSIGNED_BYTE` ×4 vertex attributes on every platform).
pub const fn pack_rgba(r: u8, g: u8, b: u8, a: u8) -> u32 {
    u32::from_le_bytes([r, g, b, a])
}

/// Interleaved vertex as uploaded to the GPU.
///
/// Layout (28 bytes, no padding): `position: 3×f32`, `normal: 3×f32`, `color: RGBA8`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, Pod, Zeroable)]
pub struct Vertex {
    /// Model-space position.
    pub position: [f32; 3],
    /// Unit surface normal.
    pub normal: [f32; 3],
    /// Colour packed with [`pack_rgba`].
    pub color: u32,
}

/// Size of one [`Vertex`] in bytes; the stride used by the Java renderer.
pub const VERTEX_STRIDE: usize = core::mem::size_of::<Vertex>();

const _: () = assert!(VERTEX_STRIDE == 28);

/// Errors produced while building a mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshError {
    /// A triangle referenced a vertex that does not exist.
    IndexOutOfBounds {
        /// Offending index.
        index: u32,
        /// Number of vertices at the time of the call.
        vertex_count: u32,
    },
    /// The configured vertex limit has been reached.
    VertexLimit(u32),
}

impl fmt::Display for MeshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IndexOutOfBounds {
                index,
                vertex_count,
            } => write!(
                f,
                "vertex index {index} out of bounds (vertex count {vertex_count})"
            ),
            Self::VertexLimit(limit) => write!(f, "vertex limit of {limit} reached"),
        }
    }
}

impl std::error::Error for MeshError {}

/// Indexed triangle list with interleaved vertices.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshBuffer {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    vertex_limit: u32,
}

impl Default for MeshBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl MeshBuffer {
    /// Empty buffer that may hold up to `u32::MAX` vertices.
    pub const fn new() -> Self {
        Self::with_vertex_limit(u32::MAX)
    }

    /// Empty buffer that refuses to grow beyond `limit` vertices.
    pub const fn with_vertex_limit(limit: u32) -> Self {
        Self {
            vertices: Vec::new(),
            indices: Vec::new(),
            vertex_limit: limit,
        }
    }

    /// Appends a vertex and returns its index.
    ///
    /// # Errors
    ///
    /// [`MeshError::VertexLimit`] when the buffer already holds `vertex_limit` vertices.
    pub fn push_vertex(&mut self, vertex: Vertex) -> Result<u32, MeshError> {
        let index = self.vertex_count();
        if index >= self.vertex_limit {
            return Err(MeshError::VertexLimit(self.vertex_limit));
        }
        self.vertices.push(vertex);
        Ok(index)
    }

    /// Appends a triangle (counter-clockwise winding = front face).
    ///
    /// # Errors
    ///
    /// [`MeshError::IndexOutOfBounds`] if any index does not refer to an existing vertex.
    /// The buffer is left unchanged on error.
    pub fn push_triangle(&mut self, a: u32, b: u32, c: u32) -> Result<(), MeshError> {
        let vertex_count = self.vertex_count();
        for index in [a, b, c] {
            if index >= vertex_count {
                return Err(MeshError::IndexOutOfBounds {
                    index,
                    vertex_count,
                });
            }
        }
        self.indices.extend_from_slice(&[a, b, c]);
        Ok(())
    }

    /// Number of vertices.
    pub fn vertex_count(&self) -> u32 {
        // `push_vertex` never lets the length exceed `vertex_limit: u32`.
        #[allow(clippy::cast_possible_truncation)]
        let count = self.vertices.len() as u32;
        count
    }

    /// Number of indices (always a multiple of 3).
    pub fn index_count(&self) -> usize {
        self.indices.len()
    }

    /// Number of triangles.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Whether the buffer holds no triangles.
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// Vertices as a slice.
    pub fn vertices(&self) -> &[Vertex] {
        &self.vertices
    }

    /// Indices as a slice.
    pub fn indices(&self) -> &[u32] {
        &self.indices
    }

    /// Raw vertex bytes, ready for `glBufferData` (zero-copy view).
    pub fn vertex_bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.vertices)
    }

    /// Raw index bytes (native-endian `u32`), ready for `glBufferData`.
    pub fn index_bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.indices)
    }

    /// Removes all geometry, keeping the allocated capacity.
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32) -> Vertex {
        Vertex {
            position: [x, 0.0, 0.0],
            normal: [0.0, 1.0, 0.0],
            color: pack_rgba(1, 2, 3, 4),
        }
    }

    #[test]
    fn pack_rgba_byte_order() {
        assert_eq!(pack_rgba(1, 2, 3, 4).to_le_bytes(), [1, 2, 3, 4]);
        assert_eq!(pack_rgba(0xFF, 0, 0, 0), 0x0000_00FF);
        assert_eq!(pack_rgba(0, 0, 0, 0xFF), 0xFF00_0000);
    }

    #[test]
    fn builds_triangles() {
        let mut m = MeshBuffer::default();
        assert!(m.is_empty());
        assert_eq!(m.push_vertex(v(0.0)), Ok(0));
        assert_eq!(m.push_vertex(v(1.0)), Ok(1));
        assert_eq!(m.push_vertex(v(2.0)), Ok(2));
        m.push_triangle(0, 1, 2).unwrap();
        m.push_triangle(2, 1, 0).unwrap();
        assert!(!m.is_empty());
        assert_eq!(m.vertex_count(), 3);
        assert_eq!(m.index_count(), 6);
        assert_eq!(m.triangle_count(), 2);
        assert_eq!(m.indices(), &[0, 1, 2, 2, 1, 0]);
        assert_eq!(m.vertices()[1], v(1.0));
    }

    #[test]
    fn rejects_out_of_bounds_indices_atomically() {
        let mut m = MeshBuffer::new();
        m.push_vertex(v(0.0)).unwrap();
        m.push_vertex(v(1.0)).unwrap();
        let err = MeshError::IndexOutOfBounds {
            index: 2,
            vertex_count: 2,
        };
        assert_eq!(m.push_triangle(0, 1, 2), Err(err));
        assert_eq!(m.push_triangle(2, 0, 1), Err(err));
        assert_eq!(m.push_triangle(0, 2, 1), Err(err));
        assert!(m.is_empty());
        assert!(m.push_triangle(0, 1, 1).is_ok());
    }

    #[test]
    fn vertex_limit_is_enforced() {
        let mut m = MeshBuffer::with_vertex_limit(2);
        assert_eq!(m.push_vertex(v(0.0)), Ok(0));
        assert_eq!(m.push_vertex(v(1.0)), Ok(1));
        assert_eq!(m.push_vertex(v(2.0)), Err(MeshError::VertexLimit(2)));
        assert_eq!(m.vertex_count(), 2);
        assert_eq!(
            MeshBuffer::new().push_vertex(v(0.0)),
            Ok(0),
            "default limit allows vertices"
        );
    }

    #[test]
    fn byte_views_match_layout() {
        let mut m = MeshBuffer::new();
        m.push_vertex(v(1.5)).unwrap();
        m.push_vertex(v(2.5)).unwrap();
        m.push_triangle(0, 1, 0).unwrap();
        let bytes = m.vertex_bytes();
        assert_eq!(bytes.len(), 2 * VERTEX_STRIDE);
        assert_eq!(&bytes[0..4], &1.5f32.to_ne_bytes());
        assert_eq!(
            &bytes[VERTEX_STRIDE..VERTEX_STRIDE + 4],
            &2.5f32.to_ne_bytes()
        );
        assert_eq!(&bytes[24..28], &[1, 2, 3, 4]);
        let idx = m.index_bytes();
        assert_eq!(idx.len(), 12);
        assert_eq!(&idx[4..8], &1u32.to_ne_bytes());
    }

    #[test]
    fn clear_keeps_capacity() {
        let mut m = MeshBuffer::new();
        m.push_vertex(v(0.0)).unwrap();
        m.push_triangle(0, 0, 0).unwrap();
        m.clear();
        assert!(m.is_empty());
        assert_eq!(m.vertex_count(), 0);
        assert!(m.vertices.capacity() >= 1);
    }

    #[test]
    fn errors_display() {
        assert_eq!(
            MeshError::IndexOutOfBounds {
                index: 5,
                vertex_count: 3
            }
            .to_string(),
            "vertex index 5 out of bounds (vertex count 3)"
        );
        assert_eq!(
            MeshError::VertexLimit(8).to_string(),
            "vertex limit of 8 reached"
        );
    }
}
