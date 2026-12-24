//! A host supplies its own socket and receives each change before the next.
use audio_engine::{Engine, Epoch, Inventory, Transition};
use audio_pipewire::{Connection, Error, Message};
use std::{os::unix::net::UnixStream, sync::mpsc, time::Duration};

/// Observe one connection until loss, a gap, or the caller stops listening.
pub fn observe(
    socket: UnixStream,
    mut visit: impl FnMut(&Transition, &Engine) -> bool,
) -> Result<(), Error> {
    let epoch = Epoch(1);
    let mut engine = Engine::new(epoch);
    let (send, receive) = mpsc::channel();
    let mut connection = Connection::new(socket, epoch, move |message| {
        let _ = send.send(message);
    })?;
    while engine.inventory() != Inventory::Lost {
        let Ok(message) = receive.try_recv() else {
            connection.iterate(Duration::from_millis(10));
            continue;
        };
        let (origin, event) = match message {
            Message::Audio(origin, event) => (origin, event),
            Message::Done(origin, seq) => {
                let Some(event) = connection.done(origin, seq) else {
                    continue;
                };
                (origin, event)
            }
        };
        if let Some(change) = engine.apply(origin, &event)
            && !visit(&change, &engine)
        {
            break;
        }
    }
    Ok(())
}

// The host calls observe with its own socket. Running this example by
// itself must never select or open a default connection.
pub fn main() {}
