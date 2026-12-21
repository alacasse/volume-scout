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
    pub model: RefCell<Model>,
    pub temp: RefCell<Option<audio::Temporary>>,
    pub players: crate::local::Players,
    pub checks: crate::local::Checks,
    input: Input,
    output: Sender<View>,
    refresh: Cell<bool>,
}
impl Session {
    pub fn event(&self, event: Event) {
        if let Some(temp) = self.temp.borrow_mut().as_mut()
            && temp.intercept(&event, &mut self.model.borrow_mut())
        {
            return;
        }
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

pub(crate) fn run(output: Sender<View>, input: Input) {
    let mut epoch = Epoch(1);
    let model = Model::new(epoch, storage::history(), storage::profiles());
    let (checks, checker) = crate::local::Checks::start();
    let (players, supervisor) = crate::local::Players::start();
    let session = Rc::new(Session {
        model: RefCell::new(model),
        output,
        refresh: Cell::new(false),
        input,
        players,
        checks,
        temp: RefCell::default(),
    });
    let mut previous = None;
    loop {
        let (mut reads, requests) = Reads::new();
        let reader = thread::spawn(move || {
            while let Ok(reply) = requests.recv_blocking() {
                if !reply.is_closed() {
                    let _ = reply.try_send(storage::profiles());
                }
            }
        });
        let mut next = Instant::now() + Duration::from_millis(600);
        // Only a scan admitted after cleanup can supply post-close evidence.
        let mut for_request = None;
        let _ = audio::observe(session.clone(), epoch, || {
            let now = Instant::now();
            if let Some(result) = reads.consume() {
                match result {
                    Ok(scan) => {
                        let mut m = session.model.borrow_mut();
                        if let Some(e) = &mut m.evidence
                            && Some(e.request) == for_request
                            && e.sent.is_some_and(|s| s.epoch == epoch)
                        {
                            let previous = e.clone();
                            e.scan(&scan, now);
                            if *e != previous {
                                m.touch();
                            }
                        }
                        m.step(Event::Profiles(scan), now);
                    }
                    Err(_) => session.event(Event::Gap),
                }
            }
            if (now >= next || session.refresh.get()) && reads.admit() {
                session.refresh.set(false);
                next = now + Duration::from_millis(600);
                for_request = session
                    .model
                    .borrow()
                    .evidence
                    .as_ref()
                    .filter(|e| e.outcome == Some(Outcome::ReadBack))
                    .map(|e| e.request);
            }
            session.publish(&mut previous);
        });
        session.event(Event::Lost);
        if session.stopped() {
            reads.cancel(End::Cancelled);
        }
        reads.stop(if session.stopped() {
            End::Closed
        } else {
            End::Disconnected
        });
        let _ = reads.consume();
        if reader.join().is_err() {
            session.event(Event::Gap);
        }
        loop {
            if let Ok(command) = session.input.queue.try_recv() {
                session.begin(&command);
                session.finish(&command);
            }
            session.publish(&mut previous);
            if session.stopped() || session.input.connect.try_recv().is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }
        if session.stopped() {
            break;
        }
        epoch.0 += 1;
        session
            .model
            .borrow_mut()
            .reconnect(epoch, storage::profiles());
        session.publish(&mut previous);
    }
    drop(session);
    if supervisor.join().is_err() || checker.join().is_err() {
        eprintln!("Correction worker failed");
    }
}
impl Session {
    pub fn begin(&self, command: &Command) {
        let mut model = self.model.borrow_mut();
        model.evidence = Some(Evidence::new(
            command.request,
            &command.target,
            Instant::now(),
        ));
        model.touch();
    }
    pub fn update(&self, f: impl FnOnce(&mut Evidence)) {
        let mut model = self.model.borrow_mut();
        if let Some(e) = &mut model.evidence {
            f(e);
            model.touch();
        }
    }
    pub fn finish(&self, command: &Command) {
        self.update(|e| {
            if let Some(outcome) = e.finish(Instant::now()) {
                command.complete();
                #[cfg(feature = "bench")]
                crate::bench::emit(format!(
                    "TERMINAL {}",
                    match outcome {
                        Outcome::NotSent => "not-sent",
                        Outcome::Unconfirmed => "unconfirmed",
                        Outcome::ReadBack => "read-back",
                    }
                ));
                #[cfg(not(feature = "bench"))]
                let _ = outcome;
            }
        });
        self.refresh.set(true);
    }
    pub fn next(&self) -> Option<Command> {
        self.input.queue.try_recv().ok()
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

#[cfg(test)]
mod correction_queue {
    use super::*;
    #[test]
    fn double_click_cancel_close_and_saturated_views() {
        let (ui, input) = commands();
        let (tx, rx) = views();
        let model = Model::new(Epoch(1), History::default(), Scan::default());
        let target = Target::fixture();
        let first = ui.submit(target.clone()).unwrap();
        assert!(ui.submit(target.clone()).is_none());
        let command = input.queue.try_recv().unwrap();
        for _ in 0..50 {
            tx.force_send(model.view()).unwrap();
        }
        assert_eq!(rx.len(), 1);
        assert!(ui.submit(target.clone()).is_none());
        ui.cancel();
        assert!(!command.attempt());
        ui.ack(first + 1);
        assert!(ui.busy());
        command.complete();
        ui.ack(first);
        let second = ui.submit(target.clone()).unwrap();
        let command = input.queue.try_recv().unwrap();
        assert!(command.attempt());
        ui.cancel();
        assert!(!command.attempt());
        command.complete();
        ui.ack(first);
        assert!(ui.busy());
        ui.ack(second);
        drop(input);
        assert!(ui.submit(target).is_none());
        assert!(!ui.busy());
    }
}
// One reserved terminal per gesture. Ack follows rendering, so replacing a
// snapshot can never release the ticket or discard its terminal evidence.
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering::SeqCst},
};
const OPEN: u64 = 0;
const CANCELLED: u64 = 1;
const ATTEMPT: u64 = 2;
const DONE: u64 = 3;
#[derive(Clone)]
pub(crate) struct Controls {
    queue: Sender<Command>,
    state: Arc<AtomicU64>,
    counter: Arc<AtomicU64>,
    connect: Sender<()>,
}
pub(crate) struct Input {
    queue: Receiver<Command>,
    connect: Receiver<()>,
}
pub(crate) struct Command {
    pub request: u64,
    pub target: Target,
    state: Arc<AtomicU64>,
}
impl Command {
    pub fn attempt(&self) -> bool {
        self.state
            .compare_exchange(self.request | OPEN, self.request | ATTEMPT, SeqCst, SeqCst)
            .is_ok()
    }
    pub fn cancelled(&self) -> bool {
        self.state.load(SeqCst) == self.request | CANCELLED
    }
    pub fn complete(&self) {
        self.state.store(self.request | DONE, SeqCst);
    }
}
pub(crate) fn commands() -> (Controls, Input) {
    let (tx, queue) = bounded(1);
    let (reconnect, connect) = bounded(1);
    (
        Controls {
            queue: tx,
            state: Arc::default(),
            counter: Arc::default(),
            connect: reconnect,
        },
        Input { queue, connect },
    )
}
impl Controls {
    pub fn submit(&self, target: Target) -> Option<u64> {
        let request = self
            .counter
            .try_update(SeqCst, SeqCst, |n| n.checked_add(4))
            .ok()?
            + 4;
        self.state
            .compare_exchange(0, request, SeqCst, SeqCst)
            .ok()?;
        if self
            .queue
            .try_send(Command {
                request,
                target,
                state: self.state.clone(),
            })
            .is_err()
        {
            self.state.store(0, SeqCst);
            return None;
        }
        Some(request)
    }
    pub fn busy(&self) -> bool {
        self.state.load(SeqCst) != 0
    }
    pub fn cancel(&self) {
        let n = self.state.load(SeqCst);
        if n != 0 && n & 3 == OPEN {
            let _ = self
                .state
                .compare_exchange(n, n | CANCELLED, SeqCst, SeqCst);
        }
    }
    pub fn ack(&self, request: u64) {
        let _ = self
            .state
            .compare_exchange(request | DONE, 0, SeqCst, SeqCst);
    }
    pub fn reconnect(&self) {
        let _ = self.connect.try_send(());
    }
}
