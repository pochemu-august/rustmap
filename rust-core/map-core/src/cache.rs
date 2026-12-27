//! Bounded LRU chunk cache with automatic 4-neighbour dirty invalidation and mesh epochs.

use std::collections::{BTreeMap, BTreeSet};

use crate::chunk::ChunkData;
use crate::coords::ChunkPos;
use crate::dimension::Dimension;
use crate::surface::{SurfaceChunk, extract_surface};

/// Key uniquely identifying a chunk in a specific dimension.
pub type ChunkKey = (Dimension, ChunkPos);

/// Four cardinal neighbour surfaces around a center chunk (`north` = `z - 1`, `south` = `z + 1`,
/// `west` = `x - 1`, `east` = `x + 1`).
#[derive(Debug, Clone, Copy, Default)]
pub struct NeighborSurfaces<'a> {
    /// Chunk at `(x, z - 1)`.
    pub north: Option<&'a SurfaceChunk>,
    /// Chunk at `(x, z + 1)`.
    pub south: Option<&'a SurfaceChunk>,
    /// Chunk at `(x - 1, z)`.
    pub west: Option<&'a SurfaceChunk>,
    /// Chunk at `(x + 1, z)`.
    pub east: Option<&'a SurfaceChunk>,
}

/// Metadata for a cached chunk used by the GPU renderer to detect stale VRAM buffers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResidentChunk {
    /// Chunk coordinates.
    pub pos: ChunkPos,
    /// Monotonic epoch bumped whenever this chunk's own surface OR any cardinal neighbour changes.
    pub mesh_epoch: u64,
}

/// Diagnostic counters of a [`WorldCache`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CacheStats {
    /// Number of chunks currently held in memory.
    pub cached_chunks: usize,
    /// Number of chunks marked dirty (requiring mesh rebuild).
    pub dirty_chunks: usize,
    /// Successful [`WorldCache::get_surface`] lookups.
    pub hits: u64,
    /// Failed [`WorldCache::get_surface`] lookups.
    pub misses: u64,
    /// Total chunks evicted due to capacity limits.
    pub evictions: u64,
}

#[derive(Debug)]
struct Entry {
    data: ChunkData,
    surface: SurfaceChunk,
    revision: u64,
    mesh_epoch: u64,
    last_access: u64,
}

/// Outcome of inserting or updating a chunk in [`WorldCache`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpsertOutcome {
    /// Whether the visible surface changed (or the chunk was newly inserted).
    pub surface_changed: bool,
    /// Keys invalidated (need mesh drop/rebuild), including neighbours and any evicted chunk.
    pub invalidated: Vec<ChunkKey>,
    /// Key evicted to stay within `max_chunks`, if any.
    pub evicted: Option<ChunkKey>,
}

/// Bounded LRU store of decoded chunks and their pre-extracted top surfaces.
#[derive(Debug)]
pub struct WorldCache {
    max_chunks: usize,
    clock: u64,
    epoch_counter: u64,
    entries: BTreeMap<ChunkKey, Entry>,
    dirty: BTreeSet<ChunkKey>,
    hits: u64,
    misses: u64,
    evictions: u64,
}

