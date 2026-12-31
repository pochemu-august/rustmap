# Changelog

All notable changes to **RustMap** are documented in this file.

## [1.0.0] - 2026-12-31

### Added
- **Realistic Top-Down Terrain View (`T` / `RM_OVERLAY_TERRAIN_VIEW`, C-ABI v12):**
  - New procedural top-down surface synthesizer (`rust-core/map-gen/src/terrain.rs`) powered by an `O(1)` analytical continuous Overworld spline height solver (`continuous_surface_height`), rendering unexplored seed regions as if chunks were already loaded from above:
    - **Ocean Bathymetry & Frozen Ocean Icebergs:** Smooth depth shading from sandy/gravel coastal shelves to abyssal trenches, plus procedural snow-capped icebergs & packed-ice floes with SE water drop-shadows in `Frozen Ocean` / `Deep Frozen Ocean` / `Frozen River`.
    - **Procedural Forest Canopies:** Biome-specific tree crowns (spruce over podzol/snow, oak/birch, dense dark oak, pale oak, sakura cherry blossoms, tropical jungle/bamboo, acacia) with NW directional sun highlights, clearings, and ground drop-shadows.
    - **Beaches, Mountain Cliffs, Strata & Dimensions:** Sandy/stony/snowy shorelines, exposed cliff stone on steep gradients, 17-band Badlands terracotta strata, altitude snowlines, glowing Nether lava basins, and crisp End outer-island coastlines & chorus blooms.
  - Enabled by default and toggleable instantaneously (`0 ms`) against Classic Biome Palette via **`T`** or the right layer dock (both styles coexist in `TileCache`).
- **Progressive Multi-Resolution LOD Pyramid & Bilinear Upscaling:**
  - `rm_render_2d_map` prioritizes coarse overview parent tiles (`zoom + 2`) ahead of fine center-out tiles so jumping or zooming anywhere across `±30,000,000` fills the entire screen in `< 1 ms` and progressively sharpens (`6 → 4 → 2 → 0`) with smooth within-tile bilinear parent filtering and 220 ms smoothstep crossfade.
- **Seamless 240 ms Real-Chunk Replacement:**
  - Newly explored real chunks (containing exact small lava ponds, cave openings, torches, and player builds) smoothly dissolve over the predicted top-down terrain over 240 ms (`recent_chunks` in `RmContext`) with zero visual pop-in.
- **Immersive MinecraftSearch-Inspired Dark-Emerald Floating UI (`WorldMapScreen`, `Map2dCamera`):**
  - **Dynamic Top & Left Coordinate Rulers** (`X →`, `Z ↓`) with adaptive world-block intervals and highlighted `0` axes.
  - **Top-Left Command Bar:** Click-to-copy Seed pill, **3-Dimension Preview Switcher** (`Overworld` / `Nether` / `The End` with automatic `÷8 / ×8` portal coordinate scaling), inline **`X / Z / Go!`** coordinate jump boxes, and Crosshair Center-on-Player button.
  - **Left Animated Tool Rail & Right Layer/Zoom Dock:** Smooth cubic slide-out drawer (`Structures`, `Biomes`, `Waypoints`, `Settings`), emerald-lit quick layer toggles, and bottom-right `+ / −` zoom buttons.
  - **Bottom Quick-Structure Dock & Live Cursor Swatch Pill:** Centered 1-click horizontal structure icon bar + live **`X: ... Z: ... ■ Biome`** readout with colored biome swatch square.
  - **Smooth Camera & Radar Effects:** Cursor-anchored exponential zoom glide, animated `flyTo` transitions, pin hover lift & glow halo, and dual expanding emerald radar pulse rings on located targets.

## [0.9.0] - 2026-12-30

