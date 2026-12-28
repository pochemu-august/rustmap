//! FFI ownership & zero-leak integration tests for C-ABI v5.

#![allow(unsafe_code, clippy::undocumented_unsafe_blocks)]

use std::ptr;

use map_core::{
    ChunkData, ChunkPos, ChunkSection, Dimension, SectionLight, SectionVoxels, VoxelMaterial,
    encode_chunk_batch,
};
use rustmap3d_native::{
    Rm3dCacheStats, Rm3dPlayerInfo, rm3d_bytes_free, rm3d_bytes_len, rm3d_bytes_ptr,
    rm3d_cache_clear, rm3d_cache_stats, rm3d_context_describe, rm3d_context_free, rm3d_context_new,
    rm3d_dimension_from_key, rm3d_ingest_chunks, rm3d_live_objects, rm3d_player_update,
    rm3d_remove_chunk, rm3d_render_2d_map, rm3d_sample_biome_name, rm3d_set_world_seed,
};

#[test]
fn context_seed_tiles_and_real_chunks_are_leak_free() {
    let baseline = rm3d_live_objects();
    let ctx = rm3d_context_new();
    assert!(!ctx.is_null());
    assert_eq!(rm3d_live_objects(), baseline + 1);

    let key = b"minecraft:overworld";
    assert_eq!(
        unsafe { rm3d_dimension_from_key(key.as_ptr(), key.len()) },
        0
    );

    let mut info = Rm3dPlayerInfo::default();
    assert_eq!(
        unsafe { rm3d_player_update(ctx, 10.0, 64.0, -20.0, 45.0, 0.0, 0, &raw mut info) },
        0
    );

    let desc = unsafe { rm3d_context_describe(ctx) };
    assert!(!desc.is_null());
    assert!(unsafe { rm3d_bytes_len(desc) } > 0);
    assert!(!unsafe { rm3d_bytes_ptr(desc) }.is_null());
    unsafe { rm3d_bytes_free(desc) };
    assert_eq!(rm3d_live_objects(), baseline + 1);

    assert_eq!(unsafe { rm3d_set_world_seed(ctx, 1, 42) }, 0);
    let bname = unsafe { rm3d_sample_biome_name(ctx, 0, 100, -200) };
    assert!(!bname.is_null());
    unsafe { rm3d_bytes_free(bname) };
    assert_eq!(rm3d_live_objects(), baseline + 1);

    let mat = VoxelMaterial::solid(0xFF33_8844, 0);
    let sec = ChunkSection {
        section_y: 4,
        voxels: SectionVoxels::Uniform(mat),
        light: SectionLight::default(),
    };
    let chunk =
        ChunkData::new(Dimension::Overworld, ChunkPos::new(0, 0), vec![sec]).expect("valid chunk");
    let batch = encode_chunk_batch(&[chunk]);
    let mut ingested = 0u32;
    assert_eq!(
        unsafe { rm3d_ingest_chunks(ctx, batch.as_ptr(), batch.len(), &raw mut ingested) },
        0
    );
    assert_eq!(ingested, 1);

    let mut rgba = vec![0u8; 32 * 32 * 4];
    assert_eq!(
        unsafe {
            rm3d_render_2d_map(
                ctx,
                0,
                8.0,
                8.0,
                2.0,
                32,
                32,
                1,
                rgba.as_mut_ptr(),
                rgba.len(),
            )
        },
        0
    );

    let mut stats = Rm3dCacheStats::default();
    assert_eq!(unsafe { rm3d_cache_stats(ctx, &raw mut stats) }, 0);
    assert_eq!(stats.cached_chunks, 1);
    assert!(stats.cached_tiles >= 1);

    assert_eq!(unsafe { rm3d_remove_chunk(ctx, 0, 0, 0) }, 0);
    assert_eq!(unsafe { rm3d_cache_clear(ctx) }, 0);
    unsafe { rm3d_context_free(ctx) };
    unsafe { rm3d_context_free(ptr::null_mut()) };
    assert_eq!(rm3d_live_objects(), baseline);
}
