//! Read-only playback observation on a caller-supplied PipeWire socket.
//!
//! Drive one [Connection] on its owner thread. Enqueue **all** [Message]s
//! in order, including sync replies. Drain the queue before iterating again.
//! Apply events with their original epoch. After playback inventory loss, discard the
//! connection and start discovery on a fresh socket with a higher epoch.

mod connection;
mod graph;
mod props;

use audio_engine::{Epoch, Event};
pub use connection::Connection;
pub use pipewire::Error;

/// One callback for the owner's queue. A sync reply may produce an event
/// when processed. Apply it at the reply's position in the queue.
#[derive(Debug)]
pub enum Message {
    /// A raw playback or graph event, including connection loss or an inventory gap.
    Audio(Epoch, Event),
    /// Pass both fields to [Connection::done] in reception order.
    Done(Epoch, i32),
}

#[cfg(test)]
mod tests;
