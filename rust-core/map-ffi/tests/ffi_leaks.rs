//! Byte-exact leak tests for the C ABI.
//!
//! A counting global allocator tracks, per thread, the net number of heap bytes allocated.
//! Every create/release pair exposed to Java must return that number to exactly zero.
//!
//! Under Miri the counting allocator is disabled: Miri executes the real `System`
//! allocator code when it is wrapped, and std's Windows implementation reads its
//! over-alignment header outside the pointer's provenance, which Stacked Borrows flags.
//! Miri performs its own, stricter leak check instead (any allocation still live at exit
//! fails the run), and still checks every code path below for UB.

#![allow(unsafe_code)]

use std::ptr;

use map_core::{
    ChunkData, ChunkPos, ChunkSection, Dimension, SectionLight, SectionVoxels, VoxelMaterial,
    encode_chunk_batch,
};
use rustmap3d_native::{
    Rm3dCacheStats, Rm3dChunkMeta, Rm3dPlayerInfo, rm3d_build_chunk_mesh, rm3d_build_player_marker,
    rm3d_bytes_free, rm3d_bytes_len, rm3d_bytes_ptr, rm3d_cache_clear, rm3d_cache_stats,
    rm3d_context_describe, rm3d_context_free, rm3d_context_new, rm3d_context_new_with_capacity,
    rm3d_copy_resident_chunks, rm3d_dimension_from_key, rm3d_ingest_chunks, rm3d_mesh_free,
    rm3d_mesh_index_bytes_len, rm3d_mesh_vertex_bytes_len, rm3d_player_update, rm3d_remove_chunk,
    rm3d_resident_chunk_count,
};

#[cfg(not(miri))]
mod alloc_tracker {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static NET_BYTES: Cell<isize> = const { Cell::new(0) };
    }

    fn adjust(delta: isize) {
        // `try_with` because the allocator may run during thread-local destruction.
        let _ = NET_BYTES.try_with(|c| c.set(c.get() + delta));
    }

    #[allow(clippy::cast_possible_wrap)]
    fn signed(n: usize) -> isize {
        n as isize
    }

    pub struct CountingAlloc;

    // SAFETY: forwards every request to `System` unchanged; only bookkeeping is added.
    unsafe impl GlobalAlloc for CountingAlloc {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            // SAFETY: same contract as the caller's.
            let p = unsafe { System.alloc(layout) };
            if !p.is_null() {
                adjust(signed(layout.size()));
            }
            p
        }

        unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
            // SAFETY: same contract as the caller's.
            unsafe { System.dealloc(p, layout) };
            adjust(-signed(layout.size()));
        }

        unsafe fn realloc(&self, p: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            // SAFETY: same contract as the caller's.
            let q = unsafe { System.realloc(p, layout, new_size) };
            if !q.is_null() {
                adjust(signed(new_size) - signed(layout.size()));
            }
            q
        }
    }

    pub fn net_bytes(f: impl FnOnce()) -> isize {
        let before = NET_BYTES.with(Cell::get);
        f();
        NET_BYTES.with(Cell::get) - before
    }
}

#[cfg(not(miri))]
#[global_allocator]
static GLOBAL: alloc_tracker::CountingAlloc = alloc_tracker::CountingAlloc;

/// Net heap bytes allocated (and not freed) on this thread while running `f`.
/// Under Miri, returns `0` and relies on Miri's built-in leak detector at process exit.
fn net_bytes(f: impl FnOnce()) -> isize {
    #[cfg(not(miri))]
    {
        alloc_tracker::net_bytes(f)
    }
    #[cfg(miri)]
    {
        f();
        0
    }
}

#[test]
#[cfg_attr(miri, ignore = "counting allocator is disabled under Miri")]
fn counting_allocator_detects_leaks() {
    let mut kept = None;
    let leaked = net_bytes(|| kept = Some(vec![0u8; 100]));
    assert_eq!(leaked, 100);
    drop(kept);
}

#[test]
fn context_new_free_is_leak_free() {
    assert_eq!(
        net_bytes(|| {
            let ctx = rm3d_context_new();
            assert!(!ctx.is_null());
            // SAFETY: live ctx released exactly once.
            unsafe { rm3d_context_free(ctx) };
        }),
        0
    );
}

#[test]
fn full_session_is_leak_free() {
    let net = net_bytes(|| {
        let ctx = rm3d_context_new();
        let mut info = Rm3dPlayerInfo::default();
        for i in 0..32 {
            let x = f64::from(i) * 17.25 - 300.0;
            // SAFETY: live ctx, valid out pointer.
            let status =
                unsafe { rm3d_player_update(ctx, x, 70.0, -x, 12.0, -3.0, i % 3, &raw mut info) };
            assert_eq!(status, 0);
            // SAFETY: live ctx.
            let handle = unsafe { rm3d_context_describe(ctx) };
            assert!(!handle.is_null());
            // SAFETY: live handle; released exactly once below.
            unsafe {
                assert!(rm3d_bytes_len(handle) > 0);
                assert!(!rm3d_bytes_ptr(handle).is_null());
                rm3d_bytes_free(handle);
            }
        }
        let key = b"minecraft:the_end";
        // SAFETY: valid slice.
        let id = unsafe { rm3d_dimension_from_key(key.as_ptr(), key.len()) };
        assert_eq!(id, 2);
        // SAFETY: live ctx released exactly once.
        unsafe { rm3d_context_free(ctx) };
    });
    assert_eq!(net, 0);
}