### Performance
- **Eliminated 42 ms WASD Panning Spikes (Async Background Structure Worker, C-ABI v11):** `rm_find_structures` is now 100% non-blocking on the render thread (`< 0.05 ms` read from a two-generation 131k-entry `RegionStore`), queuing uncached regions onto a dedicated `rayon` background worker (`rustmap-struct-worker`) with automatic stale-viewport cancellation and `pending_structures` notification.
- **20–60× Faster Frame Compositing (`TileRowCursor` & Scanline Chunk Caching):** Replaced per-pixel integer divisions and repeated `HashMap` probes in `rm_render_2d_map` with bitwise division-free `TileRowCursor` and per-scanline horizontal caches for `WorldCache` chunk surfaces and slime chunks; expanded `TileCache` capacity to `2,048` tiles with 32-tile batches.
- **`O(1)` Surface-Only `WorldCache` (~10× Lower RAM):** Migrated `WorldCache` from `BTreeMap` + full 3D `ChunkData` retention to an `O(1)` `HashMap` + lazy-timestamp `VecDeque` LRU storing only `2 KiB` `SurfaceChunk` slices (~32 MiB for 16,000 explored chunks).
- **4.7× Faster Village & Monument Solvers:** Deduplicated `LegacyRandom` seeding and `(qx, qz)` R-tree lookups across the 5 village pools in `viable_village_variant`, and added 8-point corner/midpoint fast rejection in `is_viable_monument`.
- **Eliminated Redundant Per-Frame Java FFI Calls:** Added 4×4 quart caching for cursor biome readouts, stationary player pose caching, fast-path vanilla dimension ID resolution, cached spawn estimation, single-snapshot per-frame `CacheStats`, and steady disk-cache drain budgets while panning.

### Security, Quality & Cleanup
- **Hardened Disk & FFI Deserializers:** Added Windows reserved device-name & 96-char length guards in `WorldMapDiskStorage.sanitize`, capped `.rmr` single-chunk gzip payloads to `64 KiB` (`<= 1,024` chunks/region), and isolated per-line parsing in `deaths.txt` / `waypoints.txt`.
- **Expanded Verification Suite:** Verified `map-core` under `cargo +nightly miri test` (0 UB, 0 leaks) and `cargo mutants`, expanded C-ABI v11 leak tests (`ffi_leaks.rs`), and added `StorageAndConfigSecurityTest` (JUnit 5).
- **Removed Final `rustmap3d` / `Rm3d` Leftovers:** Renamed Gradle `rootProject.name` to `rustmap` (`LICENSE_rustmap`), cleaned remaining `Rm3d` identifiers/comments, and refreshed bilingual documentation (`README.md`, `README.ru.md`, `docs/en/*`, `docs/ru/*`).

## [0.8.0] - 2026-12-30

### Added
- **Full Safe-Rust Port of `cubiomes` Engine (`map-gen/src/cubiomes_ext.rs`) + Minecraft 26.4.1 Extensions:**
  - **All 26 Structures & Features:** Added **Buried Treasure**, **Mineshaft** (with Badlands surface variant), **Ocean Ruins**, **Trail Ruins**, **Abandoned Camp** (new in MC 26.4.1), **Amethyst Geode** (with exact Y), **Desert Well**, **Nether Fossil**, **End City (with Elytra Ship)** via full recursive `EndCityPieces` collision solver, and **End Gateway**.
  - **Exact Jigsaw & Rotated Bounding-Box Solvers:** Ported `cubiomes` `getVariant` + `isViableStructurePos` + `isViableStructureTerrain` + 3D `EndSurfaceNoise` (`isViableEndCityTerrain`) for **Ancient City** (rotated `city_center`/`city_anchor` at `Y = -27`), **Village** (all 5 biome pools + **Zombie/Abandoned Village** detection), **Bastion Remnant** (**Treasure Bastion** detection + 1.18+ Fortress fallback in `basalt_deltas`), **Pillager Outpost** (`±15` rotated sample), **Trial Chambers** (exact `Y` in `-40..-20`), **Ocean Monument** (`Y = 36` deep ocean + 29-block ocean/river volume), **Igloo** (**Basement** detection), **Ruined Portal** (**Giant** & **Underground** flags), and **Shipwreck** (**Beached** flag).
  - **Exact Seed World Spawn Estimator (`rm_estimate_spawn`, C-ABI v10):** Ported `cubiomes` 1.21.2+ `estimateSpawn` + `11×11` dry-land `getSpawn` refinement.
  - **mcseedshare-style In-Game Atlas Tools:** Typed `X, Z` coordinate jump right from the search bar, **Nether ↔ Overworld (`÷8 / ×8`) coordinate calculator** in the right-click menu, rich structure tooltips with variant tags, `Y` height, and distance (`m`) from player, and smart RMB snapping + underground `Y` teleportation.
  - **All 66 MC 26.4.1 Biomes in Biome Finder:** Added `Lush Caves`, `Dripstone Caves`, `Sulfur Caves` (26.4.1), and `Ice Caves` (26.4.1).
  - Bundled `THIRD_PARTY_NOTICES.md` preserving the MIT attribution for `Cubitect/cubiomes`.

