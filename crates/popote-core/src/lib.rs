//! Popote core: data contracts shared by every pipeline stage, Cooklang
//! rendering/validation, text normalization and the dice-roll algorithm.
//!
//! The contracts in [`contracts`] are the *only* coupling between stages:
//! each stage reads one contract and writes the next one, serialized as JSON.

pub mod contracts;
pub mod cook;
pub mod roll;
pub mod select;
pub mod substitute;
pub mod text;

pub use contracts::*;
