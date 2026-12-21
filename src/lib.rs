#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]
mod audio;
#[cfg(feature = "bench")]
mod bench;
pub mod domain;
mod local;
pub mod session;
mod storage;
mod ui;
pub use storage::{LoadHistoryError, load_history};
pub use ui::run;