#[test]
fn chunk_ingest_meshing_eviction_and_outliving_handle_are_leak_free() {
    // Pre-build wire payloads outside `net_bytes` so we measure strictly the FFI lifecycle.
    let payloads: Vec<Vec<u8>> = (0..6)
        .map(|i| {
            let chunk = ChunkData::new(
                Dimension::Overworld,
                ChunkPos::new(i, 0),
                vec![ChunkSection {
                    section_y: i,
                    voxels: SectionVoxels::Uniform(VoxelMaterial::solid(0xFF33_8844, 0)),
                    light: SectionLight::Dark,
                }],
            )
            .unwrap();
            encode_chunk_batch(&[chunk])
        })
        .collect();

    let net = net_bytes(|| {
        let ctx = rm3d_context_new_with_capacity(3);
        let mut kept_mesh = ptr::null_mut();

        for (i, packet) in payloads.iter().enumerate() {
            let cx = i32::try_from(i).unwrap();
            let mut ingested = 0u32;
            // SAFETY: live ctx, valid packet slice, writable out_ingested.
            let st = unsafe {
                rm3d_ingest_chunks(ctx, packet.as_ptr(), packet.len(), &raw mut ingested)
            };
            assert_eq!(st, 0);
            assert_eq!(ingested, 1);

            for lod in [0u8, 1u8, 2u8] {
                // SAFETY: live ctx.
                let mesh = unsafe { rm3d_build_chunk_mesh(ctx, 0, cx, 0, lod) };
                assert!(!mesh.is_null());
                // SAFETY: live mesh handle.
                unsafe {
                    assert!(rm3d_mesh_vertex_bytes_len(mesh) > 0);
                    assert!(rm3d_mesh_index_bytes_len(mesh) > 0);
                }
                if i == 0 && lod == 0 {
                    // Keep chunk 0's mesh handle alive across neighbour invalidation,
                    // LRU eviction, cache clear, AND context destruction!
                    kept_mesh = mesh;
                } else {
                    // SAFETY: release handle once.
                    unsafe { rm3d_mesh_free(mesh) };
                }
            }
        }

        let mut stats = Rm3dCacheStats::default();
        // SAFETY: live ctx and valid stats out pointer.
        let stats_rc = unsafe { rm3d_cache_stats(ctx, &raw mut stats) };
        assert_eq!(stats_rc, 0);
        assert_eq!(stats.cached_chunks, 3);
        assert_eq!(stats.chunk_evictions, 3);

        // Exercise resident listing, chunk removal, and player marker mesh inside leak check:
        // SAFETY: live ctx.
        let res_count = unsafe { rm3d_resident_chunk_count(ctx, 0) };
        assert_eq!(res_count, 3);
        let mut metas = [Rm3dChunkMeta::default(); 4];
        let mut written = 0u32;
        // SAFETY: live ctx and writable metas buffer.
        let copy_rc =
            unsafe { rm3d_copy_resident_chunks(ctx, 0, metas.as_mut_ptr(), 4, &raw mut written) };
        assert_eq!(copy_rc, 0);
        assert_eq!(written, 3);
        // SAFETY: live ctx.
        let rem_rc = unsafe { rm3d_remove_chunk(ctx, 0, metas[0].chunk_x, metas[0].chunk_z) };
        assert_eq!(rem_rc, 0);

        let marker = rm3d_build_player_marker();
        assert!(!marker.is_null());
        // SAFETY: release marker handle once.
        unsafe { rm3d_mesh_free(marker) };

        // SAFETY: live ctx.
        let clear_rc = unsafe { rm3d_cache_clear(ctx) };
        assert_eq!(clear_rc, 0);
        // SAFETY: release context BEFORE releasing the outliving mesh handle (`Arc<[u8]>`).
        unsafe { rm3d_context_free(ctx) };
        // SAFETY: kept_mesh is still valid and freeing it releases the last Arc reference.
        unsafe { rm3d_mesh_free(kept_mesh) };
    });
    assert_eq!(net, 0);
}

#[test]
fn error_paths_are_leak_free() {
    let net = net_bytes(|| {
        let ctx = rm3d_context_new();
        let mut info = Rm3dPlayerInfo::default();
        // SAFETY: live ctx; invalid arguments are rejected without side effects.
        unsafe {
            assert_ne!(
                rm3d_player_update(ctx, f64::NAN, 0.0, 0.0, 0.0, 0.0, 0, &raw mut info),
                0
            );
            assert_ne!(
                rm3d_player_update(ctx, 0.0, 0.0, 0.0, 0.0, 0.0, 9, &raw mut info),
                0
            );
            assert_ne!(
                rm3d_player_update(ctx, 0.0, 0.0, 0.0, 0.0, 0.0, 0, ptr::null_mut()),
                0
            );
            assert_ne!(
                rm3d_ingest_chunks(ctx, b"bad".as_ptr(), 3, ptr::null_mut()),
                0
            );
            assert!(rm3d_build_chunk_mesh(ctx, 0, 99, 99, 0).is_null());
            assert!(rm3d_context_describe(ctx).is_null());
            rm3d_context_free(ctx);
        }
    });
    assert_eq!(net, 0);
}
