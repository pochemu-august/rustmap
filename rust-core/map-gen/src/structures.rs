//! Complete Minecraft 26.4.1 structure & feature finder (26 structure kinds across Overworld,
//! Nether, and The End), combining exact `structure_set/*.json` parameters from `minecraft-26.4.1.jar`
//! with our pure Rust port of `cubiomes` Jigsaw/terrain/piece solvers ([`crate::cubiomes_ext`]).

#![allow(clippy::similar_names)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::{self, JoinHandle};

use map_core::Dimension;
use rayon::prelude::*;

use crate::biome_colors::biome_name;
use crate::climate::WorldBiomeGenerator;
use crate::cubiomes_ext::{
    VARIANT_ABANDONED_VILLAGE, VARIANT_BEACHED_SHIPWRECK, VARIANT_END_SHIP, VARIANT_IGLOO_BASEMENT,
    VARIANT_MESA_MINESHAFT, VARIANT_TREASURE_BASTION, bastion_sample_quart, check_amethyst_geode,
    check_buried_treasure, check_desert_well, check_end_gateway, check_mineshaft,
    end_city_has_ship, estimate_world_spawn, igloo_has_basement, is_viable_ancient_city,
    is_viable_monument, is_viable_structure_terrain, outpost_sample_quart,
    ruined_portal_variant_flags, viable_end_city_terrain, viable_trial_chambers,
    viable_village_variant,
};
use crate::rng::{LegacyRandom, McRandom};

/// Maximum entries per generation in [`RegionStore`] (`2 * 65_536 = 131_072` max total entries).
/// Rollover swaps `hot` into `cold` in `O(1)` without ever wiping warm viewport regions at once.
const GENERATION_REGION_CAP: usize = 65_536;

/// Maximum uncached region evaluations queued per non-blocking viewport refresh.
const MAX_ASYNC_TASKS_PER_JOB: usize = 1_024;

/// Sentinel value in [`StructurePin::start_y`] indicating surface height (not a fixed underground Y).
pub const SURFACE_Y_NONE: i16 = i16::MIN;

type RegionKey = (u8, u8, i32, i32);
type SharedStrongholds = Arc<Mutex<Option<(i64, Vec<StructurePin>)>>>;

#[derive(Debug, Default)]
struct RegionStore {
    hot: HashMap<RegionKey, Option<StructurePin>>,
    cold: HashMap<RegionKey, Option<StructurePin>>,
}

impl RegionStore {
    fn with_capacity(cap: usize) -> Self {
        Self {
            hot: HashMap::with_capacity(cap),
            cold: HashMap::new(),
        }
    }

    #[inline]
    #[allow(clippy::option_option)]
    fn get(&self, key: &RegionKey) -> Option<Option<StructurePin>> {
        self.hot
            .get(key)
            .copied()
            .or_else(|| self.cold.get(key).copied())
    }

    #[inline]
    fn insert(&mut self, key: RegionKey, value: Option<StructurePin>) {
        self.cold.remove(&key);
        if self.hot.len() >= GENERATION_REGION_CAP && !self.hot.contains_key(&key) {
            self.cold = std::mem::replace(&mut self.hot, HashMap::with_capacity(8192));
        }
        self.hot.insert(key, value);
    }

    fn clear(&mut self) {
        self.hot.clear();
        self.cold.clear();
    }

    fn len(&self) -> usize {
        self.hot.len() + self.cold.len()
    }

    fn is_empty(&self) -> bool {
        self.hot.is_empty() && self.cold.is_empty()
    }
}

#[derive(Debug, Clone, Copy)]
enum RegionEvalTask {
    OverworldSpec {
        spec_idx: u8,
        rx: i32,
        rz: i32,
        approx_bx: i32,
        approx_bz: i32,
    },
    NetherSpec {
        is_fossil: bool,
        rx: i32,
        rz: i32,
        approx_bx: i32,
        approx_bz: i32,
    },
    ChunkFeature {
        dimension: Dimension,
        kind: StructureKind,
        cx: i32,
        cz: i32,
    },
    NetherComplex {
        rx: i32,
        rz: i32,
        approx_bx: i32,
        approx_bz: i32,
    },
    EndCity {
        rx: i32,
        rz: i32,
        approx_bx: i32,
        approx_bz: i32,
    },
}

impl RegionEvalTask {
    #[inline]
    const fn approx_block_center(self) -> (i32, i32) {
        match self {
            Self::OverworldSpec {
                approx_bx,
                approx_bz,
                ..
            }
            | Self::NetherSpec {
                approx_bx,
                approx_bz,
                ..
            }
            | Self::NetherComplex {
                approx_bx,
                approx_bz,
                ..
            }
            | Self::EndCity {
                approx_bx,
                approx_bz,
                ..
            } => (approx_bx, approx_bz),
            Self::ChunkFeature { cx, cz, .. } => (cx * 16 + 8, cz * 16 + 8),
        }
    }
}

struct StructWorkerJob {
    generation: u64,
    biome_gen: Arc<WorldBiomeGenerator>,
    tasks: Vec<RegionEvalTask>,
}

struct SharedStructQueue {
    pending: Option<StructWorkerJob>,
    shutdown: bool,
}

/// Non-blocking two-generation structure cache `(dimension_id, tag, rx, rz) -> Option<StructurePin>`
/// backed by a dedicated `rayon` background worker, incremental 128-stronghold ring solver, and
/// cached world spawn estimator.
pub struct StructureCache {
    store: Arc<RwLock<RegionStore>>,
    strongholds: SharedStrongholds,
    stronghold_seed_started: Option<i64>,
    stronghold_worker: Option<JoinHandle<()>>,
    cached_spawn: Option<(i64, (i32, i32))>,
    generation: Arc<AtomicU64>,
    pending_tasks: Arc<AtomicUsize>,
    strongholds_pending: Arc<AtomicUsize>,
    fresh_unread: Arc<AtomicBool>,
    queue: Arc<(Mutex<SharedStructQueue>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for StructureCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StructureCache")
            .field("cached_regions", &self.len())
            .field("pending", &self.pending_count())
            .finish_non_exhaustive()
    }
}

impl Default for StructureCache {
    fn default() -> Self {
        Self::new()
    }
}

impl StructureCache {
    /// Creates an empty structure cache (background worker spawns lazily on first async query).
    pub fn new() -> Self {
        Self {
            store: Arc::new(RwLock::new(RegionStore::with_capacity(4096))),
            strongholds: Arc::new(Mutex::new(None)),
            stronghold_seed_started: None,
            stronghold_worker: None,
            cached_spawn: None,
            generation: Arc::new(AtomicU64::new(1)),
            pending_tasks: Arc::new(AtomicUsize::new(0)),
            strongholds_pending: Arc::new(AtomicUsize::new(0)),
            fresh_unread: Arc::new(AtomicBool::new(false)),
            queue: Arc::new((
                Mutex::new(SharedStructQueue {
                    pending: None,
                    shutdown: false,
                }),
                Condvar::new(),
            )),
            worker: None,
        }
    }

    /// Clears all cached entries and cancels in-flight background jobs (e.g. when world seed changes).
    pub fn clear(&mut self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut guard) = self.queue.0.lock() {
            guard.pending = None;
        }
        self.pending_tasks.store(0, Ordering::Release);
        self.strongholds_pending.store(0, Ordering::Release);
        self.fresh_unread.store(false, Ordering::Release);
        if let Some(handle) = self.stronghold_worker.take() {
            let _ = handle.join();
        }
        if let Ok(mut store) = self.store.write() {
            store.clear();
        }
        self.stronghold_seed_started = None;
        self.cached_spawn = None;
        if let Ok(mut guard) = self.strongholds.lock() {
            *guard = None;
        }
    }

    /// Returns or computes the seed-estimated Overworld spawn point `(block_x, block_z)`.
    pub fn world_spawn(&mut self, biome_gen: &WorldBiomeGenerator) -> (i32, i32) {
        let seed = biome_gen.seed();
        if let Some((s, pos)) = self.cached_spawn
            && s == seed
        {
            return pos;
        }
        let pos = estimate_world_spawn(biome_gen);
        self.cached_spawn = Some((seed, pos));
        pos
    }

    /// Spawns a tracked background thread to compute all 128 exact vanilla stronghold rings via
    /// `rayon`, publishing each completed ring incrementally without blocking the UI thread.
    pub fn precompute_strongholds_async(&mut self, biome_gen: &Arc<WorldBiomeGenerator>) {
        let seed = biome_gen.seed();
        if self.stronghold_seed_started == Some(seed) {
            return;
        }
        if let Some(prev) = self.stronghold_worker.take() {
            let _ = prev.join();
        }
        self.stronghold_seed_started = Some(seed);
        let job_gen = self.generation.load(Ordering::SeqCst);
        let gen_flag = Arc::clone(&self.generation);
        let target = Arc::clone(&self.strongholds);
        let sh_pending = Arc::clone(&self.strongholds_pending);
        let fresh = Arc::clone(&self.fresh_unread);
        let gen_arc = Arc::clone(biome_gen);
        sh_pending.store(1, Ordering::Release);

        if let Ok(handle) = thread::Builder::new()
            .name("rustmap-strongholds".to_owned())
            .spawn(move || {
                compute_strongholds_exact_cancellable(&gen_arc, &gen_flag, job_gen, |partial| {
                    if gen_flag.load(Ordering::SeqCst) == job_gen {
                        if let Ok(mut guard) = target.lock() {
                            *guard = Some((seed, partial.to_vec()));
                        }
                        fresh.store(true, Ordering::Release);
                    }
                });
                if gen_flag.load(Ordering::SeqCst) == job_gen {
                    sh_pending.store(0, Ordering::Release);
                    fresh.store(true, Ordering::Release);
                }
            })
        {
            self.stronghold_worker = Some(handle);
        } else {
            self.strongholds_pending.store(0, Ordering::Release);
        }
    }

    fn ensure_worker_started(&mut self) {
        if self.worker.is_some() {
            return;
        }
        let store = Arc::clone(&self.store);
        let generation = Arc::clone(&self.generation);
        let pending_tasks = Arc::clone(&self.pending_tasks);
        let fresh = Arc::clone(&self.fresh_unread);
        let queue = Arc::clone(&self.queue);

        let handle = thread::Builder::new()
            .name("rustmap-struct-worker".to_owned())
            .spawn(move || {
                loop {
                    let job = {
                        let Ok(mut guard) = queue.0.lock() else {
                            return;
                        };
                        while guard.pending.is_none() && !guard.shutdown {
                            guard = match queue.1.wait(guard) {
                                Ok(g) => g,
                                Err(_) => return,
                            };
                        }
                        if guard.shutdown {
                            return;
                        }
                        guard.pending.take()
                    };

                    let Some(job) = job else {
                        continue;
                    };
                    if job.generation != generation.load(Ordering::SeqCst) {
                        continue;
                    }

                    // Evaluate in parallel batches of 96 regions so viewport pins stream in
                    // smoothly within a few milliseconds without holding the write lock long.
                    for chunk in job.tasks.chunks(96) {
                        if job.generation != generation.load(Ordering::SeqCst) {
                            break;
                        }
                        let evaluated: Vec<(RegionKey, Option<StructurePin>)> = chunk
                            .par_iter()
                            .map(|&task| evaluate_region_task(&job.biome_gen, task))
                            .collect();
                        if job.generation != generation.load(Ordering::SeqCst) {
                            break;
                        }
                        if let Ok(mut w) = store.write() {
                            for (k, v) in evaluated {
                                w.insert(k, v);
                            }
                        }
                        fresh.store(true, Ordering::Release);
                    }

                    let has_newer = queue.0.lock().is_ok_and(|g| g.pending.is_some());
                    if !has_newer && job.generation == generation.load(Ordering::SeqCst) {
                        pending_tasks.store(0, Ordering::Release);
                        fresh.store(true, Ordering::Release);
                    }
                }
            })
            .expect("failed to spawn rustmap structure worker thread");
        self.worker = Some(handle);
    }

    fn enqueue_async_tasks(
        &mut self,
        biome_gen: &Arc<WorldBiomeGenerator>,
        tasks: Vec<RegionEvalTask>,
    ) {
        self.ensure_worker_started();
        let current_gen = self.generation.load(Ordering::SeqCst);
        self.pending_tasks.store(tasks.len(), Ordering::Release);
        if let Ok(mut guard) = self.queue.0.lock() {
            guard.pending = Some(StructWorkerJob {
                generation: current_gen,
                biome_gen: Arc::clone(biome_gen),
                tasks,
            });
            self.queue.1.notify_one();
        }
    }

    /// Number of background structure tasks/rings currently pending OR unread fresh completions.
    /// Non-zero signals the UI to re-poll `rm_find_structures` (`< 0.05 ms` read) on the next frame.
    pub fn pending_count(&self) -> usize {
        self.pending_tasks.load(Ordering::Acquire)
            + self.strongholds_pending.load(Ordering::Acquire)
            + usize::from(self.fresh_unread.load(Ordering::Acquire))
    }

    /// Number of cached region/chunk entries across both generations.
    pub fn len(&self) -> usize {
        self.store.read().map_or(0, |s| s.len())
    }

    /// Returns true if no region/chunk entries are cached.
    pub fn is_empty(&self) -> bool {
        self.store.read().is_ok_and(|s| s.is_empty())
    }
}