impl WorldCache {
    /// Creates a cache bounded to at least `1` chunk.
    pub fn new(max_chunks: usize) -> Self {
        Self {
            max_chunks: max_chunks.max(1),
            clock: 0,
            epoch_counter: 0,
            entries: BTreeMap::new(),
            dirty: BTreeSet::new(),
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    /// Maximum number of chunks retained before LRU eviction kicks in.
    pub const fn max_chunks(&self) -> usize {
        self.max_chunks
    }

    /// Current cache statistics.
    pub fn stats(&self) -> CacheStats {
        CacheStats {
            cached_chunks: self.entries.len(),
            dirty_chunks: self.dirty.len(),
            hits: self.hits,
            misses: self.misses,
            evictions: self.evictions,
        }
    }

    fn next_tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    fn next_epoch(&mut self) -> u64 {
        self.epoch_counter += 1;
        self.epoch_counter
    }

    /// Inserts or replaces a chunk, extracting its surface and marking affected neighbours dirty.
    pub fn upsert(&mut self, chunk: ChunkData) -> UpsertOutcome {
        let key = (chunk.dimension(), chunk.pos());
        let new_surface = extract_surface(&chunk, None);
        let tick = self.next_tick();

        let mut invalidated = Vec::new();
        let surface_changed = if let Some(existing) = self.entries.get_mut(&key) {
            let changed = existing.surface != new_surface;
            existing.data = chunk;
            existing.surface = new_surface;
            existing.revision += 1;
            existing.last_access = tick;
            changed
        } else {
            let initial_epoch = self.next_epoch();
            self.entries.insert(
                key,
                Entry {
                    data: chunk,
                    surface: new_surface,
                    revision: 1,
                    mesh_epoch: initial_epoch,
                    last_access: tick,
                },
            );
            true
        };

        if surface_changed {
            self.mark_dirty_with_neighbors(key, &mut invalidated);
        }

        let mut evicted = None;
        if self.entries.len() > self.max_chunks
            && let Some((&lru_key, _)) = self.entries.iter().min_by_key(|(_, e)| e.last_access)
        {
            self.entries.remove(&lru_key);
            self.dirty.remove(&lru_key);
            self.evictions += 1;
            evicted = Some(lru_key);
            push_unique(&mut invalidated, lru_key);
            self.mark_loaded_neighbors_dirty(lru_key, &mut invalidated);
        }

        UpsertOutcome {
            surface_changed,
            invalidated,
            evicted,
        }
    }

    /// Removes `(dimension, pos)` if present, invalidating and bumping `mesh_epoch` on its
    /// loaded cardinal neighbours. Returns all invalidated keys (empty if absent).
    pub fn remove(&mut self, dimension: Dimension, pos: ChunkPos) -> Vec<ChunkKey> {
        let key = (dimension, pos);
        if self.entries.remove(&key).is_none() {
            return Vec::new();
        }
        self.dirty.remove(&key);
        let mut invalidated = vec![key];
        self.mark_loaded_neighbors_dirty(key, &mut invalidated);
        invalidated
    }

    /// Number of cached chunks belonging to `dimension`.
    pub fn resident_count(&self, dimension: Dimension) -> usize {
        self.dimension_range(dimension).count()
    }

    /// Returns all cached chunks in `dimension` ordered by [`ChunkPos`] along with their current
    /// [`ResidentChunk::mesh_epoch`].
    pub fn resident_chunks(&self, dimension: Dimension) -> Vec<ResidentChunk> {
        self.dimension_range(dimension)
            .map(|(&(_, pos), entry)| ResidentChunk {
                pos,
                mesh_epoch: entry.mesh_epoch,
            })
            .collect()
    }

    fn dimension_range(
        &self,
        dimension: Dimension,
    ) -> std::collections::btree_map::Range<'_, ChunkKey, Entry> {
        let min = (dimension, ChunkPos::new(i32::MIN, i32::MIN));
        let max = (dimension, ChunkPos::new(i32::MAX, i32::MAX));
        self.entries.range(min..=max)
    }

    /// Looks up a chunk surface, updating its LRU timestamp and hit/miss counters.
    pub fn get_surface(&mut self, dimension: Dimension, pos: ChunkPos) -> Option<&SurfaceChunk> {
        let key = (dimension, pos);
        if self.entries.contains_key(&key) {
            let tick = self.next_tick();
            self.hits += 1;
            let entry = self.entries.get_mut(&key)?;
            entry.last_access = tick;
            Some(&entry.surface)
        } else {
            self.misses += 1;
            None
        }
    }

    /// Borrows a chunk surface without mutating LRU order or hit/miss statistics.
    pub fn peek_surface(&self, dimension: Dimension, pos: ChunkPos) -> Option<&SurfaceChunk> {
        self.entries.get(&(dimension, pos)).map(|e| &e.surface)
    }

    /// Borrows the raw decoded [`ChunkData`] without mutating LRU order.
    pub fn peek_chunk(&self, dimension: Dimension, pos: ChunkPos) -> Option<&ChunkData> {
        self.entries.get(&(dimension, pos)).map(|e| &e.data)
    }

    /// Monotonic revision number of a cached chunk (`>= 1`), or `None` if absent.
    pub fn revision(&self, dimension: Dimension, pos: ChunkPos) -> Option<u64> {
        self.entries.get(&(dimension, pos)).map(|e| e.revision)
    }

    /// Current `mesh_epoch` of a cached chunk (`>= 1`), or `None` if absent.
    pub fn mesh_epoch(&self, dimension: Dimension, pos: ChunkPos) -> Option<u64> {
        self.entries.get(&(dimension, pos)).map(|e| e.mesh_epoch)
    }

    /// Gathers the four cardinal neighbour surfaces currently present in the cache.
    pub fn neighbors(&self, dimension: Dimension, pos: ChunkPos) -> NeighborSurfaces<'_> {
        NeighborSurfaces {
            north: self.peek_surface(dimension, ChunkPos::new(pos.x, pos.z - 1)),
            south: self.peek_surface(dimension, ChunkPos::new(pos.x, pos.z + 1)),
            west: self.peek_surface(dimension, ChunkPos::new(pos.x - 1, pos.z)),
            east: self.peek_surface(dimension, ChunkPos::new(pos.x + 1, pos.z)),
        }
    }

