//! Read-only PipeWire observation on a caller-supplied Unix connection.
//!
//! Keep one Session per startup catalog. Drive it on one thread with
//! [Session::poll]. Read [Session::transition], [Session::engine] and
//! [Session::catalog] before polling again. Callbacks enqueue evidence.
//! Profile I/O runs on a worker.

use audio_engine::{Connections, Engine, Epoch, Event, Levels, Serial, Transition};
use audio_pipewire::{Connection, Message};
use std::{
    io,
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};
use volume_scout_core::{ApplicationId, Catalog, CatalogError, PlaybackId};
use volume_scout_observer::{
    LivePlaybacks, ProfileProblem, ProfileReport, apply_profiles, read_profiles,
};

/// A display-safe summary. Never include keys, paths, raw lines or OS messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileDiagnostic {
    Read(io::ErrorKind),
    Line(usize, ProfileProblem),
}

/// A change already applied to the session. Stream IDs survive removal here.
#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Added(Serial, PlaybackId),
    Identified(Serial, PlaybackId),
    Props(Serial, PlaybackId),
    State(Serial, PlaybackId),
    Removed(Serial, PlaybackId),
    /// Read the graph event via Session::transition before polling again.
    Graph,
    Ready,
    Gap,
    Lost,
    Profiles {
        number: u64,
        complete: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Ticket {
    epoch: Epoch,
    number: u64,
}

enum Input {
    PipeWire(Message),
    Profiles(Ticket, io::Result<ProfileReport>),
}

fn enqueue(send: Sender<Input>) -> impl Fn(Message) {
    move |message| {
        let _ = send.send(Input::PipeWire(message));
    }
}

struct State {
    catalog: Catalog,
    live: LivePlaybacks,
    transition: Option<Transition>,
    issued: u64,
    in_flight: Option<Ticket>,
    profile_diagnostic: Option<ProfileDiagnostic>,
}

impl State {
    fn new(mut catalog: Catalog) -> Self {
        let epoch = Epoch(1);
        let live = LivePlaybacks::new(&mut catalog, epoch);
        Self {
            catalog,
            live,
            transition: None,
            issued: 0,
            in_flight: None,
            profile_diagnostic: None,
        }
    }

    fn reconnect(&mut self, epoch: Epoch) {
        self.live.reconnect(&mut self.catalog, epoch);
        self.transition = None;
        // Keep the worker slot occupied until the old read actually returns.
    }

    fn audio(&mut self, epoch: Epoch, event: Event) -> Option<Change> {
        let removed = match &event {
            Event::Removed(s) => self.live.playback_id(*s),
            _ => None,
        };
        self.transition = self.live.apply(&mut self.catalog, epoch, &event.into());
        // Project the accepted transition: even an Added may produce a Gap.
        Some(match &self.transition.as_ref()?.event {
            Event::Added(s) => Change::Added(s.serial, self.live.playback_id(*s)?),
            Event::Identified(s, _) => Change::Identified(s.serial, self.live.playback_id(*s)?),
            Event::Props(s, _) => Change::Props(s.serial, self.live.playback_id(*s)?),
            Event::State(s, _) => Change::State(s.serial, self.live.playback_id(*s)?),
            Event::Removed(s) => Change::Removed(s.serial, removed?),
            Event::Graph(_) => Change::Graph,
            Event::Ready => Change::Ready,
            Event::Gap => Change::Gap,
            Event::Lost => Change::Lost,
        })
    }

    fn reserve(&mut self) -> io::Result<Ticket> {
        if self.live.disconnected() {
            return Err(io::ErrorKind::NotConnected.into());
        }
        if self.in_flight.is_some() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.issued = self
            .issued
            .checked_add(1)
            .ok_or_else(|| io::Error::other("scan number exhausted"))?;
        let ticket = Ticket {
            epoch: self.live.engine().epoch(),
            number: self.issued,
        };
        self.in_flight = Some(ticket);
        Ok(ticket)
    }

    fn apply_scan(&mut self, result: &io::Result<ProfileReport>) {
        apply_profiles(result, &mut self.catalog);
        self.profile_diagnostic = match result {
            Err(error) => Some(ProfileDiagnostic::Read(error.kind())),
            Ok(report) => report
                .problems
                .iter()
                .find(|(_, problem)| !problem.is_warning())
                .or_else(|| report.problems.first())
                .map(|&(line, problem)| ProfileDiagnostic::Line(line, problem)),
        };
    }

    fn profiles(&mut self, ticket: Ticket, result: io::Result<ProfileReport>) -> Option<Change> {
        if self.in_flight != Some(ticket) {
            return None;
        }
        let current = ticket.epoch == self.live.engine().epoch() && !self.live.disconnected();
        // The matching worker has returned. Even an expired ticket releases
        // its own slot, but cannot update profiles or invalidate freshness.
        self.in_flight = None;
        if !current {
            return None;
        }
        self.apply_scan(&result);
        Some(Change::Profiles {
            number: ticket.number,
            complete: result.is_ok_and(|report| !report.scan.incomplete),
        })
    }
}

/// The sole owner of the catalog, tracker and current native connection.
pub struct Session {
    state: State,
    connection: Option<Connection>,
    send: Sender<Input>,
    receive: Receiver<Input>,
}

impl Session {
    /// Keep a startup catalog even when the first socket is unavailable.
    /// Use reconnect for the first connection and every subsequent attempt.
    pub fn disconnected(catalog: Catalog) -> Self {
        let (send, receive) = mpsc::channel();
        let mut session = Self {
            state: State::new(catalog),
            connection: None,
            send,
            receive,
        };
        session.disconnect();
        session.state.transition = None;
        session
    }

    /// Abandon an unresponsive connection. Invalidate its inventory and any
    /// pending profile result, just as for an observed loss.
    pub fn disconnect(&mut self) {
        self.state.audio(self.epoch(), Event::Lost);
        self.connection = None;
    }

    /// Start inventory discovery. No profiles are read until requested.
    pub fn connect(catalog: Catalog, socket: UnixStream) -> Result<Self, audio_pipewire::Error> {
        let state = State::new(catalog);
        let (send, receive) = mpsc::channel();
        let connection = Some(Connection::new(
            socket,
            state.live.engine().epoch(),
            enqueue(send.clone()),
        )?);
        Ok(Self {
            state,
            connection,
            send,
            receive,
        })
    }

    pub fn catalog(&self) -> &Catalog {
        &self.state.catalog
    }

    /// Apply a favorite change after persistence without replacing the tracker.
    pub fn set_favorite(&mut self, id: ApplicationId, favorite: bool) -> Result<(), CatalogError> {
        self.state.catalog.set_favorite(id, favorite)
    }

    /// First blocking problem or, for a complete scan, the first warning.
    /// Only accepted scans update this alongside the catalog's freshness.
    pub fn profile_diagnostic(&self) -> Option<ProfileDiagnostic> {
        self.state.profile_diagnostic
    }

    /// Read profiles synchronously when no live connection needs polling.
    /// As with scan, poll until any expired read has released its slot.
    pub fn scan_offline(&mut self, path: &std::path::Path) -> io::Result<bool> {
        if !self.state.live.disconnected() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if self.state.in_flight.is_some() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let result = read_profiles(path);
        self.state.apply_scan(&result);
        result.map(|report| !report.scan.incomplete)
    }

    pub fn epoch(&self) -> Epoch {
        self.engine().epoch()
    }

    /// The ordered audio inventory, including openings during discovery.
    /// Read alongside [Self::catalog] before polling again.
    pub fn engine(&self) -> &Engine {
        self.state.live.engine()
    }

    /// Original reception number and validated Props visible to the product.
    /// Available during discovery even without attribution. Read before the
    /// next poll, checking inventory and attribution separately.
    pub fn measurement(&self, id: PlaybackId) -> Option<(u64, &Levels)> {
        self.state.live.measurement(id)
    }

    /// Direct links for one current playback, including graph coverage.
    /// An empty list alone does not establish that the playback is silent.
    pub fn connections(&self, playback: PlaybackId) -> Option<Connections> {
        self.state.live.connections(playback)
    }

    /// Facts for the latest audio poll or explicit disconnect. A profile
    /// poll, ignored input, idle poll or successful reconnect clears this result.
    /// Multiple readers may borrow it before the next poll.
    pub fn transition(&self) -> Option<&Transition> {
        self.state.transition.as_ref()
    }

    /// Only after Gap or Lost. A failed connection leaves the catalog intact.
    pub fn reconnect(&mut self, socket: UnixStream) -> io::Result<()> {
        if self.connection.is_some() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let next = Epoch(
            self.epoch()
                .0
                .checked_add(1)
                .ok_or_else(|| io::Error::other("epoch exhausted"))?,
        );
        let connection =
            Connection::new(socket, next, enqueue(self.send.clone())).map_err(io::Error::other)?;
        self.state.reconnect(next);
        if self.epoch() != next {
            return Err(io::Error::other("audio event number exhausted"));
        }
        self.connection = Some(connection);
        Ok(())
    }

    /// Returns WouldBlock if a previous read (even from an earlier epoch)
    /// is still outstanding. Keep polling to release its slot.
    pub fn scan(&mut self, path: PathBuf) -> io::Result<u64> {
        self.start_scan(move || read_profiles(&path))
    }

    fn start_scan(
        &mut self,
        read: impl FnOnce() -> io::Result<ProfileReport> + Send + 'static,
    ) -> io::Result<u64> {
        let ticket = self.state.reserve()?;
        let send = self.send.clone();
        thread::Builder::new()
            .spawn(move || {
                let _ = send.send(Input::Profiles(ticket, read()));
            })
            .inspect_err(|_| self.state.in_flight = None)?;
        Ok(ticket.number)
    }

    /// Apply at most one change. When idle, wait up to 10 ms for input.
    /// Repeated calls drain callback batches in reception order.
    pub fn poll(&mut self) -> Option<Change> {
        self.state.transition = None;
        let wait = Duration::from_millis(10);
        let input = if let Ok(input) = self.receive.try_recv() {
            input
        } else if let Some(connection) = &self.connection {
            connection.iterate(wait);
            self.receive.try_recv().ok()?
        } else {
            self.receive.recv_timeout(wait).ok()?
        };
        let change = match input {
            Input::Profiles(ticket, result) => self.state.profiles(ticket, result),
            Input::PipeWire(Message::Audio(epoch, event)) => self.state.audio(epoch, event),
            Input::PipeWire(Message::Done(epoch, seq)) => {
                let event = self.connection.as_mut()?.done(epoch, seq)?;
                self.state.audio(epoch, event)
            }
        };
        if self.state.live.disconnected() {
            self.connection = None;
        }
        change
    }
}

#[cfg(test)]
mod tests;