### Fixed
- **100% Exact MC 26.4.1 Stronghold Placement:** Added all 4 non-deep-dark cave biomes (`dripstone_caves`, `lush_caves`, `sulfur_caves`, `ice_caves`) from MC 26.4.1's `#minecraft:stronghold_biased_to` tag, resolving Stronghold staircase offsets at `Y = 0`.
- **Ancient City Pin Accuracy:** Fixed missing center Ancient Cities caused by sampling `Y = -51` without Jigsaw `city_anchor` rotation instead of exact `Y = -27` rotated `city_center`.

## [0.7.0] - 2026-12-30

### Added
- **Clean-room Minecraft 26.4.1 Terrain Spline Engine (`map-gen/src/splines.rs`):** Pure Rust implementation of Overworld cubic Hermite splines (`offset`, `factor`), exact 3D `depth(x, y, z)`, and `preliminary_surface_level(x, z)` directly from Minecraft 26.4.1 worldgen JSON specs (100% original Rust code, zero third-party engine code copied).
- **Full 3D Overworld Cave Biomes (Minecraft 26.4.1):** Added full 3D climate R-tree with `depth = 0.0 / 1.0` layers plus all 5 MC 26.4.1 underground biomes (`dripstone_caves`, `lush_caves`, `deep_dark`, and new 26.4.1 `sulfur_caves` & `ice_caves`).
- **Stronghold Parity Test against MC 26.4.1:** Verified 128-ring Stronghold placement directly against vanilla `MultiNoiseBiomeSource.findBiomeHorizontal` + `RandomState` in `VanillaBiomeParityTest`.

### Fixed
- **Stronghold 128-ring accuracy (122+/128 exact chunk match, rayon-parallelized):** Fixed 3 exact vanilla placement rules — per-stronghold `LegacyRandom::fork()`, `y = 0` 3D depth evaluation, full `[-28..=28]^2` scan when `findClosest = false`, and short-circuiting `nextInt(1)` on the first match.
- **Ancient City, Mansion, Village & Temple accuracy:** Ancient Cities now use the exact 3D `deep_dark` biome at `Y = -51` via `overworld/depth`; Mansions, Villages, Desert Pyramids, and Jungle Temples validate `preliminary_surface_level` against sea level.
- **Realistic 2D hillshading:** Seed-map shading now derives relief directly from the exact vanilla `overworld/offset` terrain spline.

## [0.6.0] - 2026-12-30

### Added
- **Mod Settings Screen (`RustMapConfigScreen`) & Mod Menu integration:** Accessible both from Minecraft's **Mods** tab (Mod Menu) and directly from the **Settings** button in the in-game map toolbar. Persists all preferences to `config/rustmap.properties`.
- **Flexible Configuration:** Configure structure prediction on/off, structure/biome search radius (`16k / 32k / 48k / 64k`), max structure pins (`128 / 256 / 320 / 512`), chunk extraction budget (`4 / 8 / 16` per tick), disk cache on/off, UI click sounds, and default layer/marker toggles.
- **Structure Prediction Disclaimer:** Structure prediction is now **disabled by default**. Enabling it (in Settings or in the `Structs` tab) displays a clear warning modal explaining that coordinates are approximate seed-based predictions, not guaranteed worldgen placements.