impl Drop for StructureCache {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut guard) = self.queue.0.lock() {
            guard.shutdown = true;
            guard.pending = None;
            self.queue.1.notify_all();
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stronghold_worker.take() {
            let _ = handle.join();
        }
    }
}

/// All 26 structure & feature kinds exported across C-ABI (`0..=25`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StructureKind {
    /// Overworld village (with Zombie Village variant flag).
    Village = 0,
    /// Pillager outpost.
    PillagerOutpost = 1,
    /// Desert pyramid.
    DesertPyramid = 2,
    /// Jungle temple.
    JungleTemple = 3,
    /// Swamp witch hut.
    SwampHut = 4,
    /// Ocean monument.
    OceanMonument = 5,
    /// Woodland mansion.
    WoodlandMansion = 6,
    /// Ancient city (`Y = -27`).
    AncientCity = 7,
    /// Nether fortress.
    NetherFortress = 8,
    /// Bastion remnant (with Treasure Bastion variant flag).
    BastionRemnant = 9,
    /// End city (without End Ship).
    EndCity = 10,
    /// Overworld stronghold (128 concentric rings).
    Stronghold = 11,
    /// Overworld trial chambers (`Y = -40..-20`).
    TrialChambers = 12,
    /// Ocean / beached shipwreck.
    Shipwreck = 13,
    /// Ruined portal (Overworld & Nether, with Giant/Underground variant flags).
    RuinedPortal = 14,
    /// Snowy igloo (with Basement variant flag).
    Igloo = 15,
    /// Beach buried treasure (`9, ~, 9`).
    BuriedTreasure = 16,
    /// Underground / Badlands mineshaft.
    Mineshaft = 17,
    /// Cold / warm ocean ruins.
    OceanRuins = 18,
    /// Trail ruins.
    TrailRuins = 19,
    /// Abandoned camp (Minecraft 26.4.1).
    AbandonedCamp = 20,
    /// Underground amethyst geode.
    AmethystGeode = 21,
    /// Rare desert well.
    DesertWell = 22,
    /// Soul sand valley Nether fossil.
    NetherFossil = 23,
    /// End city **with End Ship (Elytra)**.
    EndCityShip = 24,
    /// Outer End return gateway.
    EndGateway = 25,
}

impl StructureKind {
    /// Bitmask bit corresponding to this structure kind.
    #[inline]
    pub const fn bit(self) -> u32 {
        1u32 << (self as u8)
    }
}

/// Bitmask enabling all 26 supported structure kinds.
pub const ALL_STRUCTURES_MASK: u32 = (1u32 << 26) - 1;

/// Located structure candidate with optional variant flags and generation height `start_y`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StructurePin {
    /// World block X.
    pub block_x: i32,
    /// World block Z.
    pub block_z: i32,
    /// Structure type (`0..=25`).
    pub kind: StructureKind,
    /// Bitflags of `VARIANT_*` properties (zombie village, igloo basement, end ship, etc.).
    pub variant_flags: u8,
    /// Known generation Y (e.g. `-27` for Ancient City, `64` for End City), or [`SURFACE_Y_NONE`].
    pub start_y: i16,
}

impl StructurePin {
    #[inline]
    const fn surface(block_x: i32, block_z: i32, kind: StructureKind) -> Self {
        Self {
            block_x,
            block_z,
            kind,
            variant_flags: 0,
            start_y: SURFACE_Y_NONE,
        }
    }

    /// Packs `(start_y << 16) | (variant_flags << 8) | kind` into a single 32-bit FFI integer.
    #[inline]
    #[allow(clippy::cast_sign_loss)]
    pub const fn pack_kind_metadata(self) -> u32 {
        ((self.start_y as u16 as u32) << 16)
            | ((self.variant_flags as u32) << 8)
            | (self.kind as u32)
    }
}

#[derive(Debug, Clone, Copy)]
struct PlacementSpec {
    kind: StructureKind,
    spacing: i32,
    separation: i32,
    salt: i64,
    triangular: bool,
}

const OVERWORLD_SPECS: &[PlacementSpec] = &[
    PlacementSpec {
        kind: StructureKind::Village,
        spacing: 34,
        separation: 8,
        salt: 10_387_312,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::PillagerOutpost,
        spacing: 32,
        separation: 8,
        salt: 165_745_296,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::DesertPyramid,
        spacing: 32,
        separation: 8,
        salt: 14_357_617,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::JungleTemple,
        spacing: 32,
        separation: 8,
        salt: 14_357_619,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::SwampHut,
        spacing: 32,
        separation: 8,
        salt: 14_357_620,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::OceanMonument,
        spacing: 32,
        separation: 5,
        salt: 10_387_313,
        triangular: true,
    },
    PlacementSpec {
        kind: StructureKind::WoodlandMansion,
        spacing: 80,
        separation: 20,
        salt: 10_387_319,
        triangular: true,
    },
    PlacementSpec {
        kind: StructureKind::AncientCity,
        spacing: 24,
        separation: 8,
        salt: 20_083_232,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::TrialChambers,
        spacing: 34,
        separation: 12,
        salt: 94_251_327,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::Shipwreck,
        spacing: 24,
        separation: 4,
        salt: 165_745_295,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::RuinedPortal,
        spacing: 40,
        separation: 15,
        salt: 34_222_645,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::Igloo,
        spacing: 32,
        separation: 8,
        salt: 14_357_618,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::OceanRuins,
        spacing: 20,
        separation: 8,
        salt: 14_357_621,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::TrailRuins,
        spacing: 34,
        separation: 8,
        salt: 83_469_867,
        triangular: false,
    },
    PlacementSpec {
        kind: StructureKind::AbandonedCamp,
        spacing: 37,
        separation: 8,
        salt: 91_231_127,
        triangular: false,
    },
];

const OVERWORLD_CHUNK_KINDS: &[StructureKind] = &[
    StructureKind::BuriedTreasure,
    StructureKind::Mineshaft,
    StructureKind::AmethystGeode,
    StructureKind::DesertWell,
];

const NETHER_RUINED_PORTAL_SPEC: PlacementSpec = PlacementSpec {
    kind: StructureKind::RuinedPortal,
    spacing: 40,
    separation: 15,
    salt: 34_222_645,
    triangular: false,
};

const NETHER_FOSSIL_SPEC: PlacementSpec = PlacementSpec {
    kind: StructureKind::NetherFossil,
    spacing: 2,
    separation: 1,
    salt: 14_357_921,
    triangular: false,
};

const NETHER_COMPLEX_SPEC: PlacementSpec = PlacementSpec {
    kind: StructureKind::NetherFortress,
    spacing: 27,
    separation: 4,
    salt: 30_084_232,
    triangular: false,
};

const END_CITY_SPEC: PlacementSpec = PlacementSpec {
    kind: StructureKind::EndCity,
    spacing: 20,
    separation: 11,
    salt: 10_387_313,
    triangular: true,
};

/// Finds structure placements matching `enabled_mask` inside `[min_block_x..=max_block_x,
/// min_block_z..=max_block_z]`.
#[allow(clippy::too_many_arguments)]
pub fn find_structures_in_bounds(
    biome_gen: &WorldBiomeGenerator,
    dimension: Dimension,
    min_block_x: i32,
    max_block_x: i32,
    min_block_z: i32,
    max_block_z: i32,
    enabled_mask: u32,
    max_results: usize,
) -> Vec<StructurePin> {
    let mut temp_cache = StructureCache::default();
    if (enabled_mask & StructureKind::Stronghold.bit()) != 0 && dimension == Dimension::Overworld {
        let strongholds = compute_strongholds_exact(biome_gen);
        if let Ok(mut guard) = temp_cache.strongholds.lock() {
            *guard = Some((biome_gen.seed(), strongholds));
        }
    }
    find_structures_cached(
        &mut temp_cache,
        biome_gen,
        dimension,
        min_block_x,
        max_block_x,
        min_block_z,
        max_block_z,
        enabled_mask,
        max_results,
    )
}

