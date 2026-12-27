//! Deterministic, seed-based multi-threaded speculative terrain generation.

pub mod noise;
pub mod seed;
pub mod terrain;

pub use seed::{WorldSeed, chunk_seed, java_string_hash, splitmix64};
pub use terrain::{generate_chunks_parallel, generate_surface_chunk};
