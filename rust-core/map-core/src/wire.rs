//! Compact binary wire format (`RM3B` v1) for transferring chunk batches across FFI.
//!
//! All integers are little-endian. One buffer encodes an arbitrary batch of chunks so Java
//! can flush newly loaded or modified chunks in a single FFM call without per-block overhead.

use core::fmt;

use crate::chunk::{
    ChunkData, ChunkError, ChunkSection, MAX_LIGHT_LEVEL, PACKED_LIGHT_BYTES, SECTION_VOLUME,
    SectionLight, SectionVoxels, VoxelMaterial,
};
use crate::coords::ChunkPos;
use crate::dimension::Dimension;

/// 4-byte magic header (`"RM3B"` = `RustMap` Binary Chunk Batch v1).
pub const BATCH_MAGIC: [u8; 4] = *b"RM3B";
/// Current binary wire format version.
pub const WIRE_VERSION: u16 = 1;
/// Hard cap on chunks per batch packet to reject corrupted headers without huge allocations.
pub const MAX_BATCH_CHUNKS: u32 = 1024;
/// Maximum sections per chunk (`-64..320` = 24 in vanilla; 64 gives headroom).
pub const MAX_SECTIONS_PER_CHUNK: u16 = 64;

/// Errors returned while decoding a binary chunk batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireError {
    /// Input ended before all declared fields were read.
    UnexpectedEof,
    /// Leading 4 bytes did not match [`BATCH_MAGIC`].
    BadMagic,
    /// Wire version did not match [`WIRE_VERSION`].
    UnsupportedVersion(u16),
    /// Batch declared more than [`MAX_BATCH_CHUNKS`] chunks.
    BatchTooLarge(u32),
    /// Unknown dimension id.
    UnknownDimension(i32),
    /// Chunk declared more than [`MAX_SECTIONS_PER_CHUNK`] sections.
    TooManySections(u16),
    /// Light mode byte was neither `0` (dark) nor `1` (packed nibbles).
    InvalidLightMode(u8),
    /// Extra unread bytes remained after the last chunk.
    TrailingBytes(usize),
    /// Structural chunk/section error (out-of-range section, bad palette index, etc.).
    InvalidChunk(ChunkError),
}

impl From<ChunkError> for WireError {
    fn from(err: ChunkError) -> Self {
        Self::InvalidChunk(err)
    }
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof => f.write_str("unexpected end of chunk batch buffer"),
            Self::BadMagic => f.write_str("invalid chunk batch magic (expected RM3B)"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported wire version {v}"),
            Self::BatchTooLarge(n) => write!(f, "batch chunk count {n} exceeds limit"),
            Self::UnknownDimension(d) => write!(f, "unknown dimension id {d}"),
            Self::TooManySections(n) => write!(f, "section count {n} exceeds limit"),
            Self::InvalidLightMode(m) => write!(f, "invalid section light mode {m}"),
            Self::TrailingBytes(n) => write!(f, "{n} trailing bytes after batch end"),
            Self::InvalidChunk(e) => write!(f, "invalid chunk payload: {e}"),
        }
    }
}

