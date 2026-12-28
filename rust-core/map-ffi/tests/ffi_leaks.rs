//! FFI ownership & zero-leak integration tests for C-ABI v6.

#![allow(unsafe_code, clippy::undocumented_unsafe_blocks)]

use std::ptr;

use map_core::{
    ChunkData, ChunkPos, ChunkSection, Dimension, SectionLight, SectionVoxels, VoxelMaterial,
    encode_chunk_batch,
};
use rustmap_native::{
    RmCacheStats, RmPlayerInfo, rm_bytes_free, rm_bytes_len, rm_bytes_ptr, rm_cache_clear,
    rm_cache_stats, rm_context_describe, rm_context_free, rm_context_new, rm_dimension_from_key,
    rm_ingest_chunks, rm_live_objects, rm_player_update, rm_remove_chunk, rm_render_2d_map,
    rm_sample_biome_name, rm_set_world_seed,
};

#[test]
fn context_seed_tiles_and_real_chunks_are_leak_free() {
    let baseline = rm_live_objects();
    let ctx = rm_context_new();
    assert!(!ctx.is_null());
    assert_eq!(rm_live_objects(), baseline + 1);

    let key = b"minecraft:overworld";
    assert_eq!(unsafe { rm_dimension_from_key(key.as_ptr(), key.len()) }, 0);

    let mut info = RmPlayerInfo::default();
    assert_eq!(
        unsafe { rm_player_update(ctx, 10.0, 64.0, -20.0, 45.0, 0.0, 0, &raw mut info) },
        0
    );

    let desc = unsafe { rm_context_describe(ctx) };
    assert!(!desc.is_null());
    assert!(unsafe { rm_bytes_len(desc) } > 0);
    assert!(!unsafe { rm_bytes_ptr(desc) }.is_null());
    unsafe { rm_bytes_free(desc) };
    assert_eq!(rm_live_objects(), baseline + 1);

    assert_eq!(unsafe { rm_set_world_seed(ctx, 1, 42) }, 0);
    let bname = unsafe { rm_sample_biome_name(ctx, 0, 100, -200) };
    assert!(!bname.is_null());
    unsafe { rm_bytes_free(bname) };
    assert_eq!(rm_live_objects(), baseline + 1);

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
        unsafe { rm_ingest_chunks(ctx, batch.as_ptr(), batch.len(), &raw mut ingested) },
        0
    );
    assert_eq!(ingested, 1);

    let mut rgba = vec![0u8; 32 * 32 * 4];
    assert_eq!(
        unsafe {
            rm_render_2d_map(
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

    let mut stats = RmCacheStats::default();
    assert_eq!(unsafe { rm_cache_stats(ctx, &raw mut stats) }, 0);
    assert_eq!(stats.cached_chunks, 1);

    assert_eq!(unsafe { rm_remove_chunk(ctx, 0, 0, 0) }, 0);
    assert_eq!(unsafe { rm_cache_clear(ctx) }, 0);
    unsafe { rm_context_free(ctx) };
    unsafe { rm_context_free(ptr::null_mut()) };
    assert_eq!(rm_live_objects(), baseline);
}