## [0.5.3] - 2026-12-30

### Fixed
- **Exact Stronghold 128-ring placement with 0ms main-thread stall:** Restored exact 1-quart vanilla `BiomeSource.findBiomeHorizontal` reservoir sampling using the exact MC 26.4.1 `#minecraft:stronghold_biased_to` biome tag, computed asynchronously on a dedicated background thread when the world seed is set (so opening the map with `M` never freezes while keeping all 128 strongholds synchronized).

## [0.5.2] - 2026-12-30

### Performance
- **150–250× faster real-chunk extraction (`LoadedChunkExtractor`):** Switched from scanning full 3D chunk volumes (65,536+ blocks/chunk, which triggered massive `Biome Blend = 7` CPU spikes down to 8 FPS) to **surface-only scanning** (at most 256 surface blocks/chunk) with 1–3 sparse sections instead of 15–20. Also shrinks `.rmr` disk cache files by ~8×.
- **Eliminated `M`-key open freeze:** Replaced the 415k-sample 1-quart Stronghold scan with a fast 4-quart scan (< 5 ms total on seed init, 0 main-thread stalls).

### Improved
- **Smooth 220ms tile crossfade (`TileCache`):** Newly rendered seed-map tiles now smoothly crossfade (smoothstep eased) over parent fallback tiles in Rust instead of popping in abruptly, with no fullscreen dark veil.
- **Cleaner Ancient City detection:** Tightened `AncientCity` threshold (`erosion <= -0.55` center, `<= -0.45` across ±24-block footprint) to eliminate false positives on shallow mountain ridges.

## [0.5.1] - 2026-12-29

### Fixed
- **Ancient City & Deep Dark restored:** Added exact vanilla underground `deep_dark` check (`erosion <= -0.375` under continental land at `y = -51`) in `WorldBiomeGenerator::is_deep_dark_at`, fixing missing Ancient City pins and Deep Dark biome search.
- **Stronghold 128-ring RNG synchronization:** Implemented exact vanilla `BiomeSource.findBiomeHorizontal` reservoir sampling on the shared ring `LegacyRandom` so all 128 strongholds stay synchronized across rings.
- **Structure zoom clustering & Temple accuracy:** Expanded `DesertPyramid` (`±14`) and `JungleTemple` (`±12`) 8-point footprint checks, raised viewport structure quota to 640 (`per_kind >= 48`), and tiered dense structures (`Shipwreck`, `RuinedPortal`, `TrialChambers`, `Igloo`) to `<= 8 b/px` to prevent center-screen clustering.

### Added
- **Drawer scrollbar:** Sleek 3px obsidian scrollbar in Structures, Biomes, and Waypoints tabs whenever lists overflow.
- **Delete death points:** Death points now appear in the `Points` tab with `[TP]` and `[×]` delete buttons (persisted & suppressed from re-adding via vanilla `lastDeathLocation`).
- **Smooth map open fade-in & faster loading:** 180ms eased fade-in veil on screen open, larger tile worker batches (`20`), and boosted chunk extraction (`16/tick`) & disk cache restore (`48/tick`) while the map screen is open.

## [0.5.0] - 2026-12-29