impl std::error::Error for WireError {}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    const fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    const fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], WireError> {
        if self.remaining() < len {
            return Err(WireError::UnexpectedEof);
        }
        let slice = &self.buf[self.pos..self.pos + len];
        self.pos += len;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, WireError> {
        Ok(self.take(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, WireError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn read_i16(&mut self) -> Result<i16, WireError> {
        let b = self.take(2)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }

    fn read_u32(&mut self) -> Result<u32, WireError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_i32(&mut self) -> Result<i32, WireError> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

/// Decodes a compact `RM3B` v1 binary packet into a list of validated [`ChunkData`] items.
///
/// # Errors
///
/// Returns [`WireError`] on any header, framing, bounds, or section validation failure.
pub fn decode_chunk_batch(bytes: &[u8]) -> Result<Vec<ChunkData>, WireError> {
    let mut r = Reader::new(bytes);
    if r.take(4)? != BATCH_MAGIC {
        return Err(WireError::BadMagic);
    }
    let version = r.read_u16()?;
    if version != WIRE_VERSION {
        return Err(WireError::UnsupportedVersion(version));
    }
    let chunk_count = r.read_u32()?;
    if chunk_count > MAX_BATCH_CHUNKS {
        return Err(WireError::BatchTooLarge(chunk_count));
    }

    let count = usize::try_from(chunk_count).unwrap_or(0);
    let mut chunks = Vec::with_capacity(count);
    for _ in 0..count {
        chunks.push(decode_one_chunk(&mut r)?);
    }
    if r.remaining() != 0 {
        return Err(WireError::TrailingBytes(r.remaining()));
    }
    Ok(chunks)
}

fn decode_one_chunk(r: &mut Reader<'_>) -> Result<ChunkData, WireError> {
    let dim_id = r.read_i32()?;
    let dimension = Dimension::from_id(dim_id).ok_or(WireError::UnknownDimension(dim_id))?;
    let chunk_x = r.read_i32()?;
    let chunk_z = r.read_i32()?;
    let section_count = r.read_u16()?;
    if section_count > MAX_SECTIONS_PER_CHUNK {
        return Err(WireError::TooManySections(section_count));
    }

    let mut sections = Vec::with_capacity(usize::from(section_count));
    for _ in 0..section_count {
        sections.push(decode_one_section(r)?);
    }
    Ok(ChunkData::new(
        dimension,
        ChunkPos::new(chunk_x, chunk_z),
        sections,
    )?)
}

fn decode_one_section(r: &mut Reader<'_>) -> Result<ChunkSection, WireError> {
    let section_y = i32::from(r.read_i16()?);
    let palette_len = usize::from(r.read_u16()?);
    if palette_len == 0 || palette_len > SECTION_VOLUME {
        return Err(WireError::InvalidChunk(ChunkError::InvalidPaletteLen(
            palette_len,
        )));
    }

    let mut palette = Vec::with_capacity(palette_len);
    for _ in 0..palette_len {
        let rgba = r.read_u32()?;
        let flags = r.read_u8()?;
        let emission = r.read_u8()?.min(MAX_LIGHT_LEVEL);
        palette.push(VoxelMaterial {
            rgba,
            flags,
            emission,
        });
    }

    let voxels = if palette_len == 1 {
        SectionVoxels::Uniform(palette[0])
    } else if palette_len <= 256 {
        let raw = r.take(SECTION_VOLUME)?;
        let indices: Vec<u16> = raw.iter().map(|&b| u16::from(b)).collect();
        SectionVoxels::from_paletted(palette, indices)?
    } else {
        let raw = r.take(SECTION_VOLUME * 2)?;
        let mut indices = Vec::with_capacity(SECTION_VOLUME);
        for pair in raw.chunks_exact(2) {
            indices.push(u16::from_le_bytes([pair[0], pair[1]]));
        }
        SectionVoxels::from_paletted(palette, indices)?
    };

    let light = match r.read_u8()? {
        0 => SectionLight::Dark,
        1 => {
            let raw = r.take(PACKED_LIGHT_BYTES)?;
            let mut arr = [0u8; PACKED_LIGHT_BYTES];
            arr.copy_from_slice(raw);
            SectionLight::Packed(Box::new(arr))
        }
        other => return Err(WireError::InvalidLightMode(other)),
    };

    Ok(ChunkSection {
        section_y,
        voxels,
        light,
    })
}

/// Encodes [`ChunkData`] items into a compact `RM3B` v1 binary packet.
///
/// # Panics
///
/// Panics if `chunks.len() > MAX_BATCH_CHUNKS`.
pub fn encode_chunk_batch(chunks: &[ChunkData]) -> Vec<u8> {
    let count = u32::try_from(chunks.len()).expect("batch size fits in u32");
    assert!(count <= MAX_BATCH_CHUNKS, "batch exceeds MAX_BATCH_CHUNKS");

    let mut out = Vec::with_capacity(10 + chunks.len() * 64);
    out.extend_from_slice(&BATCH_MAGIC);
    out.extend_from_slice(&WIRE_VERSION.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());

    for chunk in chunks {
        out.extend_from_slice(&chunk.dimension().id().to_le_bytes());
        out.extend_from_slice(&chunk.pos().x.to_le_bytes());
        out.extend_from_slice(&chunk.pos().z.to_le_bytes());
        let sec_count = u16::try_from(chunk.sections().len()).expect("section count fits in u16");
        out.extend_from_slice(&sec_count.to_le_bytes());

        for sec in chunk.sections() {
            let sec_y = i16::try_from(sec.section_y).expect("section_y fits in i16");
            out.extend_from_slice(&sec_y.to_le_bytes());
            match &sec.voxels {
                SectionVoxels::Uniform(mat) => {
                    out.extend_from_slice(&1u16.to_le_bytes());
                    write_material(&mut out, *mat);
                }
                SectionVoxels::Paletted { palette, indices } => {
                    let plen = u16::try_from(palette.len()).expect("palette len fits in u16");
                    out.extend_from_slice(&plen.to_le_bytes());
                    for &mat in palette {
                        write_material(&mut out, mat);
                    }
                    if palette.len() <= 256 {
                        for &idx in indices {
                            out.push(u8::try_from(idx).expect("index < 256"));
                        }
                    } else {
                        for &idx in indices {
                            out.extend_from_slice(&idx.to_le_bytes());
                        }
                    }
                }
            }

            match &sec.light {
                SectionLight::Dark => out.push(0),
                SectionLight::Packed(bytes) => {
                    out.push(1);
                    out.extend_from_slice(bytes.as_slice());
                }
            }
        }
    }
    out
}

fn write_material(out: &mut Vec<u8>, mat: VoxelMaterial) {
    out.extend_from_slice(&mat.rgba.to_le_bytes());
    out.push(mat.flags);
    out.push(mat.emission.min(MAX_LIGHT_LEVEL));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::voxel_index;

    #[test]
    fn roundtrip_uniform_u8_u16_palettes_and_light() {
        // Section 1: Uniform
        let s_uniform = ChunkSection {
            section_y: -4,
            voxels: SectionVoxels::Uniform(VoxelMaterial::solid(0xFF44_4444, 0)),
            light: SectionLight::Dark,
        };

        // Section 2: u8 palette (3 entries) + packed light
        let mut idx_u8 = vec![0u16; SECTION_VOLUME];
        idx_u8[voxel_index(1, 2, 3)] = 1;
        idx_u8[voxel_index(15, 15, 15)] = 2;
        let mut light = [0u8; SECTION_VOLUME];
        light[voxel_index(1, 3, 3)] = 12;
        let s_u8 = ChunkSection {
            section_y: 4,
            voxels: SectionVoxels::from_paletted(
                vec![
                    VoxelMaterial::AIR,
                    VoxelMaterial::solid(0xFF00_AA00, 0),
                    VoxelMaterial::fluid(0xC0FF_2200, 0),
                ],
                idx_u8,
            )
            .unwrap(),
            light: SectionLight::from_levels(&light),
        };

        // Section 3: u16 palette (257 entries > 256 threshold!)
        let palette_u16: Vec<VoxelMaterial> = (0u32..257)
            .map(|i| VoxelMaterial::solid(0xFF00_0000 | i, 0))
            .collect();
        let mut idx_u16 = vec![0u16; SECTION_VOLUME];
        idx_u16[voxel_index(8, 8, 8)] = 256;
        let s_u16 = ChunkSection {
            section_y: 5,
            voxels: SectionVoxels::from_paletted(palette_u16, idx_u16).unwrap(),
            light: SectionLight::Dark,
        };

        // Also test boundary palette_len == 256 (still uses u8 encoding!)
        let max_byte_palette: Vec<VoxelMaterial> = (0u32..256)
            .map(|i| VoxelMaterial::solid(0xFE00_0000 | i, 0))
            .collect();
        let mut max_byte_indices = vec![0u16; SECTION_VOLUME];
        max_byte_indices[voxel_index(0, 0, 1)] = 255;
        let sec_max_byte = ChunkSection {
            section_y: 6,
            voxels: SectionVoxels::from_paletted(max_byte_palette, max_byte_indices).unwrap(),
            light: SectionLight::Dark,
        };

        let c1 = ChunkData::new(
            Dimension::Overworld,
            ChunkPos::new(-3, 9),
            vec![s_uniform, s_u8, s_u16, sec_max_byte],
        )
        .unwrap();
        let c2 = ChunkData::new(Dimension::End, ChunkPos::new(0, 0), vec![]).unwrap();

        // Section with maximum legal palette size (`SECTION_VOLUME == 4096`).
        let full_pal: Vec<VoxelMaterial> = (0..SECTION_VOLUME)
            .map(|i| VoxelMaterial::solid(u32::try_from(i).unwrap(), 0))
            .collect();
        let full_idx: Vec<u16> = (0..SECTION_VOLUME)
            .map(|i| u16::try_from(i).unwrap())
            .collect();
        let c3 = ChunkData::new(
            Dimension::Nether,
            ChunkPos::new(1, 1),
            vec![ChunkSection {
                section_y: 0,
                voxels: SectionVoxels::from_paletted(full_pal, full_idx).unwrap(),
                light: SectionLight::Dark,
            }],
        )
        .unwrap();

        let encoded = encode_chunk_batch(&[c1.clone(), c2.clone(), c3.clone()]);
        let decoded = decode_chunk_batch(&encoded).unwrap();
        assert_eq!(decoded, vec![c1, c2, c3]);
    }

    #[test]
    fn rejects_malformed_packets() {
        assert_eq!(decode_chunk_batch(b"RM3"), Err(WireError::UnexpectedEof));
        assert_eq!(
            decode_chunk_batch(b"NOPE\x01\x00\x00\x00\x00\x00"),
            Err(WireError::BadMagic)
        );
        assert_eq!(
            decode_chunk_batch(b"RM3B\x02\x00\x00\x00\x00\x00"),
            Err(WireError::UnsupportedVersion(2))
        );

        // BatchTooLarge: MAX_BATCH_CHUNKS + 1 rejected; MAX_BATCH_CHUNKS hits EOF instead.
        let mut too_many = Vec::from(BATCH_MAGIC);
        too_many.extend_from_slice(&1u16.to_le_bytes());
        too_many.extend_from_slice(&(MAX_BATCH_CHUNKS + 1).to_le_bytes());
        assert_eq!(
            decode_chunk_batch(&too_many),
            Err(WireError::BatchTooLarge(MAX_BATCH_CHUNKS + 1))
        );

        let mut at_limit = Vec::from(BATCH_MAGIC);
        at_limit.extend_from_slice(&1u16.to_le_bytes());
        at_limit.extend_from_slice(&MAX_BATCH_CHUNKS.to_le_bytes());
        assert_eq!(decode_chunk_batch(&at_limit), Err(WireError::UnexpectedEof));

        // Trailing bytes on an otherwise empty batch.
        let mut trailing = encode_chunk_batch(&[]);
        trailing.push(0xAA);
        assert_eq!(
            decode_chunk_batch(&trailing),
            Err(WireError::TrailingBytes(1))
        );

        // Unknown dimension.
        let mut bad_dim = encode_chunk_batch(&[]);
        bad_dim[6..10].copy_from_slice(&1u32.to_le_bytes());
        bad_dim.extend_from_slice(&99i32.to_le_bytes());
        bad_dim.extend_from_slice(&0i32.to_le_bytes());
        bad_dim.extend_from_slice(&0i32.to_le_bytes());
        bad_dim.extend_from_slice(&0u16.to_le_bytes());
        assert_eq!(
            decode_chunk_batch(&bad_dim),
            Err(WireError::UnknownDimension(99))
        );

        // TooManySections: MAX_SECTIONS_PER_CHUNK + 1 vs MAX_SECTIONS_PER_CHUNK.
        let mut too_many_sec = encode_chunk_batch(&[]);
        too_many_sec[6..10].copy_from_slice(&1u32.to_le_bytes());
        too_many_sec.extend_from_slice(&0i32.to_le_bytes());
        too_many_sec.extend_from_slice(&0i32.to_le_bytes());
        too_many_sec.extend_from_slice(&0i32.to_le_bytes());
        too_many_sec.extend_from_slice(&(MAX_SECTIONS_PER_CHUNK + 1).to_le_bytes());
        assert_eq!(
            decode_chunk_batch(&too_many_sec),
            Err(WireError::TooManySections(MAX_SECTIONS_PER_CHUNK + 1))
        );

        let mut max_sec_eof = too_many_sec.clone();
        let len = max_sec_eof.len();
        max_sec_eof[len - 2..len].copy_from_slice(&MAX_SECTIONS_PER_CHUNK.to_le_bytes());
        assert_eq!(
            decode_chunk_batch(&max_sec_eof),
            Err(WireError::UnexpectedEof)
        );

        // Invalid palette len (0 and 4097) and invalid light mode (2).
        let mut zero_pal = encode_chunk_batch(&[]);
        zero_pal[6..10].copy_from_slice(&1u32.to_le_bytes());
        zero_pal.extend_from_slice(&0i32.to_le_bytes());
        zero_pal.extend_from_slice(&0i32.to_le_bytes());
        zero_pal.extend_from_slice(&0i32.to_le_bytes());
        zero_pal.extend_from_slice(&1u16.to_le_bytes());
        zero_pal.extend_from_slice(&0i16.to_le_bytes());
        zero_pal.extend_from_slice(&0u16.to_le_bytes());
        assert_eq!(
            decode_chunk_batch(&zero_pal),
            Err(WireError::InvalidChunk(ChunkError::InvalidPaletteLen(0)))
        );

        let mut huge_pal = zero_pal.clone();
        let plen_off = huge_pal.len() - 2;
        huge_pal[plen_off..].copy_from_slice(&4097u16.to_le_bytes());
        assert_eq!(
            decode_chunk_batch(&huge_pal),
            Err(WireError::InvalidChunk(ChunkError::InvalidPaletteLen(4097)))
        );

        let valid_chunk = ChunkData::new(
            Dimension::Overworld,
            ChunkPos::new(0, 0),
            vec![ChunkSection {
                section_y: 0,
                voxels: SectionVoxels::Uniform(VoxelMaterial::AIR),
                light: SectionLight::Dark,
            }],
        )
        .unwrap();
        let mut bad_light = encode_chunk_batch(&[valid_chunk]);
        *bad_light.last_mut().unwrap() = 2;
        assert_eq!(
            decode_chunk_batch(&bad_light),
            Err(WireError::InvalidLightMode(2))
        );
    }

    #[test]
    fn wire_errors_display() {
        assert_eq!(
            WireError::UnexpectedEof.to_string(),
            "unexpected end of chunk batch buffer"
        );
        assert_eq!(
            WireError::BadMagic.to_string(),
            "invalid chunk batch magic (expected RM3B)"
        );
        assert_eq!(
            WireError::UnsupportedVersion(9).to_string(),
            "unsupported wire version 9"
        );
        assert_eq!(
            WireError::BatchTooLarge(2000).to_string(),
            "batch chunk count 2000 exceeds limit"
        );
        assert_eq!(
            WireError::UnknownDimension(7).to_string(),
            "unknown dimension id 7"
        );
        assert_eq!(
            WireError::TooManySections(80).to_string(),
            "section count 80 exceeds limit"
        );
        assert_eq!(
            WireError::InvalidLightMode(3).to_string(),
            "invalid section light mode 3"
        );
        assert_eq!(
            WireError::TrailingBytes(5).to_string(),
            "5 trailing bytes after batch end"
        );
        assert_eq!(
            WireError::InvalidChunk(ChunkError::DuplicateSection(1)).to_string(),
            "invalid chunk payload: duplicate section Y 1"
        );
    }
}