    /// Whether `(dimension, pos)` is currently marked dirty.
    pub fn is_dirty(&self, dimension: Dimension, pos: ChunkPos) -> bool {
        self.dirty.contains(&(dimension, pos))
    }

    /// Clears the dirty flag for `(dimension, pos)`, returning `true` if it was dirty.
    pub fn clear_dirty(&mut self, dimension: Dimension, pos: ChunkPos) -> bool {
        self.dirty.remove(&(dimension, pos))
    }

    /// Drops all cached chunks, dirty flags, and resets counters.
    pub fn clear(&mut self) {
        self.clock = 0;
        self.epoch_counter = 0;
        self.entries.clear();
        self.dirty.clear();
        self.hits = 0;
        self.misses = 0;
        self.evictions = 0;
    }

    fn bump_epoch_and_dirty(&mut self, key: ChunkKey, invalidated: &mut Vec<ChunkKey>) {
        if self.entries.contains_key(&key) {
            let epoch = self.next_epoch();
            if let Some(entry) = self.entries.get_mut(&key) {
                entry.mesh_epoch = epoch;
            }
            self.dirty.insert(key);
            push_unique(invalidated, key);
        }
    }

    fn mark_dirty_with_neighbors(&mut self, key: ChunkKey, invalidated: &mut Vec<ChunkKey>) {
        self.bump_epoch_and_dirty(key, invalidated);
        self.mark_loaded_neighbors_dirty(key, invalidated);
    }

    fn mark_loaded_neighbors_dirty(&mut self, key: ChunkKey, invalidated: &mut Vec<ChunkKey>) {
        let (dim, pos) = key;
        let neighbors = [
            ChunkPos::new(pos.x, pos.z - 1),
            ChunkPos::new(pos.x, pos.z + 1),
            ChunkPos::new(pos.x - 1, pos.z),
            ChunkPos::new(pos.x + 1, pos.z),
        ];
        for npos in neighbors {
            self.bump_epoch_and_dirty((dim, npos), invalidated);
        }
    }
}