### Added
- **Custom Waypoints (`Points` tab & RMB menu):** Create, color-code (8 presets), icon-pick (8 Minecraft items), toggle visibility, teleport to, and delete custom waypoints per world & dimension, persisted in `<gameDir>/rustmap/worlds/<worldId>/waypoints.txt`.
- **Biome Finder (`Biomes` tab):** Search any of the 62 vanilla Overworld, Nether, and End biomes (including 3D `Deep Dark` at `Y -51`) and jump straight to the nearest match via Rust `rm_find_nearest_biome` (C-ABI v9).
- **5 New Vanilla Structures:** Added **Stronghold** (exact 128 concentric rings), **Trial Chambers**, **Shipwreck**, **Ruined Portal** (Overworld & Nether), and **Igloo** with real Minecraft item icons.
- **Xaero-style Chunk Grid (`G`):** Crisp 1px 16×16 chunk borders and highlighted 512×512 region borders rendered natively in Rust.
- **Slime Chunks Overlay:** Exact vanilla Overworld slime-chunk highlight (`WorldgenRandom.seedSlimeChunk`), toggleable from the drawer.
- **3-Tab Scrollable Side Drawer (`F`):** Unified `Structs | Biomes | Points` tabs with mouse-wheel scrolling.

## [0.4.4] - 2026-12-29

### Fixed
- **Nether real-chunk surface rendering:** Automatically skips the bedrock/netherrack roof (`y <= 122`) down to the first air cavity and renders the actual Nether cave floor, lava lakes, fortresses, and bastions instead of a solid gray bedrock sheet.
- **Nether Fortress vs Bastion Remnant accuracy:** Replaced the region RNG pick with vanilla `WorldgenRandom.setLargeFeatureSeed(seed, chunkX, chunkZ)` (`nextInt(5) < 2`), eliminating Fortress/Bastion swaps.
- **The End center void ring:** Renders the central dragon island (`r <= 112`) surrounded by the real inner void ring (`112 < r < 1024`) with a subtle outer-island boundary ring at `r = 1024` instead of a giant solid yellow circle.
- **End City accuracy & zoom clutter:** Requires `end_highlands` plateau (`relief >= 0.30`) with surrounding island support to filter out low `end_midlands` false positives, and hides dense End City icons at wide zoom levels (`> 20 b/px`).
- **Stuck map-drag on world join:** Added explicit `mapDragging` state tracking so opening the map right after creating/joining a world never pans automatically as if LMB were held.

## [0.4.3] - 2026-12-28

### Added
- Custom 256×256 pixel-art RustMap mod icon (`assets/rustmap/icon.png`).
- Localized **Mod Menu** title, summary, description (EN + RU), and GitHub Releases link.

## [0.4.2] - 2026-12-28

### Fixed
- **Ancient City 3D depth sampling:** Samples Overworld 6D climate at `depth = 1.1` (`y = -51`) and validates surrounding `deep_dark` footprint.
- **Structure footprint validation:** Corner-biome checks for Desert Pyramids, Jungle Temples, Swamp Huts, Ocean Monuments, Woodland Mansions (including `pale_garden`), and Villages to eliminate riverbank/coast false positives.
- **Seamless real-chunk biome borders:** Waits for all 4 orthogonal neighbors before extracting a chunk so Minecraft's 5×5 biome blend produces zero 16-block stripes.

## [0.4.1] - 2026-12-28

### Fixed
- Exact vanilla `PillagerOutpost` rules (`frequency = 0.2` via `legacy_type_1` + 10-chunk village exclusion zone).
- Removed icon flicker during panning and wide-zoom structure cutoff.
- Optimized tile batching, disk cache tick budget, and texture resolution (`MAX_TEXTURE_DIM = 800`) to eliminate panning and world-join stutters.

## [0.4.0] - 2026-12-28

### Added
- **Persistent disk cache:** Saves explored chunks per world & dimension as compressed 32×32 region files (`<gameDir>/rustmap/worlds/`) plus persisted death points.
- **Obsidian Dark UI:** Unified dark palette across toolbar, filter drawer, tooltips, and RMB context menu, pill toggle switches, UI click sounds, and clickable top-right seed info.
- **Per-region Rust `StructureCache`** and GitHub Actions CI/CD workflows.
