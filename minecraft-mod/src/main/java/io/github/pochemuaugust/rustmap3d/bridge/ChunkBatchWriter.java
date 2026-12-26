package io.github.pochemuaugust.rustmap3d.bridge;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.List;
import java.util.Objects;

/**
 * Pure-Java encoder for the compact {@code RM3B} v1 little-endian binary chunk batch format.
 *
 * <p>Multiple chunks and their non-empty 16&times;16&times;16 sections are serialized into a single
 * contiguous byte buffer so the entire batch crosses the Java &harr; Rust FFM boundary in one call.
 */
public final class ChunkBatchWriter {
    /** Number of voxels per 16&times;16&times;16 chunk section. */
    public static final int SECTION_VOLUME = 16 * 16 * 16;
    /** Byte length of a packed 4-bit block-light nibble array covering {@link #SECTION_VOLUME}. */
    public static final int PACKED_LIGHT_BYTES = SECTION_VOLUME / 2;
    /** Wire format version ({@code WIRE_VERSION = 1}). */
    public static final short WIRE_VERSION = 1;

    private ByteBuffer buf;
    private int chunkCount;

    public ChunkBatchWriter() {
        this(32 * 1024);
    }

    public ChunkBatchWriter(int initialCapacityBytes) {
        this.buf = ByteBuffer.allocate(Math.max(64, initialCapacityBytes))
                .order(ByteOrder.LITTLE_ENDIAN);
        reset();
    }

    /** Linear YZX index matching {@code map_core::voxel_index(x, y, z)}. */
    public static int voxelIndex(int localX, int localY, int localZ) {
        if ((localX | localY | localZ) < 0 || localX >= 16 || localY >= 16 || localZ >= 16) {
            throw new IllegalArgumentException(
                    "Local coordinates out of 0..15: (" + localX + ", " + localY + ", " + localZ + ")");
        }
        return (localY << 8) | (localZ << 4) | localX;
    }

    /**
     * Packs 4,096 block-light levels ({@code 0..15}) into 2,048 nibble bytes, returning
     * {@code null} when every level is zero so dark sections consume 0 light payload bytes.
     */
    public static byte[] packBlockLight(byte[] levels4096) {
        Objects.requireNonNull(levels4096, "levels4096");
        if (levels4096.length != SECTION_VOLUME) {
            throw new IllegalArgumentException("Expected 4096 light values, got " + levels4096.length);
        }
        byte[] packed = new byte[PACKED_LIGHT_BYTES];
        boolean anyNonZero = false;
        for (int i = 0; i < PACKED_LIGHT_BYTES; i++) {
            int lo = Math.max(0, Math.min(15, levels4096[i * 2]));
            int hi = Math.max(0, Math.min(15, levels4096[i * 2 + 1]));
            int combined = lo | (hi << 4);
            packed[i] = (byte) combined;
            if (combined != 0) {
                anyNonZero = true;
            }
        }
        return anyNonZero ? packed : null;
    }

