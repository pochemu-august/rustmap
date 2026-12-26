//! Deterministic, seed-based speculative terrain generation.
//!
//! Phase 0 provides only the seed handling and deterministic hashing primitives that the
//! terrain generator (Phase 4) is built upon.

pub mod seed;

pub use seed::{WorldSeed, chunk_seed, java_string_hash, splitmix64};
