//! One session per application activation. A closed receiver is a priority stop.
use crate::{audio, domain::*, storage};
use async_channel::{Receiver, Sender, bounded};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    thread,
    time::{Duration, Instant},
};

pub fn views() -> (Sender<View>, Receiver<View>) {
    bounded(1)
}

pub(crate) struct Session {
    model: RefCell<Model>,
    output: Sender<View>,
    refresh: Cell<bool>,
}
impl Session {
    pub fn event(&self, event: Event) {
        if matches!(event, Event::Removed(_)) {
            self.refresh.set(true);
        }
        self.model.borrow_mut().step(event, Instant::now());
    }
    pub fn unresolved(&self) -> bool {
        self.model.borrow().unresolved()
    }
    pub fn stopped(&self) -> bool {
        self.output.is_closed()
    }
    pub fn publish(&self, previous: &mut Option<u64>) {
        let model = self.model.borrow();
        if *previous != Some(model.revision()) {
            *previous = Some(model.revision());
            // force_send replaces only an unread presentation. recv registers its
            // waker and rechecks the slot, including publication during registration.
            let _ = self.output.force_send(model.view());
        }
    }
}

// One request and a fresh one-shot reply per scan. The owner is the
// only admission point. Closing the reply cancels a queued read without
// requiring space on the request channel or waiting for an OS read.
#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    Cancelled,
    Disconnected,
    Closed,
}
struct Reads {
    work: Sender<Sender<Scan>>,
    pending: Option<Receiver<Scan>>,
    terminal: Option<End>,
}
impl Reads {
    fn new() -> (Self, Receiver<Sender<Scan>>) {
        let (work, requests) = bounded(1);
        (
            Self {
                work,
                pending: None,
                terminal: None,
            },
            requests,
        )
    }
    fn admit(&mut self) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let (result, slot) = bounded(1);
        if self.work.try_send(result).is_err() {
            return false;
        }
        self.pending = Some(slot);
        true
    }
    fn cancel(&mut self, reason: End) {
        if let Some(slot) = &self.pending {
            slot.close();
            self.terminal.get_or_insert(reason);
        }
    }
    fn stop(&mut self, reason: End) {
        self.work.close();
        self.cancel(reason);
    }
    fn consume(&mut self) -> Option<Result<Scan, End>> {
        // A result already delivered before cancellation remains available.
        let result = match self.pending.as_ref()?.try_recv() {
            Ok(scan) => Ok(scan),
            Err(async_channel::TryRecvError::Empty) => return None,
            Err(async_channel::TryRecvError::Closed) => {
                Err(self.terminal.unwrap_or(End::Disconnected))
            }
        };
        self.pending = None;
        self.terminal = None;
        Some(result)
    }
}

pub(crate) fn run(output: Sender<View>) {
    // Startup reads precede discovery, off GTK and before entering PipeWire.
    let model = Model::new(Epoch(1), storage::history(), storage::profiles());
    let (mut reads, requests) = Reads::new();
    let reader = thread::spawn(move || {
        while let Ok(reply) = requests.recv_blocking() {
            if !reply.is_closed() {
                let _ = reply.try_send(storage::profiles());
            }
        }
    });
    let session = Rc::new(Session {
        model: RefCell::new(model),
        output,
        refresh: Cell::new(false),
    });
    let mut previous = None;
    let mut next = Instant::now() + Duration::from_millis(600);
    let _ = audio::observe(session.clone(), || {
        let now = Instant::now();
        if let Some(result) = reads.consume() {
            match result {
                Ok(scan) => session.event(Event::Profiles(scan)),
                Err(_) => session.event(Event::Gap),
            }
        }
        if (now >= next || session.refresh.get()) && reads.admit() {
            session.refresh.set(false);
            next = now + Duration::from_millis(600);
        }
        session.publish(&mut previous);
    });
    if !session.stopped() {
        session.event(Event::Lost);
        session.publish(&mut previous);
    }
    if session.stopped() {
        reads.cancel(End::Cancelled);
        reads.stop(End::Closed);
    } else {
        reads.stop(End::Disconnected);
    }
    let _ = reads.consume();
    if reader.join().is_err() {
        eprintln!("Profile reader stopped unexpectedly")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publication_race() {
        let (tx, rx) = views();
        let producer = thread::spawn(move || {
            for n in 1..=10000 {
                let mut model = Model::new(Epoch(n), History::default(), Scan::default());
                model.step(Event::Ready, Instant::now());
                tx.force_send(model.view()).unwrap();
            }
        });
        let mut last = 0;
        while let Ok(view) = rx.recv_blocking() {
            assert!(view.epoch.0 > last);
            last = view.epoch.0;
        }
        producer.join().unwrap();
        assert_eq!(last, 10000);
    }

    #[test]
    fn saturation_cancel_disconnect_close() {
        for first in [End::Cancelled, End::Disconnected, End::Closed] {
            let (mut reads, fake) = Reads::new();
            let (tx, rx) = views();
            let model = Model::new(Epoch(1), History::default(), Scan::default());
            assert!(reads.admit());
            assert!(fake.is_full());
            assert!(!reads.admit());
            tx.force_send(model.view()).unwrap();
            if first == End::Cancelled {
                reads.cancel(first)
            } else {
                reads.stop(first)
            }
            let late = fake.try_recv().unwrap();
            assert!(!reads.admit());
            reads.stop(End::Disconnected);
            rx.close();
            drop(rx);
            reads.stop(End::Closed);
            assert!(tx.force_send(model.view()).is_err());
            assert!(late.try_send(Scan::default()).is_err());
            assert_eq!(reads.consume().unwrap().err(), Some(first));
            assert!(reads.consume().is_none());
            assert!(!reads.admit());
        }
        let (mut reads, fake) = Reads::new();
        assert!(reads.admit());
        let reply = fake.try_recv().unwrap();
        assert!(!reads.admit());
        reply.try_send(Scan::default()).unwrap();
        assert!(reply.try_send(Scan::default()).is_err());
        assert!(!reads.admit());
        reads.stop(End::Closed);
        assert!(reads.consume().unwrap().is_ok());
        assert!(reads.consume().is_none());
    }
}
