# Changelog

All notable changes to **RustMap** are documented in this file.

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
