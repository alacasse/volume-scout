#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]
mod audio;
#[cfg(feature = "bench")]
mod bench;
pub mod domain;
mod live;
mod local;
mod observation;
pub mod session;
mod startup;
mod storage;
mod ui;
pub use live::LivePlaybacks;
pub use observation::{PlaybackIds, PlaybackObservation};
pub use startup::{Startup, load_catalog};
pub use storage::{LoadHistoryError, load_history};
pub use ui::run;