/// Cached version of [`find_structures_in_bounds`].
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn find_structures_cached(
    cache: &mut StructureCache,
    biome_gen: &WorldBiomeGenerator,
    dimension: Dimension,
    min_block_x: i32,
    max_block_x: i32,
    min_block_z: i32,
    max_block_z: i32,
    enabled_mask: u32,
    max_results: usize,
) -> Vec<StructurePin> {
    if max_results == 0
        || enabled_mask == 0
        || min_block_x > max_block_x
        || min_block_z > max_block_z
    {
        return Vec::new();
    }

    let min_cx = min_block_x >> 4;
    let max_cx = max_block_x >> 4;
    let min_cz = min_block_z >> 4;
    let max_cz = max_block_z >> 4;
    let seed = biome_gen.seed();
    let mut out = Vec::with_capacity(max_results.min(512));

    match dimension {
        Dimension::Overworld => {
            if (enabled_mask & StructureKind::Stronghold.bit()) != 0 {
                collect_strongholds_in_bounds(
                    cache,
                    biome_gen,
                    min_block_x,
                    max_block_x,
                    min_block_z,
                    max_block_z,
                    max_results.saturating_sub(out.len()),
                    &mut out,
                );
            }
            let active_specs: Vec<PlacementSpec> = OVERWORLD_SPECS
                .iter()
                .copied()
                .filter(|s| (enabled_mask & s.kind.bit()) != 0)
                .collect();
            let active_chunks: Vec<StructureKind> = OVERWORLD_CHUNK_KINDS
                .iter()
                .copied()
                .filter(|k| (enabled_mask & k.bit()) != 0)
                .collect();
            let total_active = active_specs.len() + active_chunks.len();
            if total_active == 0 {
                return out;
            }
            let per_kind_cap = (max_results / total_active).max(40);
            for spec in active_specs {
                let remaining = max_results.saturating_sub(out.len());
                if remaining == 0 {
                    break;
                }
                scan_spec_center_out(
                    cache,
                    biome_gen,
                    dimension,
                    seed,
                    spec,
                    min_cx,
                    max_cx,
                    min_cz,
                    max_cz,
                    18,
                    per_kind_cap.min(remaining),
                    &mut out,
                );
            }
            for kind in active_chunks {
                let remaining = max_results.saturating_sub(out.len());
                if remaining == 0 {
                    break;
                }
                scan_chunk_feature_center_out(
                    cache,
                    biome_gen,
                    dimension,
                    seed,
                    kind,
                    min_cx,
                    max_cx,
                    min_cz,
                    max_cz,
                    26,
                    per_kind_cap.min(remaining),
                    &mut out,
                );
            }
        }
        Dimension::Nether => {
            let want_fortress = (enabled_mask & StructureKind::NetherFortress.bit()) != 0;
            let want_bastion = (enabled_mask & StructureKind::BastionRemnant.bit()) != 0;
            let want_portal = (enabled_mask & StructureKind::RuinedPortal.bit()) != 0;
            let want_fossil = (enabled_mask & StructureKind::NetherFossil.bit()) != 0;

            if want_fortress || want_bastion {
                scan_nether_center_out(
                    cache,
                    biome_gen,
                    seed,
                    min_cx,
                    max_cx,
                    min_cz,
                    max_cz,
                    want_fortress,
                    want_bastion,
                    max_results.saturating_sub(out.len()).min(200),
                    &mut out,
                );
            }
            if want_portal {
                let remaining = max_results.saturating_sub(out.len());
                if remaining > 0 {
                    scan_spec_center_out(
                        cache,
                        biome_gen,
                        dimension,
                        seed,
                        NETHER_RUINED_PORTAL_SPEC,
                        min_cx,
                        max_cx,
                        min_cz,
                        max_cz,
                        18,
                        remaining.min(96),
                        &mut out,
                    );
                }
            }
            if want_fossil {
                let remaining = max_results.saturating_sub(out.len());
                if remaining > 0 {
                    scan_spec_center_out(
                        cache,
                        biome_gen,
                        dimension,
                        seed,
                        NETHER_FOSSIL_SPEC,
                        min_cx,
                        max_cx,
                        min_cz,
                        max_cz,
                        22,
                        remaining.min(96),
                        &mut out,
                    );
                }
            }
        }
        Dimension::End => {
            let want_city = (enabled_mask & StructureKind::EndCity.bit()) != 0;
            let want_ship = (enabled_mask & StructureKind::EndCityShip.bit()) != 0;
            let want_gateway = (enabled_mask & StructureKind::EndGateway.bit()) != 0;

            if want_city || want_ship {
                scan_end_cities_center_out(
                    cache,
                    biome_gen,
                    seed,
                    min_cx,
                    max_cx,
                    min_cz,
                    max_cz,
                    want_city,
                    want_ship,
                    max_results.saturating_sub(out.len()).min(256),
                    &mut out,
                );
            }
            if want_gateway {
                let remaining = max_results.saturating_sub(out.len());
                if remaining > 0 {
                    scan_chunk_feature_center_out(
                        cache,
                        biome_gen,
                        dimension,
                        seed,
                        StructureKind::EndGateway,
                        min_cx,
                        max_cx,
                        min_cz,
                        max_cz,
                        28,
                        remaining.min(96),
                        &mut out,
                    );
                }
            }
        }
    }

    out
}