fn push_unique(vec: &mut Vec<ChunkKey>, key: ChunkKey) {
    if !vec.contains(&key) {
        vec.push(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::{ChunkSection, SectionLight, SectionVoxels, VoxelMaterial};

    fn solid_chunk(dim: Dimension, x: i32, z: i32, sec_y: i32, rgba: u32) -> ChunkData {
        ChunkData::new(
            dim,
            ChunkPos::new(x, z),
            vec![ChunkSection {
                section_y: sec_y,
                voxels: SectionVoxels::Uniform(VoxelMaterial::solid(rgba, 0)),
                light: SectionLight::Dark,
            }],
        )
        .unwrap()
    }

    #[test]
    fn clamps_zero_capacity_to_one_and_preserves_positive_capacity() {
        assert_eq!(WorldCache::new(0).max_chunks(), 1);
        assert_eq!(WorldCache::new(32).max_chunks(), 32);
    }

    #[test]
    fn invalidates_all_four_cardinal_neighbors_and_bumps_mesh_epochs() {
        let mut cache = WorldCache::new(16);
        let dim = Dimension::Overworld;
        for (x, z) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
            cache.upsert(solid_chunk(dim, x, z, 0, 0xFF11_1111));
            assert!(cache.clear_dirty(dim, ChunkPos::new(x, z)));
        }
        let north_epoch_before = cache.mesh_epoch(dim, ChunkPos::new(0, -1)).unwrap();

        let out = cache.upsert(solid_chunk(dim, 0, 0, 0, 0xFF22_2222));
        assert!(out.surface_changed);
        assert_eq!(out.evicted, None);
        assert_eq!(out.invalidated.len(), 5);
        let north_epoch_after = cache.mesh_epoch(dim, ChunkPos::new(0, -1)).unwrap();
        assert!(north_epoch_after > north_epoch_before);

        for (x, z) in [(0, 0), (0, -1), (0, 1), (-1, 0), (1, 0)] {
            assert!(cache.is_dirty(dim, ChunkPos::new(x, z)), "({x}, {z})");
            assert!(cache.clear_dirty(dim, ChunkPos::new(x, z)));
            assert!(!cache.clear_dirty(dim, ChunkPos::new(x, z)));
        }

        // Identical surface re-insert does NOT bump mesh_epoch!
        let center_epoch = cache.mesh_epoch(dim, ChunkPos::new(0, 0)).unwrap();
        let same = cache.upsert(solid_chunk(dim, 0, 0, 0, 0xFF22_2222));
        assert!(!same.surface_changed);
        assert_eq!(same.invalidated, Vec::<ChunkKey>::new());
        assert_eq!(
            cache.mesh_epoch(dim, ChunkPos::new(0, 0)),
            Some(center_epoch)
        );
        assert_eq!(cache.revision(dim, ChunkPos::new(0, 0)), Some(2));
        assert!(cache.peek_chunk(dim, ChunkPos::new(0, 0)).is_some());

        let nb = cache.neighbors(dim, ChunkPos::new(0, 0));
        assert_eq!(nb.north.unwrap().pos(), ChunkPos::new(0, -1));
        assert_eq!(nb.south.unwrap().pos(), ChunkPos::new(0, 1));
        assert_eq!(nb.west.unwrap().pos(), ChunkPos::new(-1, 0));
        assert_eq!(nb.east.unwrap().pos(), ChunkPos::new(1, 0));
    }

    #[test]
    fn resident_listing_filters_by_dimension_and_remove_updates_neighbors() {
        let mut cache = WorldCache::new(16);
        cache.upsert(solid_chunk(Dimension::Overworld, 0, 0, 0, 1));
        cache.upsert(solid_chunk(Dimension::Overworld, 1, 0, 0, 2));
        cache.upsert(solid_chunk(Dimension::Nether, 5, 5, 0, 3));

        assert_eq!(cache.resident_count(Dimension::Overworld), 2);
        assert_eq!(cache.resident_count(Dimension::Nether), 1);
        assert_eq!(cache.resident_count(Dimension::End), 0);

        let ow = cache.resident_chunks(Dimension::Overworld);
        assert_eq!(ow.len(), 2);
        assert_eq!(ow[0].pos, ChunkPos::new(0, 0));
        assert_eq!(ow[1].pos, ChunkPos::new(1, 0));

        cache.clear_dirty(Dimension::Overworld, ChunkPos::new(0, 0));
        let epoch_00 = cache
            .mesh_epoch(Dimension::Overworld, ChunkPos::new(0, 0))
            .unwrap();

        // Removing absent chunk returns empty Vec.
        assert_eq!(
            cache.remove(Dimension::Overworld, ChunkPos::new(9, 9)),
            Vec::<ChunkKey>::new()
        );

        // Removing (1, 0) invalidates (1, 0) and its West neighbour (0, 0), bumping (0, 0)'s epoch!
        let inv = cache.remove(Dimension::Overworld, ChunkPos::new(1, 0));
        assert_eq!(inv.len(), 2);
        assert_eq!(cache.resident_count(Dimension::Overworld), 1);
        assert!(cache.is_dirty(Dimension::Overworld, ChunkPos::new(0, 0)));
        assert!(
            cache
                .mesh_epoch(Dimension::Overworld, ChunkPos::new(0, 0))
                .unwrap()
                > epoch_00
        );
    }

    #[test]
    fn lru_eviction_respects_get_surface_access_and_dirties_remaining_neighbor() {
        let mut cache = WorldCache::new(2);
        let dim = Dimension::Overworld;
        cache.upsert(solid_chunk(dim, 0, 0, 0, 1));
        cache.upsert(solid_chunk(dim, 1, 0, 0, 2));
        cache.clear_dirty(dim, ChunkPos::new(0, 0));
        cache.clear_dirty(dim, ChunkPos::new(1, 0));

        assert!(cache.get_surface(dim, ChunkPos::new(0, 0)).is_some());
        assert!(cache.get_surface(dim, ChunkPos::new(9, 9)).is_none());

        let out = cache.upsert(solid_chunk(dim, 0, 1, 0, 3));
        assert_eq!(out.evicted, Some((dim, ChunkPos::new(1, 0))));
        assert!(cache.peek_surface(dim, ChunkPos::new(1, 0)).is_none());
        assert!(!cache.is_dirty(dim, ChunkPos::new(1, 0)));
        assert!(cache.is_dirty(dim, ChunkPos::new(0, 0)));
        assert!(cache.is_dirty(dim, ChunkPos::new(0, 1)));

        let stats = cache.stats();
        assert_eq!(stats.cached_chunks, 2);
        assert_eq!(stats.hits, 1);
        assert_eq!(stats.misses, 1);
        assert_eq!(stats.evictions, 1);

        cache.clear();
        assert_eq!(cache.stats(), CacheStats::default());
    }
}