    /** Encoded representation of one non-empty 16&times;16&times;16 section. */
    public record SectionPayload(
            int sectionY,
            List<VoxelMaterial> palette,
            int[] indices,
            byte[] packedLight
    ) {
        public SectionPayload {
            Objects.requireNonNull(palette, "palette");
            if (palette.isEmpty() || palette.size() > SECTION_VOLUME) {
                throw new IllegalArgumentException("Invalid palette size: " + palette.size());
            }
            palette = List.copyOf(palette);
            if (palette.size() > 1) {
                Objects.requireNonNull(indices, "indices");
                if (indices.length != SECTION_VOLUME) {
                    throw new IllegalArgumentException("Expected 4096 indices, got " + indices.length);
                }
                for (int idx : indices) {
                    if (idx < 0 || idx >= palette.size()) {
                        throw new IllegalArgumentException(
                                "Palette index " + idx + " out of bounds for size " + palette.size());
                    }
                }
                indices = indices.clone();
            } else {
                indices = null;
            }
            if (packedLight != null) {
                if (packedLight.length != PACKED_LIGHT_BYTES) {
                    throw new IllegalArgumentException(
                            "Expected 2048 packed light bytes, got " + packedLight.length);
                }
                packedLight = packedLight.clone();
            }
        }

        /** Uniform section where all 4,096 voxels share one material (0 index bytes on wire). */
        public static SectionPayload uniform(int sectionY, VoxelMaterial material, byte[] packedLight) {
            return new SectionPayload(sectionY, List.of(material), null, packedLight);
        }

        /** Paletted section with 4,096 YZX indices. */
        public static SectionPayload paletted(
                int sectionY,
                List<VoxelMaterial> palette,
                int[] indices,
                byte[] packedLight
        ) {
            return new SectionPayload(sectionY, palette, indices, packedLight);
        }
    }

    /** Clears the writer so its internal buffer can be reused for the next batch. */
    public void reset() {
        this.buf.clear();
        this.buf.put((byte) 'R');
        this.buf.put((byte) 'M');
        this.buf.put((byte) '3');
        this.buf.put((byte) 'B');
        this.buf.putShort(WIRE_VERSION);
        this.buf.putInt(0); // Patched with `chunkCount` in toByteArray().
        this.chunkCount = 0;
    }

    /** Number of chunks appended since construction or the last {@link #reset()}. */
    public int chunkCount() {
        return this.chunkCount;
    }

    /** Appends one chunk and its non-empty sections to the batch buffer. */
    public void addChunk(int dimensionId, int chunkX, int chunkZ, List<SectionPayload> sections) {
        Objects.requireNonNull(sections, "sections");
        ensureRemaining(14);
        this.buf.putInt(dimensionId);
        this.buf.putInt(chunkX);
        this.buf.putInt(chunkZ);
        this.buf.putShort((short) sections.size());

        for (SectionPayload sec : sections) {
            int palLen = sec.palette().size();
            int indexBytes = palLen == 1 ? 0 : (palLen <= 256 ? SECTION_VOLUME : SECTION_VOLUME * 2);
            int lightBytes = sec.packedLight() == null ? 0 : PACKED_LIGHT_BYTES;
            ensureRemaining(4 + palLen * 6 + indexBytes + 1 + lightBytes);

            this.buf.putShort((short) sec.sectionY());
            this.buf.putShort((short) palLen);
            for (VoxelMaterial mat : sec.palette()) {
                this.buf.putInt(mat.rgba());
                this.buf.put(mat.flags());
                this.buf.put(mat.emission());
            }
            if (palLen > 1) {
                int[] indices = sec.indices();
                if (palLen <= 256) {
                    for (int idx : indices) {
                        this.buf.put((byte) idx);
                    }
                } else {
                    for (int idx : indices) {
                        this.buf.putShort((short) idx);
                    }
                }
            }
            if (sec.packedLight() == null) {
                this.buf.put((byte) 0);
            } else {
                this.buf.put((byte) 1);
                this.buf.put(sec.packedLight());
            }
        }
        this.chunkCount++;
    }

    /** Finalizes the batch header and returns an exact-sized byte array ready for FFI ingestion. */
    public byte[] toByteArray() {
        this.buf.putInt(6, this.chunkCount);
        byte[] out = new byte[this.buf.position()];
        this.buf.duplicate().flip().get(out);
        return out;
    }

    private void ensureRemaining(int needed) {
        if (this.buf.remaining() >= needed) {
            return;
        }
        int newCap = Math.max(this.buf.capacity() * 2, this.buf.position() + needed);
        ByteBuffer grown = ByteBuffer.allocate(newCap).order(ByteOrder.LITTLE_ENDIAN);
        this.buf.flip();
        grown.put(this.buf);
        this.buf = grown;
    }
}