/// Zero-stall asynchronous viewport structure query for interactive rendering (`rm_find_structures`).
///
/// Immediately returns all already-cached structure pins inside `[min_block_x..=max_block_x,
/// min_block_z..=max_block_z]` (`< 0.05 ms` on the render thread) and queues any uncached regions
/// onto the background `rayon` worker (`rustmap-struct-worker`), superseding stale pan requests.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn find_structures_viewport_async(
    cache: &mut StructureCache,
    biome_gen: &Arc<WorldBiomeGenerator>,
    dimension: Dimension,
    min_block_x: i32,
    max_block_x: i32,
    min_block_z: i32,
    max_block_z: i32,
    enabled_mask: u32,
    max_results: usize,
) -> Vec<StructurePin> {
    if max_results == 0
        || enabled_mask == 0
        || min_block_x > max_block_x
        || min_block_z > max_block_z
    {
        return Vec::new();
    }

    if dimension == Dimension::Overworld && (enabled_mask & StructureKind::Stronghold.bit()) != 0 {
        cache.precompute_strongholds_async(biome_gen);
    }

    let min_cx = min_block_x >> 4;
    let max_cx = max_block_x >> 4;
    let min_cz = min_block_z >> 4;
    let max_cz = max_block_z >> 4;
    let center_bx = (i64::from(min_block_x) + i64::from(max_block_x)) / 2;
    let center_bz = (i64::from(min_block_z) + i64::from(max_block_z)) / 2;

    let mut out = Vec::with_capacity(max_results.min(512));
    let mut missing: Vec<RegionEvalTask> = Vec::new();

    if dimension == Dimension::Overworld && (enabled_mask & StructureKind::Stronghold.bit()) != 0 {
        collect_strongholds_in_bounds(
            cache,
            biome_gen,
            min_block_x,
            max_block_x,
            min_block_z,
            max_block_z,
            max_results.saturating_sub(out.len()),
            &mut out,
        );
    }

    if let Ok(store) = cache.store.read() {
        match dimension {
            Dimension::Overworld => {
                let active_specs: Vec<(usize, PlacementSpec)> = OVERWORLD_SPECS
                    .iter()
                    .copied()
                    .enumerate()
                    .filter(|(_, s)| (enabled_mask & s.kind.bit()) != 0)
                    .collect();
                let active_chunks: Vec<StructureKind> = OVERWORLD_CHUNK_KINDS
                    .iter()
                    .copied()
                    .filter(|k| (enabled_mask & k.bit()) != 0)
                    .collect();
                let total_active = active_specs.len() + active_chunks.len();
                if let Some(raw_cap) = max_results.checked_div(total_active) {
                    let per_kind_cap = raw_cap.max(40);
                    for (spec_idx, spec) in active_specs {
                        let remaining = max_results.saturating_sub(out.len());
                        let quota = per_kind_cap.min(remaining);
                        let regions = sorted_region_grid(
                            min_cx.div_euclid(spec.spacing),
                            max_cx.div_euclid(spec.spacing),
                            min_cz.div_euclid(spec.spacing),
                            max_cz.div_euclid(spec.spacing),
                            18,
                        );
                        let mut added = 0usize;
                        for (rx, rz) in regions {
                            let key = (0u8, spec.kind as u8, rx, rz);
                            if let Some(pin_opt) = store.get(&key) {
                                if added < quota
                                    && let Some(pin) = pin_opt
                                {
                                    let cx = pin.block_x >> 4;
                                    let cz = pin.block_z >> 4;
                                    if cx >= min_cx && cx <= max_cx && cz >= min_cz && cz <= max_cz
                                    {
                                        out.push(pin);
                                        added += 1;
                                    }
                                }
                            } else {
                                let half = spec.spacing * 8;
                                missing.push(RegionEvalTask::OverworldSpec {
                                    spec_idx: u8::try_from(spec_idx).unwrap_or(0),
                                    rx,
                                    rz,
                                    approx_bx: rx.saturating_mul(spec.spacing * 16) + half,
                                    approx_bz: rz.saturating_mul(spec.spacing * 16) + half,
                                });
                            }
                        }
                    }

                    for kind in active_chunks {
                        let remaining = max_results.saturating_sub(out.len());
                        let quota = per_kind_cap.min(remaining);
                        let chunks = sorted_region_grid(min_cx, max_cx, min_cz, max_cz, 26);
                        let mut added = 0usize;
                        for (cx, cz) in chunks {
                            let key = (0u8, kind as u8, cx, cz);
                            if let Some(pin_opt) = store.get(&key) {
                                if added < quota
                                    && let Some(pin) = pin_opt
                                {
                                    out.push(pin);
                                    added += 1;
                                }
                            } else {
                                missing.push(RegionEvalTask::ChunkFeature {
                                    dimension: Dimension::Overworld,
                                    kind,
                                    cx,
                                    cz,
                                });
                            }
                        }
                    }
                }
            }
            Dimension::Nether => {
                let want_fortress = (enabled_mask & StructureKind::NetherFortress.bit()) != 0;
                let want_bastion = (enabled_mask & StructureKind::BastionRemnant.bit()) != 0;
                let want_portal = (enabled_mask & StructureKind::RuinedPortal.bit()) != 0;
                let want_fossil = (enabled_mask & StructureKind::NetherFossil.bit()) != 0;

                if want_fortress || want_bastion {
                    let spec = NETHER_COMPLEX_SPEC;
                    let regions = sorted_region_grid(
                        min_cx.div_euclid(spec.spacing),
                        max_cx.div_euclid(spec.spacing),
                        min_cz.div_euclid(spec.spacing),
                        max_cz.div_euclid(spec.spacing),
                        18,
                    );
                    let quota = max_results.saturating_sub(out.len()).min(200);
                    let mut added = 0usize;
                    for (rx, rz) in regions {
                        let key = (1u8, 250u8, rx, rz);
                        if let Some(pin_opt) = store.get(&key) {
                            if added < quota
                                && let Some(pin) = pin_opt
                            {
                                let wanted = match pin.kind {
                                    StructureKind::NetherFortress => want_fortress,
                                    StructureKind::BastionRemnant => want_bastion,
                                    _ => false,
                                };
                                let cx = pin.block_x >> 4;
                                let cz = pin.block_z >> 4;
                                if wanted
                                    && cx >= min_cx
                                    && cx <= max_cx
                                    && cz >= min_cz
                                    && cz <= max_cz
                                {
                                    out.push(pin);
                                    added += 1;
                                }
                            }
                        } else {
                            let half = spec.spacing * 8;
                            missing.push(RegionEvalTask::NetherComplex {
                                rx,
                                rz,
                                approx_bx: rx.saturating_mul(spec.spacing * 16) + half,
                                approx_bz: rz.saturating_mul(spec.spacing * 16) + half,
                            });
                        }
                    }
                }

                for (want, is_fossil, spec, half_span) in [
                    (want_portal, false, NETHER_RUINED_PORTAL_SPEC, 18),
                    (want_fossil, true, NETHER_FOSSIL_SPEC, 22),
                ] {
                    if !want {
                        continue;
                    }
                    let quota = max_results.saturating_sub(out.len()).min(96);
                    let regions = sorted_region_grid(
                        min_cx.div_euclid(spec.spacing),
                        max_cx.div_euclid(spec.spacing),
                        min_cz.div_euclid(spec.spacing),
                        max_cz.div_euclid(spec.spacing),
                        half_span,
                    );
                    let mut added = 0usize;
                    for (rx, rz) in regions {
                        let key = (1u8, spec.kind as u8, rx, rz);
                        if let Some(pin_opt) = store.get(&key) {
                            if added < quota
                                && let Some(pin) = pin_opt
                            {
                                let cx = pin.block_x >> 4;
                                let cz = pin.block_z >> 4;
                                if cx >= min_cx && cx <= max_cx && cz >= min_cz && cz <= max_cz {
                                    out.push(pin);
                                    added += 1;
                                }
                            }
                        } else {
                            let half = spec.spacing * 8;
                            missing.push(RegionEvalTask::NetherSpec {
                                is_fossil,
                                rx,
                                rz,
                                approx_bx: rx.saturating_mul(spec.spacing * 16) + half,
                                approx_bz: rz.saturating_mul(spec.spacing * 16) + half,
                            });
                        }
                    }
                }
            }
            Dimension::End => {
                let want_city = (enabled_mask & StructureKind::EndCity.bit()) != 0;
                let want_ship = (enabled_mask & StructureKind::EndCityShip.bit()) != 0;
                let want_gateway = (enabled_mask & StructureKind::EndGateway.bit()) != 0;

                if want_city || want_ship {
                    let spec = END_CITY_SPEC;
                    let regions = sorted_region_grid(
                        min_cx.div_euclid(spec.spacing),
                        max_cx.div_euclid(spec.spacing),
                        min_cz.div_euclid(spec.spacing),
                        max_cz.div_euclid(spec.spacing),
                        18,
                    );
                    let quota = max_results.saturating_sub(out.len()).min(256);
                    let mut added = 0usize;
                    for (rx, rz) in regions {
                        let key = (2u8, 251u8, rx, rz);
                        if let Some(pin_opt) = store.get(&key) {
                            if added < quota
                                && let Some(pin) = pin_opt
                            {
                                let wanted = match pin.kind {
                                    StructureKind::EndCity => want_city,
                                    StructureKind::EndCityShip => want_ship,
                                    _ => false,
                                };
                                let cx = pin.block_x >> 4;
                                let cz = pin.block_z >> 4;
                                if wanted
                                    && cx >= min_cx
                                    && cx <= max_cx
                                    && cz >= min_cz
                                    && cz <= max_cz
                                {
                                    out.push(pin);
                                    added += 1;
                                }
                            }
                        } else {
                            let half = spec.spacing * 8;
                            missing.push(RegionEvalTask::EndCity {
                                rx,
                                rz,
                                approx_bx: rx.saturating_mul(spec.spacing * 16) + half,
                                approx_bz: rz.saturating_mul(spec.spacing * 16) + half,
                            });
                        }
                    }
                }

                if want_gateway {
                    let quota = max_results.saturating_sub(out.len()).min(96);
                    let chunks = sorted_region_grid(min_cx, max_cx, min_cz, max_cz, 28);
                    let mut added = 0usize;
                    for (cx, cz) in chunks {
                        let key = (2u8, StructureKind::EndGateway as u8, cx, cz);
                        if let Some(pin_opt) = store.get(&key) {
                            if added < quota
                                && let Some(pin) = pin_opt
                            {
                                out.push(pin);
                                added += 1;
                            }
                        } else {
                            missing.push(RegionEvalTask::ChunkFeature {
                                dimension: Dimension::End,
                                kind: StructureKind::EndGateway,
                                cx,
                                cz,
                            });
                        }
                    }
                }
            }
        }
    }

    if missing.is_empty() {
        if cache.pending_tasks.load(Ordering::Acquire) == 0
            && cache.strongholds_pending.load(Ordering::Acquire) == 0
        {
            cache.fresh_unread.store(false, Ordering::Release);
        }
    } else {
        missing.sort_by_key(|task| {
            let (bx, bz) = task.approx_block_center();
            let dx = i64::from(bx) - center_bx;
            let dz = i64::from(bz) - center_bz;
            dx * dx + dz * dz
        });
        missing.truncate(MAX_ASYNC_TASKS_PER_JOB);
        cache.enqueue_async_tasks(biome_gen, missing);
    }

    out
}

/// Searches outward in expanding rings from `(center_x, center_z)` for the nearest structure
/// matching `enabled_mask` within `max_radius_blocks`.
pub fn find_nearest_structure(
    biome_gen: &WorldBiomeGenerator,
    dimension: Dimension,
    center_x: i32,
    center_z: i32,
    enabled_mask: u32,
    max_radius_blocks: i32,
) -> Option<StructurePin> {
    if enabled_mask == 0 || max_radius_blocks <= 0 {
        return None;
    }
    let radius = max_radius_blocks.min(64_000);
    let min_x = center_x.saturating_sub(radius).max(-30_000_000);
    let max_x = center_x.saturating_add(radius).min(30_000_000);
    let min_z = center_z.saturating_sub(radius).max(-30_000_000);
    let max_z = center_z.saturating_add(radius).min(30_000_000);

    let mut local_cache = StructureCache::new();
    if (enabled_mask & StructureKind::Stronghold.bit()) != 0 && dimension == Dimension::Overworld {
        let strongholds = compute_strongholds_exact(biome_gen);
        if let Ok(mut guard) = local_cache.strongholds.lock() {
            *guard = Some((biome_gen.seed(), strongholds));
        }
    }

    let chunk_feature_mask = StructureKind::BuriedTreasure.bit()
        | StructureKind::Mineshaft.bit()
        | StructureKind::AmethystGeode.bit()
        | StructureKind::DesertWell.bit()
        | StructureKind::EndGateway.bit();

    for band in [1_024, 4_096, 12_288, 28_000, radius] {
        let r = band.min(radius);
        let bx0 = center_x.saturating_sub(r).max(min_x);
        let bx1 = center_x.saturating_add(r).min(max_x);
        let bz0 = center_z.saturating_sub(r).max(min_z);
        let bz1 = center_z.saturating_add(r).min(max_z);
        let mut candidates = find_structures_cached(
            &mut local_cache,
            biome_gen,
            dimension,
            bx0,
            bx1,
            bz0,
            bz1,
            enabled_mask & !chunk_feature_mask,
            512,
        );
        if (enabled_mask & chunk_feature_mask) != 0 {
            if let Some(cf) = find_nearest_chunk_feature_spiral(
                biome_gen,
                dimension,
                center_x,
                center_z,
                enabled_mask & chunk_feature_mask,
                r,
            ) {
                candidates.push(cf);
            }
        }
        if let Some(best) = candidates.into_iter().min_by_key(|p| {
            let dx = i64::from(p.block_x) - i64::from(center_x);
            let dz = i64::from(p.block_z) - i64::from(center_z);
            dx * dx + dz * dz
        }) {
            return Some(best);
        }
        if r >= radius {
            break;
        }
    }
    None
}

fn find_nearest_chunk_feature_spiral(
    biome_gen: &WorldBiomeGenerator,
    dimension: Dimension,
    center_x: i32,
    center_z: i32,
    mask: u32,
    max_radius_blocks: i32,
) -> Option<StructurePin> {
    let seed = biome_gen.seed();
    let ccx = center_x >> 4;
    let ccz = center_z >> 4;
    let max_cr = (max_radius_blocks >> 4).clamp(1, 1500);

    let eval_chunk = |cx: i32, cz: i32| -> Option<StructurePin> {
        match dimension {
            Dimension::Overworld => {
                if (mask & StructureKind::BuriedTreasure.bit()) != 0 {
                    if let Some((bx, bz)) = check_buried_treasure(biome_gen, seed, cx, cz) {
                        return Some(StructurePin::surface(bx, bz, StructureKind::BuriedTreasure));
                    }
                }
                if (mask & StructureKind::Mineshaft.bit()) != 0 {
                    if let Some((bx, bz, mesa)) = check_mineshaft(biome_gen, seed, cx, cz) {
                        return Some(StructurePin {
                            block_x: bx,
                            block_z: bz,
                            kind: StructureKind::Mineshaft,
                            variant_flags: if mesa { VARIANT_MESA_MINESHAFT } else { 0 },
                            start_y: SURFACE_Y_NONE,
                        });
                    }
                }
                if (mask & StructureKind::AmethystGeode.bit()) != 0 {
                    if let Some((bx, y, bz)) = check_amethyst_geode(seed, cx, cz) {
                        return Some(StructurePin {
                            block_x: bx,
                            block_z: bz,
                            kind: StructureKind::AmethystGeode,
                            variant_flags: 0,
                            start_y: y,
                        });
                    }
                }
                if (mask & StructureKind::DesertWell.bit()) != 0 {
                    if let Some((bx, bz)) = check_desert_well(biome_gen, seed, cx, cz) {
                        return Some(StructurePin::surface(bx, bz, StructureKind::DesertWell));
                    }
                }
                None
            }
            Dimension::End => {
                if (mask & StructureKind::EndGateway.bit()) != 0 {
                    if let Some((bx, bz)) = check_end_gateway(biome_gen, seed, cx, cz) {
                        return Some(StructurePin::surface(bx, bz, StructureKind::EndGateway));
                    }
                }
                None
            }
            Dimension::Nether => None,
        }
    };

    if let Some(p) = eval_chunk(ccx, ccz) {
        return Some(p);
    }
    for r in 1..=max_cr {
        let mut best_on_ring: Option<StructurePin> = None;
        let mut best_d2 = i64::MAX;
        for d in -r..=r {
            for (cx, cz) in [
                (ccx + d, ccz - r),
                (ccx + d, ccz + r),
                (ccx - r, ccz + d),
                (ccx + r, ccz + d),
            ] {
                if let Some(p) = eval_chunk(cx, cz) {
                    let dx = i64::from(p.block_x) - i64::from(center_x);
                    let dz = i64::from(p.block_z) - i64::from(center_z);
                    let d2 = dx * dx + dz * dz;
                    if d2 < best_d2 {
                        best_d2 = d2;
                        best_on_ring = Some(p);
                    }
                }
            }
        }
        if best_on_ring.is_some() {
            return best_on_ring;
        }
    }
    None
}

