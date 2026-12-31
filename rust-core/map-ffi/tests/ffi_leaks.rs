//! FFI ownership, error-handling & zero-leak integration tests for C-ABI v11.

#![allow(
    unsafe_code,
    clippy::undocumented_unsafe_blocks,
    clippy::too_many_lines
)]

use std::ptr;
use std::time::Duration;

use map_core::{
    ChunkData, ChunkPos, ChunkSection, Dimension, SectionLight, SectionVoxels, VoxelMaterial,
    encode_chunk_batch,
};
use rustmap_native::{
    RM_ABI_VERSION, RmCacheStats, RmPlayerInfo, RmStatus, RmStructurePin, rm_abi_version,
    rm_bytes_free, rm_bytes_len, rm_bytes_ptr, rm_cache_clear, rm_cache_stats, rm_context_describe,
    rm_context_free, rm_context_new, rm_dimension_from_key, rm_estimate_spawn,
    rm_find_nearest_biome, rm_find_nearest_structure, rm_find_structures, rm_ingest_chunks,
    rm_live_objects, rm_player_update, rm_remove_chunk, rm_render_2d_map, rm_sample_biome_name,
    rm_set_world_seed,
};

#[test]
fn context_seed_tiles_structures_spawn_and_real_chunks_are_leak_free() {
    assert_eq!(rm_abi_version(), RM_ABI_VERSION);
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
    unsafe { rm_bytes_free(ptr::null_mut()) };
    assert_eq!(rm_live_objects(), baseline + 1);

    assert_eq!(unsafe { rm_set_world_seed(ctx, 1, 123_456_789) }, 0);
    let bname = unsafe { rm_sample_biome_name(ctx, 0, 100, -200) };
    assert!(!bname.is_null());
    unsafe { rm_bytes_free(bname) };
    assert_eq!(rm_live_objects(), baseline + 1);

    // Spawn estimation, nearest biome, nearest structure, and async viewport structure query.
    let mut sx = 0i32;
    let mut sz = 0i32;
    let mut found = 0u8;
    assert_eq!(
        unsafe { rm_estimate_spawn(ctx, &raw mut sx, &raw mut sz, &raw mut found) },
        0
    );
    assert_eq!(found, 1);

    let biome_query = b"plains";
    found = 0;
    assert_eq!(
        unsafe {
            rm_find_nearest_biome(
                ctx,
                0,
                0,
                0,
                biome_query.as_ptr(),
                biome_query.len(),
                16_000,
                &raw mut sx,
                &raw mut sz,
                &raw mut found,
            )
        },
        0
    );
    assert_eq!(found, 1);

    let mut near_pin = RmStructurePin::default();
    found = 0;
    assert_eq!(
        unsafe {
            rm_find_nearest_structure(ctx, 0, 0, 0, 1, 16_000, &raw mut near_pin, &raw mut found)
        },
        0
    );
    assert_eq!(found, 1);

    let mut pins = vec![RmStructurePin::default(); 64];
    let mut written = 0u32;
    for _ in 0..40 {
        assert_eq!(
            unsafe {
                rm_find_structures(
                    ctx,
                    0,
                    -3000,
                    3000,
                    -3000,
                    3000,
                    1,
                    pins.as_mut_ptr(),
                    64,
                    &raw mut written,
                )
            },
            0
        );
        if written > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(written > 0);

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
                15,
                rgba.as_mut_ptr(),
                rgba.len(),
            )
        },
        0
    );

    let mut stats = RmCacheStats::default();
    assert_eq!(unsafe { rm_cache_stats(ctx, &raw mut stats) }, 0);
    assert_eq!(stats.cached_chunks, 1);

    // Reject malformed / null FFI arguments gracefully without leaking.
    assert_eq!(
        unsafe { rm_ingest_chunks(ctx, b"BAD!".as_ptr(), 4, ptr::null_mut()) },
        RmStatus::CorruptPayload as i32
    );
    assert_eq!(
        unsafe { rm_player_update(ptr::null_mut(), 0.0, 0.0, 0.0, 0.0, 0.0, 0, &raw mut info) },
        RmStatus::NullPointer as i32
    );
    assert_eq!(
        unsafe {
            rm_render_2d_map(
                ctx,
                0,
                f64::NAN,
                0.0,
                1.0,
                32,
                32,
                0,
                rgba.as_mut_ptr(),
                rgba.len(),
            )
        },
        RmStatus::InvalidArgument as i32
    );

    assert_eq!(unsafe { rm_remove_chunk(ctx, 0, 0, 0) }, 0);
    assert_eq!(unsafe { rm_cache_clear(ctx) }, 0);
    assert_eq!(unsafe { rm_set_world_seed(ctx, 0, 0) }, 0);
    unsafe { rm_context_free(ctx) };
    unsafe { rm_context_free(ptr::null_mut()) };
    assert_eq!(rm_live_objects(), baseline);
}
