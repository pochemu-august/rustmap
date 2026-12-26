# C-ABI & Java FFM Contract

> **Languages:** English | [Русский](../ru/ffi-abi.md)

This document defines the binary contract between `map-ffi` (`rustmap3d_native`) and `FfmNativeBridge` (`ABI_VERSION = 1`).

---

## Safety & Ownership Rules

1. **No unwinding across FFI:** Every `extern "C"` entry point wraps its body in `std::panic::catch_unwind`, returning `Rm3dStatus::Panic` (`4`) or `NULL` if an internal panic occurs.
2. **Paired heap ownership:** Every pointer allocated by Rust and returned to Java has a dedicated release function and increments an atomic `LIVE_OBJECTS` counter on creation and decrements it on release:
   - `rm3d_context_new() -> *mut Rm3dContext` ↔ `rm3d_context_free(*mut Rm3dContext)`
   - `rm3d_context_describe(*const Rm3dContext) -> *mut Rm3dBytes` ↔ `rm3d_bytes_free(*mut Rm3dBytes)`
   - Passing `NULL` to any `*_free` function is a safe no-op.
3. **Borrowed inputs:** Pointers passed from Java to Rust (`key: *const u8`, `out: *mut Rm3dPlayerInfo`) are accessed only during the synchronous FFI call and are never retained by Rust.
4. **Thread confinement:** `Rm3dContext` is single-owner and not synchronized internally; callers must not invoke mutating functions concurrently on the same `Rm3dContext*`.

---

## Data Layouts

### `Rm3dStatus` (`i32`)

| Value | Variant | Meaning |
| ---: | :--- | :--- |
| `0` | `Ok` | Call succeeded |
| `1` | `NullPointer` | A required pointer (`ctx` or `out`) was `NULL` |
| `2` | `InvalidArgument` | Coordinate was `NaN`/`±∞` or outside `±30,000,000` |
| `3` | `UnknownDimension` | Dimension id is not `0` (Overworld), `1` (Nether), or `2` (End) |
| `4` | `Panic` | Internal Rust panic caught at FFI boundary |

### `Rm3dPlayerInfo` (`#[repr(C)]`, 56 bytes, alignment 4)

| Byte Offset | Field | C / Rust Type | Java `ValueLayout` | Description |
| ---: | :--- | :--- | :--- | :--- |
| `0` | `block_x` | `i32` | `JAVA_INT` | Floored foot block X |
| `4` | `block_y` | `i32` | `JAVA_INT` | Floored foot block Y |
| `8` | `block_z` | `i32` | `JAVA_INT` | Floored foot block Z |
| `12` | `chunk_x` | `i32` | `JAVA_INT` | `block_x >> 4` |
| `16` | `chunk_z` | `i32` | `JAVA_INT` | `block_z >> 4` |
| `20` | `region_x` | `i32` | `JAVA_INT` | `chunk_x >> 5` |
| `24` | `region_z` | `i32` | `JAVA_INT` | `chunk_z >> 5` |
| `28` | `section_y` | `i32` | `JAVA_INT` | `block_y >> 4` |
| `32` | `facing` | `i32` | `JAVA_INT` | `0`=South, `1`=West, `2`=North, `3`=East |
| `36` | `dimension` | `i32` | `JAVA_INT` | `0`=Overworld, `1`=Nether, `2`=End |
| `40` | `flags` | `u32` | `JAVA_INT` | Bit `0` (`1`): inside dimension build height |
| `44` | `update_count` | `u32` | `JAVA_INT` | Wrapping count of valid updates |
| `48` | `yaw` | `f32` | `JAVA_FLOAT` | Normalized yaw `[0, 360)` |
| `52` | `pitch` | `f32` | `JAVA_FLOAT` | Clamped pitch `[-90, 90]` |

---

## Exported Symbols (ABI v1)

- `uint32_t rm3d_abi_version(void)` — returns `1`.
- `uint64_t rm3d_live_objects(void)` — returns count of unreleased FFI handles.
- `Rm3dContext* rm3d_context_new(void)` — allocates a new session context.
- `void rm3d_context_free(Rm3dContext* ctx)` — frees `ctx` (`NULL` safe).
- `int32_t rm3d_dimension_from_key(const uint8_t* key, size_t len)` — resolves UTF-8 registry key to `0..=2`, `-1` (`DIMENSION_UNKNOWN`), or `-2` (`DIMENSION_INVALID_INPUT`).
- `int32_t rm3d_player_update(Rm3dContext* ctx, double x, double y, double z, float yaw, float pitch, int32_t dimension, Rm3dPlayerInfo* out)` — validates pose, updates context, writes `out` (supports unaligned `out`).
- `Rm3dBytes* rm3d_context_describe(const Rm3dContext* ctx)` — allocates UTF-8 summary buffer (`NULL` if no update recorded yet).
- `const uint8_t* rm3d_bytes_ptr(const Rm3dBytes* bytes)` / `size_t rm3d_bytes_len(const Rm3dBytes* bytes)` / `void rm3d_bytes_free(Rm3dBytes* bytes)` — inspects and releases an `Rm3dBytes` buffer.