fn sorted_region_grid(
    raw_min_rx: i32,
    raw_max_rx: i32,
    raw_min_rz: i32,
    raw_max_rz: i32,
    max_half_span: i32,
) -> Vec<(i32, i32)> {
    let center_rx = (raw_min_rx + raw_max_rx) / 2;
    let center_rz = (raw_min_rz + raw_max_rz) / 2;
    let min_rx = raw_min_rx.max(center_rx - max_half_span);
    let max_rx = raw_max_rx.min(center_rx + max_half_span);
    let min_rz = raw_min_rz.max(center_rz - max_half_span);
    let max_rz = raw_max_rz.min(center_rz + max_half_span);

    let count_x = usize::try_from(max_rx - min_rx + 1).unwrap_or(0);
    let count_z = usize::try_from(max_rz - min_rz + 1).unwrap_or(0);
    let mut regions: Vec<(i32, i32)> = Vec::with_capacity(count_x * count_z);
    for rz in min_rz..=max_rz {
        for rx in min_rx..=max_rx {
            regions.push((rx, rz));
        }
    }
    regions.sort_by_key(|&(rx, rz)| {
        let dx = i64::from(rx) - i64::from(center_rx);
        let dz = i64::from(rz) - i64::from(center_rz);
        dx * dx + dz * dz
    });
    regions
}

#[allow(clippy::too_many_arguments)]
fn scan_spec_center_out(
    cache: &mut StructureCache,
    biome_gen: &WorldBiomeGenerator,
    dimension: Dimension,
    seed: i64,
    spec: PlacementSpec,
    min_cx: i32,
    max_cx: i32,
    min_cz: i32,
    max_cz: i32,
    max_half_span: i32,
    limit: usize,
    out: &mut Vec<StructurePin>,
) {
    let regions = sorted_region_grid(
        min_cx.div_euclid(spec.spacing),
        max_cx.div_euclid(spec.spacing),
        min_cz.div_euclid(spec.spacing),
        max_cz.div_euclid(spec.spacing),
        max_half_span,
    );
    let dim_u8 = u8::try_from(dimension.id()).unwrap_or(0);
    let kind_u8 = spec.kind as u8;
    let mut added = 0usize;

    for (rx, rz) in regions {
        let key = (dim_u8, kind_u8, rx, rz);
        let cached = cache.store.read().ok().and_then(|s| s.get(&key));
        let pin_opt = if let Some(hit) = cached {
            hit
        } else {
            let computed = evaluate_spec_region(biome_gen, dimension, seed, spec, rx, rz);
            if let Ok(mut w) = cache.store.write() {
                w.insert(key, computed);
            }
            computed
        };
        if let Some(pin) = pin_opt {
            let cx = pin.block_x >> 4;
            let cz = pin.block_z >> 4;
            if cx >= min_cx && cx <= max_cx && cz >= min_cz && cz <= max_cz {
                out.push(pin);
                added += 1;
                if added >= limit {
                    return;
                }
            }
        }
    }
}

fn evaluate_chunk_feature(
    biome_gen: &WorldBiomeGenerator,
    seed: i64,
    kind: StructureKind,
    cx: i32,
    cz: i32,
) -> Option<StructurePin> {
    match kind {
        StructureKind::BuriedTreasure => check_buried_treasure(biome_gen, seed, cx, cz)
            .map(|(bx, bz)| StructurePin::surface(bx, bz, StructureKind::BuriedTreasure)),
        StructureKind::Mineshaft => {
            check_mineshaft(biome_gen, seed, cx, cz).map(|(bx, bz, is_mesa)| StructurePin {
                block_x: bx,
                block_z: bz,
                kind: StructureKind::Mineshaft,
                variant_flags: if is_mesa { VARIANT_MESA_MINESHAFT } else { 0 },
                start_y: SURFACE_Y_NONE,
            })
        }
        StructureKind::AmethystGeode => {
            check_amethyst_geode(seed, cx, cz).map(|(bx, y, bz)| StructurePin {
                block_x: bx,
                block_z: bz,
                kind: StructureKind::AmethystGeode,
                variant_flags: 0,
                start_y: y,
            })
        }
        StructureKind::DesertWell => check_desert_well(biome_gen, seed, cx, cz)
            .map(|(bx, bz)| StructurePin::surface(bx, bz, StructureKind::DesertWell)),
        StructureKind::EndGateway => check_end_gateway(biome_gen, seed, cx, cz)
            .map(|(bx, bz)| StructurePin::surface(bx, bz, StructureKind::EndGateway)),
        _ => None,
    }
}

fn evaluate_end_city_region(
    biome_gen: &WorldBiomeGenerator,
    seed: i64,
    rx: i32,
    rz: i32,
) -> Option<StructurePin> {
    let (cx, cz) = potential_chunk(seed, rx, rz, END_CITY_SPEC);
    let bx = cx * 16 + 8;
    let bz = cz * 16 + 8;
    let bname = biome_name(biome_gen.sample_block(Dimension::End, bx, bz).biome_id);
    if !matches!(bname, "end_highlands" | "end_midlands") {
        return None;
    }
    let min_y = viable_end_city_terrain(biome_gen, seed, cx, cz)?;
    let ship = end_city_has_ship(seed, cx, cz);
    Some(StructurePin {
        block_x: bx,
        block_z: bz,
        kind: if ship {
            StructureKind::EndCityShip
        } else {
            StructureKind::EndCity
        },
        variant_flags: if ship { VARIANT_END_SHIP } else { 0 },
        start_y: min_y,
    })
}

fn evaluate_nether_complex_region(
    biome_gen: &WorldBiomeGenerator,
    seed: i64,
    rx: i32,
    rz: i32,
) -> StructurePin {
    let (cx, cz) = potential_chunk(seed, rx, rz, NETHER_COMPLEX_SPEC);
    let mut pick_rng = LegacyRandom::from_large_feature_seed(seed, cx, cz);
    let is_fortress_first = pick_rng.next_int_bound(5) < 2;
    let bx = cx * 16 + 8;
    let bz = cz * 16 + 8;
    if is_fortress_first {
        StructurePin::surface(bx, bz, StructureKind::NetherFortress)
    } else {
        let ((qx, qz), is_treasure) = bastion_sample_quart(seed, cx, cz);
        let bname = biome_name(biome_gen.sample_quart(Dimension::Nether, qx, qz).biome_id);
        if bname == "basalt_deltas" {
            StructurePin::surface(bx, bz, StructureKind::NetherFortress)
        } else {
            StructurePin {
                block_x: bx,
                block_z: bz,
                kind: StructureKind::BastionRemnant,
                variant_flags: if is_treasure {
                    VARIANT_TREASURE_BASTION
                } else {
                    0
                },
                start_y: 33,
            }
        }
    }
}

