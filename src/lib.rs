#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]
mod audio;
#[cfg(feature = "bench")]
mod bench;
pub mod domain;
mod live;
mod local;
mod observation;
mod profiles;
pub mod session;
mod startup;
mod storage;
mod ui;
pub use live::LivePlaybacks;
pub use observation::{PlaybackIds, PlaybackObservation};
pub use profiles::{ProfileReport, load_profiles};
pub use startup::{Startup, load_catalog};
pub use storage::{LoadHistoryError, ProfileProblem, load_history};
pub use ui::run;
