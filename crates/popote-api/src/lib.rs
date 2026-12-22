//! HTTP API over a Popote snapshot (`popote export`), read from the disk.

pub mod dto;
pub mod error;
pub mod limit;
pub mod routes;
pub mod store;

pub use routes::{App, router};