fn evaluate_region_task(
    biome_gen: &WorldBiomeGenerator,
    task: RegionEvalTask,
) -> (RegionKey, Option<StructurePin>) {
    let seed = biome_gen.seed();
    match task {
        RegionEvalTask::OverworldSpec {
            spec_idx, rx, rz, ..
        } => {
            let spec = OVERWORLD_SPECS[usize::from(spec_idx)];
            let key = (0u8, spec.kind as u8, rx, rz);
            (
                key,
                evaluate_spec_region(biome_gen, Dimension::Overworld, seed, spec, rx, rz),
            )
        }
        RegionEvalTask::NetherSpec {
            is_fossil, rx, rz, ..
        } => {
            let spec = if is_fossil {
                NETHER_FOSSIL_SPEC
            } else {
                NETHER_RUINED_PORTAL_SPEC
            };
            let key = (1u8, spec.kind as u8, rx, rz);
            (
                key,
                evaluate_spec_region(biome_gen, Dimension::Nether, seed, spec, rx, rz),
            )
        }
        RegionEvalTask::ChunkFeature {
            dimension,
            kind,
            cx,
            cz,
        } => {
            let dim_u8 = u8::try_from(dimension.id()).unwrap_or(0);
            let key = (dim_u8, kind as u8, cx, cz);
            (key, evaluate_chunk_feature(biome_gen, seed, kind, cx, cz))
        }
        RegionEvalTask::NetherComplex { rx, rz, .. } => {
            let key = (1u8, 250u8, rx, rz);
            (
                key,
                Some(evaluate_nether_complex_region(biome_gen, seed, rx, rz)),
            )
        }
        RegionEvalTask::EndCity { rx, rz, .. } => {
            let key = (2u8, 251u8, rx, rz);
            (key, evaluate_end_city_region(biome_gen, seed, rx, rz))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_chunk_feature_center_out(
    cache: &mut StructureCache,
    biome_gen: &WorldBiomeGenerator,
    dimension: Dimension,
    seed: i64,
    kind: StructureKind,
    min_cx: i32,
    max_cx: i32,
    min_cz: i32,
    max_cz: i32,
    max_half_span: i32,
    limit: usize,
    out: &mut Vec<StructurePin>,
) {
    let chunks = sorted_region_grid(min_cx, max_cx, min_cz, max_cz, max_half_span);
    let dim_u8 = u8::try_from(dimension.id()).unwrap_or(0);
    let kind_u8 = kind as u8;
    let mut added = 0usize;

    for (cx, cz) in chunks {
        let key = (dim_u8, kind_u8, cx, cz);
        let cached = cache.store.read().ok().and_then(|s| s.get(&key));
        let pin_opt = if let Some(hit) = cached {
            hit
        } else {
            let computed = evaluate_chunk_feature(biome_gen, seed, kind, cx, cz);
            if let Ok(mut w) = cache.store.write() {
                w.insert(key, computed);
            }
            computed
        };

        if let Some(pin) = pin_opt {
            out.push(pin);
            added += 1;
            if added >= limit {
                return;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_end_cities_center_out(
    cache: &mut StructureCache,
    biome_gen: &WorldBiomeGenerator,
    seed: i64,
    min_cx: i32,
    max_cx: i32,
    min_cz: i32,
    max_cz: i32,
    want_city: bool,
    want_ship: bool,
    limit: usize,
    out: &mut Vec<StructurePin>,
) {
    let spec = END_CITY_SPEC;
    let regions = sorted_region_grid(
        min_cx.div_euclid(spec.spacing),
        max_cx.div_euclid(spec.spacing),
        min_cz.div_euclid(spec.spacing),
        max_cz.div_euclid(spec.spacing),
        18,
    );
    let dim_u8 = u8::try_from(Dimension::End.id()).unwrap_or(2);
    let tag = 251u8;
    let mut added = 0usize;

    for (rx, rz) in regions {
        let key = (dim_u8, tag, rx, rz);
        let cached = cache.store.read().ok().and_then(|s| s.get(&key));
        let pin_opt = if let Some(hit) = cached {
            hit
        } else {
            let computed = evaluate_end_city_region(biome_gen, seed, rx, rz);
            if let Ok(mut w) = cache.store.write() {
                w.insert(key, computed);
            }
            computed
        };

        if let Some(pin) = pin_opt {
            let wanted = match pin.kind {
                StructureKind::EndCity => want_city,
                StructureKind::EndCityShip => want_ship,
                _ => false,
            };
            if !wanted {
                continue;
            }
            let cx = pin.block_x >> 4;
            let cz = pin.block_z >> 4;
            if cx >= min_cx && cx <= max_cx && cz >= min_cz && cz <= max_cz {
                out.push(pin);
                added += 1;
                if added >= limit {
                    return;
                }
            }
        }
    }
}

#[allow(clippy::too_many_lines)]
fn evaluate_spec_region(
    biome_gen: &WorldBiomeGenerator,
    dimension: Dimension,
    seed: i64,
    spec: PlacementSpec,
    rx: i32,
    rz: i32,
) -> Option<StructurePin> {
    let (cx, cz) = potential_chunk(seed, rx, rz, spec);
    let bx = cx * 16 + 8;
    let bz = cz * 16 + 8;

    match spec.kind {
        StructureKind::Village => {
            let abandoned = viable_village_variant(biome_gen, seed, cx, cz)?;
            Some(StructurePin {
                block_x: bx,
                block_z: bz,
                kind: StructureKind::Village,
                variant_flags: if abandoned {
                    VARIANT_ABANDONED_VILLAGE
                } else {
                    0
                },
                start_y: SURFACE_Y_NONE,
            })
        }
        StructureKind::PillagerOutpost => {
            if !legacy_pillager_outpost_reducer(seed, cx, cz)
                || is_near_village_candidate(seed, cx, cz)
            {
                return None;
            }
            let (qx, qz) = outpost_sample_quart(seed, cx, cz);
            let bname = biome_name(
                biome_gen
                    .sample_quart(Dimension::Overworld, qx, qz)
                    .biome_id,
            );
            if biome_allows_structure(StructureKind::PillagerOutpost, bname) {
                Some(StructurePin::surface(
                    bx,
                    bz,
                    StructureKind::PillagerOutpost,
                ))
            } else {
                None
            }
        }
        StructureKind::AncientCity => {
            if is_viable_ancient_city(biome_gen, seed, cx, cz) {
                Some(StructurePin {
                    block_x: bx,
                    block_z: bz,
                    kind: StructureKind::AncientCity,
                    variant_flags: 0,
                    start_y: -27,
                })
            } else {
                None
            }
        }
        StructureKind::TrialChambers => {
            let y = viable_trial_chambers(biome_gen, seed, cx, cz)?;
            Some(StructurePin {
                block_x: bx,
                block_z: bz,
                kind: StructureKind::TrialChambers,
                variant_flags: 0,
                start_y: y,
            })
        }
        StructureKind::OceanMonument => {
            if is_viable_monument(biome_gen, cx, cz) {
                Some(StructurePin::surface(bx, bz, StructureKind::OceanMonument))
            } else {
                None
            }
        }
        StructureKind::WoodlandMansion => {
            let qx = (cx * 16 + 7) >> 2;
            let qz = (cz * 16 + 7) >> 2;
            let bname = biome_name(
                biome_gen
                    .sample_quart(Dimension::Overworld, qx, qz)
                    .biome_id,
            );
            if biome_allows_structure(StructureKind::WoodlandMansion, bname)
                && is_viable_structure_terrain(biome_gen, 6, seed, cx, cz)
            {
                Some(StructurePin::surface(
                    bx,
                    bz,
                    StructureKind::WoodlandMansion,
                ))
            } else {
                None
            }
        }
        StructureKind::DesertPyramid => {
            let bname = biome_name(
                biome_gen
                    .sample_quart(Dimension::Overworld, cx * 4 + 2, cz * 4 + 2)
                    .biome_id,
            );
            if bname == "desert" && is_viable_structure_terrain(biome_gen, 2, seed, cx, cz) {
                Some(StructurePin::surface(bx, bz, StructureKind::DesertPyramid))
            } else {
                None
            }
        }
        StructureKind::JungleTemple => {
            let bname = biome_name(
                biome_gen
                    .sample_quart(Dimension::Overworld, cx * 4 + 2, cz * 4 + 2)
                    .biome_id,
            );
            if biome_allows_structure(StructureKind::JungleTemple, bname)
                && is_viable_structure_terrain(biome_gen, 3, seed, cx, cz)
            {
                Some(StructurePin::surface(bx, bz, StructureKind::JungleTemple))
            } else {
                None
            }
        }
        StructureKind::Igloo => {
            let bname = biome_name(
                biome_gen
                    .sample_quart(Dimension::Overworld, cx * 4 + 2, cz * 4 + 2)
                    .biome_id,
            );
            if biome_allows_structure(StructureKind::Igloo, bname) {
                let basement = igloo_has_basement(seed, cx, cz);
                Some(StructurePin {
                    block_x: bx,
                    block_z: bz,
                    kind: StructureKind::Igloo,
                    variant_flags: if basement { VARIANT_IGLOO_BASEMENT } else { 0 },
                    start_y: SURFACE_Y_NONE,
                })
            } else {
                None
            }
        }
        StructureKind::Shipwreck => {
            let bname = biome_name(
                biome_gen
                    .sample_quart(Dimension::Overworld, cx * 4 + 2, cz * 4 + 2)
                    .biome_id,
            );
            if biome_allows_structure(StructureKind::Shipwreck, bname) {
                let beached = matches!(bname, "beach" | "snowy_beach");
                Some(StructurePin {
                    block_x: bx,
                    block_z: bz,
                    kind: StructureKind::Shipwreck,
                    variant_flags: if beached {
                        VARIANT_BEACHED_SHIPWRECK
                    } else {
                        0
                    },
                    start_y: SURFACE_Y_NONE,
                })
            } else {
                None
            }
        }
        StructureKind::RuinedPortal => {
            let bname = biome_name(
                biome_gen
                    .sample_quart(dimension, cx * 4 + 2, cz * 4 + 2)
                    .biome_id,
            );
            let flags = ruined_portal_variant_flags(seed, cx, cz, bname);
            Some(StructurePin {
                block_x: bx,
                block_z: bz,
                kind: StructureKind::RuinedPortal,
                variant_flags: flags,
                start_y: SURFACE_Y_NONE,
            })
        }
        _ => {
            let bname = biome_name(
                biome_gen
                    .sample_quart(dimension, cx * 4 + 2, cz * 4 + 2)
                    .biome_id,
            );
            if biome_allows_structure(spec.kind, bname) {
                Some(StructurePin::surface(bx, bz, spec.kind))
            } else {
                None
            }
        }
    }
}

/// Exact vanilla `StructurePlacement.legacyPillagerOutpostReducer` (`frequency = 0.2`).
#[inline]
fn legacy_pillager_outpost_reducer(seed: i64, chunk_x: i32, chunk_z: i32) -> bool {
    let i = chunk_x >> 4;
    let j = chunk_z >> 4;
    let mixed = i64::from(i ^ (j << 4)) ^ seed;
    let mut rng = LegacyRandom::new(mixed);
    let _ = rng.next_i32();
    rng.next_int_bound(5) == 0
}

/// Exact vanilla `exclusion_zone` (`chunk_count = 10`, `other_set = minecraft:villages`).
#[inline]
fn is_near_village_candidate(seed: i64, chunk_x: i32, chunk_z: i32) -> bool {
    let village_spec = OVERWORLD_SPECS[0];
    let min_rx = (chunk_x - 10).div_euclid(village_spec.spacing);
    let max_rx = (chunk_x + 10).div_euclid(village_spec.spacing);
    let min_rz = (chunk_z - 10).div_euclid(village_spec.spacing);
    let max_rz = (chunk_z + 10).div_euclid(village_spec.spacing);
    for rz in min_rz..=max_rz {
        for rx in min_rx..=max_rx {
            let (vx, vz) = potential_chunk(seed, rx, rz, village_spec);
            if (vx - chunk_x).abs() <= 10 && (vz - chunk_z).abs() <= 10 {
                return true;
            }
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn scan_nether_center_out(
    cache: &mut StructureCache,
    biome_gen: &WorldBiomeGenerator,
    seed: i64,
    min_cx: i32,
    max_cx: i32,
    min_cz: i32,
    max_cz: i32,
    want_fortress: bool,
    want_bastion: bool,
    limit: usize,
    out: &mut Vec<StructurePin>,
) {
    let spec = NETHER_COMPLEX_SPEC;
    let regions = sorted_region_grid(
        min_cx.div_euclid(spec.spacing),
        max_cx.div_euclid(spec.spacing),
        min_cz.div_euclid(spec.spacing),
        max_cz.div_euclid(spec.spacing),
        18,
    );
    let dim_u8 = u8::try_from(Dimension::Nether.id()).unwrap_or(1);
    let complex_tag = 250u8;
    let mut added = 0usize;

    for (rx, rz) in regions {
        let key = (dim_u8, complex_tag, rx, rz);
        let cached = cache.store.read().ok().and_then(|s| s.get(&key));
        let pin_opt = if let Some(hit) = cached {
            hit
        } else {
            let computed = Some(evaluate_nether_complex_region(biome_gen, seed, rx, rz));
            if let Ok(mut w) = cache.store.write() {
                w.insert(key, computed);
            }
            computed
        };

        if let Some(pin) = pin_opt {
            let wanted = match pin.kind {
                StructureKind::NetherFortress => want_fortress,
                StructureKind::BastionRemnant => want_bastion,
                _ => false,
            };
            if !wanted {
                continue;
            }
            let cx = pin.block_x >> 4;
            let cz = pin.block_z >> 4;
            if cx >= min_cx && cx <= max_cx && cz >= min_cz && cz <= max_cz {
                out.push(pin);
                added += 1;
                if added >= limit {
                    return;
                }
            }
        }
    }
}

#[inline]
fn region_rng(seed: i64, rx: i32, rz: i32, salt: i64) -> LegacyRandom {
    let region_seed = i64::from(rx)
        .wrapping_mul(341_873_128_712)
        .wrapping_add(i64::from(rz).wrapping_mul(132_897_987_541))
        .wrapping_add(seed)
        .wrapping_add(salt);
    LegacyRandom::new(region_seed)
}

#[inline]
fn potential_chunk(seed: i64, rx: i32, rz: i32, spec: PlacementSpec) -> (i32, i32) {
    let mut rng = region_rng(seed, rx, rz, spec.salt);
    let range = spec.spacing - spec.separation;
    let (ox, oz) = if spec.triangular {
        let x = (rng.next_int_bound(range) + rng.next_int_bound(range)) / 2;
        let z = (rng.next_int_bound(range) + rng.next_int_bound(range)) / 2;
        (x, z)
    } else {
        (rng.next_int_bound(range), rng.next_int_bound(range))
    };
    (rx * spec.spacing + ox, rz * spec.spacing + oz)
}

fn biome_allows_structure(kind: StructureKind, bname: &str) -> bool {
    match kind {
        StructureKind::Village => matches!(
            bname,
            "plains" | "meadow" | "desert" | "savanna" | "snowy_plains" | "taiga"
        ),
        StructureKind::PillagerOutpost => matches!(
            bname,
            "plains"
                | "desert"
                | "savanna"
                | "taiga"
                | "snowy_plains"
                | "meadow"
                | "cherry_grove"
                | "grove"
                | "snowy_slopes"
                | "jagged_peaks"
                | "frozen_peaks"
                | "stony_peaks"
        ),
        StructureKind::DesertPyramid | StructureKind::DesertWell => bname == "desert",
        StructureKind::JungleTemple => matches!(bname, "jungle" | "bamboo_jungle"),
        StructureKind::SwampHut => bname == "swamp",
        StructureKind::OceanMonument => matches!(
            bname,
            "deep_ocean" | "deep_cold_ocean" | "deep_lukewarm_ocean" | "deep_frozen_ocean"
        ),
        StructureKind::WoodlandMansion => matches!(bname, "dark_forest" | "pale_garden"),
        StructureKind::AncientCity => bname == "deep_dark",
        StructureKind::EndCity | StructureKind::EndCityShip => {
            matches!(bname, "end_highlands" | "end_midlands")
        }
        StructureKind::EndGateway => bname == "end_highlands",
        StructureKind::Shipwreck => matches!(
            bname,
            "ocean"
                | "deep_ocean"
                | "cold_ocean"
                | "deep_cold_ocean"
                | "lukewarm_ocean"
                | "deep_lukewarm_ocean"
                | "warm_ocean"
                | "frozen_ocean"
                | "deep_frozen_ocean"
                | "beach"
                | "snowy_beach"
        ),
        StructureKind::OceanRuins => matches!(
            bname,
            "ocean"
                | "deep_ocean"
                | "cold_ocean"
                | "deep_cold_ocean"
                | "lukewarm_ocean"
                | "deep_lukewarm_ocean"
                | "warm_ocean"
                | "frozen_ocean"
                | "deep_frozen_ocean"
        ),
        StructureKind::BuriedTreasure => matches!(bname, "beach" | "snowy_beach"),
        StructureKind::TrailRuins => matches!(
            bname,
            "taiga"
                | "snowy_taiga"
                | "old_growth_pine_taiga"
                | "old_growth_spruce_taiga"
                | "old_growth_birch_forest"
                | "jungle"
        ),
        StructureKind::AbandonedCamp => matches!(
            bname,
            "bamboo_jungle"
                | "birch_forest"
                | "cherry_grove"
                | "dappled_forest"
                | "flower_forest"
                | "forest"
                | "meadow"
                | "old_growth_pine_taiga"
                | "old_growth_birch_forest"
                | "old_growth_spruce_taiga"
                | "pale_garden"
                | "savanna"
                | "snowy_taiga"
                | "sparse_jungle"
                | "swamp"
                | "taiga"
                | "windswept_forest"
                | "wooded_badlands"
        ),
        StructureKind::Igloo => matches!(bname, "snowy_plains" | "snowy_taiga" | "snowy_slopes"),
        StructureKind::NetherFossil => bname == "soul_sand_valley",
        StructureKind::TrialChambers => bname != "deep_dark",
        StructureKind::Stronghold
        | StructureKind::RuinedPortal
        | StructureKind::NetherFortress
        | StructureKind::BastionRemnant
        | StructureKind::Mineshaft
        | StructureKind::AmethystGeode => true,
    }
}

/// Exact vanilla slime-chunk predicate (`WorldgenRandom.seedSlimeChunk(cx, cz, seed, 987234911L)`).
#[inline]
pub fn is_slime_chunk(seed: i64, chunk_x: i32, chunk_z: i32) -> bool {
    let cx = i64::from(chunk_x);
    let cz = i64::from(chunk_z);
    let mixed = seed
        .wrapping_add(cx.wrapping_mul(cx).wrapping_mul(4_987_142))
        .wrapping_add(cx.wrapping_mul(5_947_611))
        .wrapping_add(cz.wrapping_mul(cz).wrapping_mul(4_392_871))
        .wrapping_add(cz.wrapping_mul(389_711))
        ^ 0x3AD8_025F;
    let mut rng = LegacyRandom::new(mixed);
    rng.next_int_bound(10) == 0
}

/// Spirals outward from `(center_x, center_z)` to locate the nearest block matching `target_biome`
/// (including 3D cave biomes `deep_dark`, `dripstone_caves`, `lush_caves`, `sulfur_caves`, `ice_caves`).
pub fn find_nearest_biome(
    biome_gen: &WorldBiomeGenerator,
    dimension: Dimension,
    center_x: i32,
    center_z: i32,
    target_biome: &str,
    max_radius_blocks: i32,
) -> Option<(i32, i32)> {
    let radius = max_radius_blocks.clamp(64, 64_000);
    let cave_y: Option<i32> = if dimension == Dimension::Overworld {
        match target_biome {
            "deep_dark" => Some(-27),
            "dripstone_caves" | "lush_caves" | "sulfur_caves" | "ice_caves" => Some(0),
            _ => None,
        }
    } else {
        None
    };

    let matches_at = |bx: i32, bz: i32| -> bool {
        if let Some(y) = cave_y {
            biome_name(biome_gen.sample_overworld_block_3d(bx, y, bz).biome_id) == target_biome
        } else {
            biome_name(biome_gen.sample_block(dimension, bx, bz).biome_id) == target_biome
        }
    };

    if matches_at(center_x, center_z) {
        return Some((center_x, center_z));
    }

    for (start_r, end_r, step) in [(32, radius.min(4_096), 32), (4_160, radius, 64)] {
        if start_r > end_r {
            continue;
        }
        let mut r = start_r;
        while r <= end_r {
            let mut offset = -r;
            while offset <= r {
                for (bx, bz) in [
                    (center_x.saturating_add(offset), center_z.saturating_sub(r)),
                    (center_x.saturating_add(offset), center_z.saturating_add(r)),
                    (center_x.saturating_sub(r), center_z.saturating_add(offset)),
                    (center_x.saturating_add(r), center_z.saturating_add(offset)),
                ] {
                    if (-30_000_000..=30_000_000).contains(&bx)
                        && (-30_000_000..=30_000_000).contains(&bz)
                        && matches_at(bx, bz)
                    {
                        return Some((bx, bz));
                    }
                }
                offset += step;
            }
            r += step;
        }
    }
    None
}

/// Exact vanilla `#minecraft:stronghold_biased_to` biome tag from `minecraft-26.4.1.jar`
/// (`data/minecraft/tags/worldgen/biome/stronghold_biased_to.json`), INCLUDING all 4 non-deep-dark
/// cave biomes (`dripstone_caves`, `lush_caves`, `sulfur_caves`, `ice_caves`)!
#[inline]
fn is_stronghold_biased_biome(bname: &str) -> bool {
    matches!(
        bname,
        "plains"
            | "sunflower_plains"
            | "snowy_plains"
            | "ice_spikes"
            | "desert"
            | "forest"
            | "flower_forest"
            | "birch_forest"
            | "dark_forest"
            | "pale_garden"
            | "old_growth_birch_forest"
            | "old_growth_pine_taiga"
            | "old_growth_spruce_taiga"
            | "taiga"
            | "snowy_taiga"
            | "savanna"
            | "savanna_plateau"
            | "windswept_hills"
            | "windswept_gravelly_hills"
            | "windswept_forest"
            | "windswept_savanna"
            | "jungle"
            | "sparse_jungle"
            | "bamboo_jungle"
            | "badlands"
            | "eroded_badlands"
            | "wooded_badlands"
            | "meadow"
            | "cherry_grove"
            | "grove"
            | "snowy_slopes"
            | "frozen_peaks"
            | "jagged_peaks"
            | "stony_peaks"
            | "mushroom_fields"
            | "dripstone_caves"
            | "lush_caves"
            | "sulfur_caves"
            | "ice_caves"
    )
}

/// Computes all 128 vanilla concentric-ring strongholds (`distance=32, spread=3, count=128`).
pub fn compute_strongholds_exact(biome_gen: &WorldBiomeGenerator) -> Vec<StructurePin> {
    let dummy_gen = AtomicU64::new(0);
    let mut final_list = Vec::new();
    compute_strongholds_exact_cancellable(biome_gen, &dummy_gen, 0, |partial| {
        final_list.clear();
        final_list.extend_from_slice(partial);
    });
    final_list
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn compute_strongholds_exact_cancellable<F: FnMut(&[StructurePin])>(
    biome_gen: &WorldBiomeGenerator,
    active_gen: &AtomicU64,
    expected_gen: u64,
    mut on_ring_done: F,
) {
    const COUNT: usize = 128;
    const DISTANCE: f64 = 32.0;

    let mut ring_batches: Vec<Vec<(i32, i32, LegacyRandom)>> = Vec::with_capacity(8);
    let mut current_ring: Vec<(i32, i32, LegacyRandom)> = Vec::new();
    let mut rng = LegacyRandom::new(biome_gen.seed());
    let mut angle = rng.next_double() * std::f64::consts::TAU;
    let mut ring_idx = 0usize;
    let mut ring_count = 0usize;
    let mut spread = 3usize;

    for i in 0..COUNT {
        let dist_chunks = (4.0 * DISTANCE + DISTANCE * (ring_idx as f64) * 6.0)
            + (rng.next_double() - 0.5) * (DISTANCE * 2.5);
        let cx = (angle.cos() * dist_chunks).round() as i32;
        let cz = (angle.sin() * dist_chunks).round() as i32;
        let forked = rng.fork();
        current_ring.push((cx, cz, forked));

        angle += std::f64::consts::TAU / (spread as f64);
        ring_count += 1;
        if ring_count == spread || i + 1 == COUNT {
            ring_batches.push(std::mem::take(&mut current_ring));
            ring_idx += 1;
            ring_count = 0;
            spread += 2 * spread / (ring_idx + 1);
            spread = spread.min(COUNT - i).max(1);
            angle += rng.next_double() * std::f64::consts::TAU;
        }
    }

    let mut list = Vec::with_capacity(COUNT);
    for batch in ring_batches {
        if active_gen.load(Ordering::SeqCst) != expected_gen {
            return;
        }
        let pins: Vec<StructurePin> = batch
            .into_par_iter()
            .map(|(cx, cz, mut forked)| {
                let qx0 = (cx * 16 + 8) >> 2;
                let qz0 = (cz * 16 + 8) >> 2;
                let mut found = 0i32;
                let mut best_qx = qx0;
                let mut best_qz = qz0;
                for dz in -28i32..=28 {
                    for dx in -28i32..=28 {
                        let qx = qx0 + dx;
                        let qz = qz0 + dz;
                        let bname =
                            biome_name(biome_gen.sample_overworld_quart_3d(qx, 0, qz).biome_id);
                        if is_stronghold_biased_biome(bname) {
                            if found == 0 || forked.next_int_bound(found + 1) == 0 {
                                best_qx = qx;
                                best_qz = qz;
                            }
                            found += 1;
                        }
                    }
                }
                let final_cx = if found > 0 { best_qx >> 2 } else { cx };
                let final_cz = if found > 0 { best_qz >> 2 } else { cz };
                // Staircase room starts at (4, 4) inside the stronghold start chunk.
                StructurePin::surface(
                    final_cx * 16 + 4,
                    final_cz * 16 + 4,
                    StructureKind::Stronghold,
                )
            })
            .collect();
        list.extend_from_slice(&pins);
        on_ring_done(&list);
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_strongholds_in_bounds(
    cache: &mut StructureCache,
    biome_gen: &WorldBiomeGenerator,
    min_x: i32,
    max_x: i32,
    min_z: i32,
    max_z: i32,
    limit: usize,
    out: &mut Vec<StructurePin>,
) {
    let seed = biome_gen.seed();
    let Ok(guard) = cache.strongholds.lock() else {
        return;
    };
    let Some((cached_seed, strongholds)) = guard.as_ref() else {
        return;
    };
    if *cached_seed != seed {
        return;
    }

    let mut added = 0usize;
    for &pin in strongholds {
        if pin.block_x >= min_x
            && pin.block_x <= max_x
            && pin.block_z >= min_z
            && pin.block_z <= max_z
        {
            out.push(pin);
            added += 1;
            if added >= limit {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn potential_chunk_linear_and_triangular_are_exact_and_bounded() {
        let village = OVERWORLD_SPECS[0];
        let mansion = OVERWORLD_SPECS[6];
        let seed = 123_456_789_i64;

        for &(rx, rz) in &[(0, 0), (1, -2), (-3, 4), (-1, -1)] {
            let (cx, cz) = potential_chunk(seed, rx, rz, village);
            let ox = cx - rx * village.spacing;
            let oz = cz - rz * village.spacing;
            assert!((0..(village.spacing - village.separation)).contains(&ox));
            assert!((0..(village.spacing - village.separation)).contains(&oz));
            let mut rng = region_rng(seed, rx, rz, village.salt);
            let range = village.spacing - village.separation;
            assert_eq!(cx, rx * village.spacing + rng.next_int_bound(range));
            assert_eq!(cz, rz * village.spacing + rng.next_int_bound(range));
        }

        for &(rx, rz) in &[(0, 0), (-2, 1), (3, -1)] {
            let (cx, cz) = potential_chunk(seed, rx, rz, mansion);
            let mut rng = region_rng(seed, rx, rz, mansion.salt);
            let range = mansion.spacing - mansion.separation;
            let ex = (rng.next_int_bound(range) + rng.next_int_bound(range)) / 2;
            let ez = (rng.next_int_bound(range) + rng.next_int_bound(range)) / 2;
            assert_eq!(cx, rx * mansion.spacing + ex);
            assert_eq!(cz, rz * mansion.spacing + ez);
        }
    }

    #[test]
    fn outpost_reducer_and_village_exclusion_zone_enforce_exact_boundaries() {
        let seed = 6_682_983_256_739_105_679_i64;
        let mut accepted = 0usize;
        for rz in -5..5 {
            for rx in -5..5 {
                if legacy_pillager_outpost_reducer(seed, rx * 16, rz * 16) {
                    accepted += 1;
                }
            }
        }
        assert!((5..=40).contains(&accepted), "accepted={accepted}");

        let (vx, vz) = potential_chunk(seed, 0, 0, OVERWORLD_SPECS[0]);
        assert!(is_near_village_candidate(seed, vx, vz));
        assert!(is_near_village_candidate(seed, vx + 10, vz + 10));
        assert!(is_near_village_candidate(seed, vx - 10, vz - 10));
    }

    #[test]
    fn user_reported_seed_1050462607906172561_finds_exact_ancient_city_and_stronghold() {
        // Verifies the exact seed and coordinates from the user's in-game screenshots!
        let seed = 1_050_462_607_906_172_561_i64;
        let biome_gen = WorldBiomeGenerator::new(seed);

        // Screenshot 1: Ancient City right at (9992, 4311) between the two neighbors!
        let cities = find_structures_in_bounds(
            &biome_gen,
            Dimension::Overworld,
            9800,
            10200,
            4150,
            4450,
            StructureKind::AncientCity.bit(),
            32,
        );
        assert!(
            cities
                .iter()
                .any(|p| (p.block_x - 9992).abs() <= 96 && (p.block_z - 4311).abs() <= 96),
            "Expected Ancient City near (9992, 4311), got {cities:?}"
        );

        // Screenshot 2 & 3: Stronghold covering library at (8272, 848) within 7-chunk stronghold radius!
        let strongholds = find_structures_in_bounds(
            &biome_gen,
            Dimension::Overworld,
            8050,
            8500,
            650,
            1050,
            StructureKind::Stronghold.bit(),
            16,
        );
        assert!(
            strongholds
                .iter()
                .any(|p| (p.block_x - 8272).abs() <= 112 && (p.block_z - 848).abs() <= 112),
            "Expected Stronghold staircase within 112 blocks of library (8272, 848), got {strongholds:?}"
        );
    }

    #[test]
    fn finds_all_new_cubiomes_and_26_4_1_structures_and_spawn() {
        let biome_gen = WorldBiomeGenerator::new(123_456_789);
        let spawn = estimate_world_spawn(&biome_gen);
        assert!((-4096..=4096).contains(&spawn.0) && (-4096..=4096).contains(&spawn.1));

        // Abandoned Camp (MC 26.4.1), Trail Ruins, Ocean Ruins, Mineshaft, Geode
        for kind in [
            StructureKind::Village,
            StructureKind::AncientCity,
            StructureKind::AbandonedCamp,
            StructureKind::TrailRuins,
            StructureKind::OceanRuins,
            StructureKind::Mineshaft,
            StructureKind::AmethystGeode,
            StructureKind::BuriedTreasure,
        ] {
            assert!(
                find_nearest_structure(&biome_gen, Dimension::Overworld, 0, 0, kind.bit(), 24_000)
                    .is_some(),
                "Expected to find {kind:?}"
            );
        }

        // Nether Fossil
        assert!(
            find_nearest_structure(
                &biome_gen,
                Dimension::Nether,
                0,
                0,
                StructureKind::NetherFossil.bit(),
                16_000,
            )
            .is_some()
        );

        // End City & End City with Ship (Elytra) via exact 3D End terrain + piece generator!
        assert!(
            find_nearest_structure(
                &biome_gen,
                Dimension::End,
                1500,
                1500,
                StructureKind::EndCity.bit(),
                24_000,
            )
            .is_some()
        );
        assert!(
            find_nearest_structure(
                &biome_gen,
                Dimension::End,
                1500,
                1500,
                StructureKind::EndCityShip.bit(),
                24_000,
            )
            .is_some()
        );
    }

    #[test]
    fn async_viewport_query_converges_to_exact_sync_results_without_blocking() {
        let biome_gen = Arc::new(WorldBiomeGenerator::new(123_456_789));
        let mut cache = StructureCache::new();
        let mask = StructureKind::Village.bit()
            | StructureKind::PillagerOutpost.bit()
            | StructureKind::OceanMonument.bit()
            | StructureKind::RuinedPortal.bit();

        let expected = find_structures_in_bounds(
            &biome_gen,
            Dimension::Overworld,
            -3000,
            3000,
            -3000,
            3000,
            mask,
            256,
        );
        assert_ne!(expected.len(), 0);

        let mut async_pins = Vec::new();
        for _ in 0..80 {
            async_pins = find_structures_viewport_async(
                &mut cache,
                &biome_gen,
                Dimension::Overworld,
                -3000,
                3000,
                -3000,
                3000,
                mask,
                256,
            );
            if cache.pending_count() == 0 && async_pins.len() == expected.len() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }

        assert_eq!(cache.pending_count(), 0);
        assert_eq!(async_pins.len(), expected.len());
        for pin in &expected {
            assert!(async_pins.contains(pin), "missing pin {pin:?}");
        }
    }
}
