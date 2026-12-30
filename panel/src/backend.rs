//! Serialize file and playback changes on one thread. The frontend can skip
//! frames, never input events. The latest frame and queued refresh share one lock.
use crate::{
    favorites::{self, SaveError},
    model::Snapshot,
    recent::{Entry, Recent},
};
use rustix::net::{self, AddressFamily, SocketAddrUnix, SocketFlags, SocketType};
use std::{
    env, io,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};
use volume_scout_config::{Config, Diagnostic, config_path};
use volume_scout_core::{ApplicationId, PlaybackId};
use volume_scout_native::{Change, ProfileDiagnostic, Session};
use volume_scout_observer::load_catalog;

pub enum Command {
    Refresh,
    Favorite(ApplicationId, bool),
}

#[derive(Debug)]
pub enum StartError {
    Paths,
    Spawn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionStatus {
    MissingSocket,
    Offline,
    Discovering,
    Ready,
}

pub struct Update {
    pub snapshot: Snapshot,
    pub recent: Vec<Entry>,
    pub status: ConnectionStatus,
    pub startup_errors: Arc<Vec<Diagnostic>>,
    pub history_failed: bool,
    pub save_error: Option<Arc<SaveError>>,
    pub profile_diagnostic: Option<ProfileDiagnostic>,
    pub editable: bool,
    pub saves: u64,
    pub scanning: bool,
}

#[derive(Default)]
struct Slot {
    frame: Option<Update>,
    refresh_queued: bool,
}

type Latest = Arc<Mutex<Slot>>;

enum Work {
    Command(Command),
    Publish(mpsc::Sender<()>),
}

pub struct Backend {
    sender: Option<mpsc::Sender<Work>>,
    latest: Latest,
    thread: Option<thread::JoinHandle<()>>,
}

impl Backend {
    pub fn start() -> Result<Self, StartError> {
        let paths =
            Paths::resolve(|key| env::var_os(key).map(PathBuf::from)).ok_or(StartError::Paths)?;
        Self::spawn(paths)
    }

    fn spawn(paths: Paths) -> Result<Self, StartError> {
        let (sender, commands) = mpsc::channel();
        let latest = Latest::default();
        let output = latest.clone();
        let thread = thread::Builder::new()
            .spawn(move || Worker::load(paths).run(commands, output))
            .map_err(|_| StartError::Spawn)?;
        Ok(Self {
            sender: Some(sender),
            latest,
            thread: Some(thread),
        })
    }

    pub fn send(&self, command: Command) -> bool {
        let Some(sender) = &self.sender else {
            return false;
        };
        if matches!(command, Command::Refresh) {
            // The unbounded send and its marker must precede publication of
            // the worker's reply, even if the worker runs immediately.
            let mut slot = self.latest.lock().unwrap();
            if !slot.refresh_queued {
                slot.refresh_queued = sender.send(Work::Command(command)).is_ok();
            }
            return slot.refresh_queued;
        }
        sender.send(Work::Command(command)).is_ok()
    }

    // Before accepting an unwarned restart, include events already processed
    // by the worker even if the next scheduled frame is not due yet.
    pub fn publish_now(&self) -> bool {
        let (ready, published) = mpsc::channel();
        self.sender.as_ref().is_some_and(|sender| {
            sender.send(Work::Publish(ready)).is_ok()
                && published.recv_timeout(Duration::from_secs(2)).is_ok()
        })
    }

    pub fn stopped(&self) -> bool {
        self.thread
            .as_ref()
            .is_none_or(thread::JoinHandle::is_finished)
    }

    pub fn take(&self) -> Option<Update> {
        let mut slot = self.latest.lock().unwrap();
        let mut frame = slot.frame.take()?;
        // Keep all observations and save results from an earlier publication,
        // but never report an idle scanner while a refresh is in the queue.
        frame.scanning |= slot.refresh_queued;
        Some(frame)
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        // Finish pending saves before dropping the session on its owner thread.
        self.sender.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Paths {
    config: PathBuf,
    history: PathBuf,
    profiles: PathBuf,
    socket: Option<PathBuf>,
}

impl Paths {
    fn resolve(get: impl Fn(&str) -> Option<PathBuf>) -> Option<Self> {
        let directory = |key| get(key).filter(|p| p.is_absolute());
        let home = directory("HOME");
        let config = config_path(directory("XDG_CONFIG_HOME").as_deref(), home.as_deref())?;
        let state = directory("XDG_STATE_HOME").or_else(|| Some(home?.join(".local/state")))?;
        let remote = get("PIPEWIRE_REMOTE")
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| "pipewire-0".into());
        let socket = if remote.is_absolute() {
            Some(remote)
        } else {
            directory("PIPEWIRE_RUNTIME_DIR")
                .or_else(|| directory("XDG_RUNTIME_DIR"))
                .map(|dir| dir.join(remote))
        };
        Some(Self {
            config,
            history: state.join("gains-audio/history.json"),
            profiles: state.join("wireplumber/stream-properties"),
            socket,
        })
    }
}

// A full Unix listener backlog must not stall the worker or prevent exit.
fn connect(path: &Path) -> io::Result<UnixStream> {
    let fd = net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
        None,
    )?;
    net::connect(&fd, &SocketAddrUnix::new(path)?)?;
    Ok(fd.into())
}

enum Connection {
    Offline(Instant),
    Discovering(Instant),
    Ready,
}

#[derive(PartialEq, Eq)]
enum Scan {
    Queued,
    Running,
    Idle,
}

struct Worker {
    paths: Paths,
    session: Session,
    recent: Recent,
    config: Option<Config>,
    connection: Connection,
    scan: Scan,
    saves: u64,
    startup_errors: Arc<Vec<Diagnostic>>,
    history_failed: bool,
    save_error: Option<Arc<SaveError>>,
    profile_diagnostic: Option<ProfileDiagnostic>,
}

impl Worker {
    fn load(paths: Paths) -> Self {
        let startup = load_catalog(&paths.config, &paths.history);
        let (config, diagnostics) = match startup.config {
            Ok(config) => (Some(config), Vec::new()),
            Err(errors) => (None, errors),
        };
        Self {
            paths,
            session: Session::disconnected(startup.catalog),
            recent: Recent::default(),
            config,
            connection: Connection::Offline(Instant::now()),
            scan: Scan::Queued,
            saves: 0,
            startup_errors: Arc::new(diagnostics),
            history_failed: startup.history.is_err(),
            save_error: None,
            profile_diagnostic: None,
        }
    }

    fn update(&self) -> Update {
        let status = match self.connection {
            Connection::Offline(_) if self.paths.socket.is_none() => {
                ConnectionStatus::MissingSocket
            }
            Connection::Offline(_) => ConnectionStatus::Offline,
            Connection::Discovering(_) => ConnectionStatus::Discovering,
            Connection::Ready => ConnectionStatus::Ready,
        };
        Update {
            snapshot: Snapshot::from(self.session.catalog())
                .with_positions(|id| self.session.measurement(id)?.1.map.as_deref())
                .with_connections(|id| self.session.connections(id)),
            recent: self.recent.entries(),
            status,
            startup_errors: self.startup_errors.clone(),
            history_failed: self.history_failed,
            save_error: self.save_error.clone(),
            profile_diagnostic: self.profile_diagnostic,
            editable: self.config.is_some(),
            saves: self.saves,
            scanning: self.scan != Scan::Idle,
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Favorite(id, value) => {
                self.saves += 1;
                self.save_error = self
                    .config
                    .as_mut()
                    .ok_or(SaveError::Unavailable)
                    .and_then(|config| favorites::save(&mut self.session, config, id, value))
                    .err()
                    .map(Arc::new);
            }
            Command::Refresh if self.scan == Scan::Idle => self.scan = Scan::Queued,
            Command::Refresh => {}
        }
    }

    fn refresh(&mut self) {
        if matches!(self.connection, Connection::Offline(_)) {
            let result = self.session.scan_offline(&self.paths.profiles);
            if matches!(result, Err(ref error) if error.kind() == io::ErrorKind::WouldBlock) {
                return;
            }
            self.profile_diagnostic = self.session.profile_diagnostic();
            self.scan = Scan::Idle;
        } else {
            match self.session.scan(self.paths.profiles.clone()) {
                Ok(_) => self.scan = Scan::Running,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => (),
                Err(error) => {
                    self.profile_diagnostic = Some(ProfileDiagnostic::Read(error.kind()));
                    self.scan = Scan::Idle;
                }
            }
        }
    }

    fn retry(&mut self) {
        self.recent.disconnect();
        self.connection = Connection::Offline(Instant::now() + Duration::from_secs(2));
        // A pending read expires with its connection. Repeat it offline.
        if self.scan == Scan::Running {
            self.scan = Scan::Queued;
        }
    }

    fn poll(&mut self) -> bool {
        match self.connection {
            Connection::Offline(at) if Instant::now() >= at => {
                if let Some(path) = &self.paths.socket
                    && connect(path)
                        .and_then(|socket| self.session.reconnect(socket))
                        .is_ok()
                {
                    self.connection =
                        Connection::Discovering(Instant::now() + Duration::from_secs(10));
                    return true;
                }
                self.retry();
            }
            Connection::Discovering(deadline) if Instant::now() >= deadline => {
                self.session.disconnect();
                self.retry();
                return true;
            }
            _ => {}
        }
        let change = self.session.poll();
        #[cfg(test)]
        crate::bench::received(&self.session, change.as_ref());
        // Node state alone does not change a card or establish a new reading.
        if matches!(change, Some(Change::State(..))) {
            return false;
        }
        // Even a poll without a product change can withdraw a technical
        // opening. Consume the transition before another poll replaces it.
        if let Some(fact) = self.session.transition() {
            if let Some(change) = &change {
                self.recent.observe_event(
                    change,
                    self.session.catalog(),
                    fact.epoch,
                    fact.received,
                    |id| self.session.measurement(id),
                    |id| self.session.connections(id),
                );
            } else if let Some(id) = fact.opening {
                let stream = self
                    .session
                    .engine()
                    .openings()
                    .iter()
                    .find(|opening| opening.id == id)
                    .map(|opening| opening.stream);
                self.recent.withdraw(PlaybackId(id.number()), stream);
                return true;
            }
        }
        match change {
            None => return false,
            Some(Change::Lost | Change::Gap) => self.retry(),
            Some(Change::Ready) => self.connection = Connection::Ready,
            Some(Change::Profiles { .. }) => {
                self.profile_diagnostic = self.session.profile_diagnostic();
                self.scan = Scan::Idle;
            }
            Some(_) => {}
        }
        true
    }

    fn publish(&mut self, output: &Latest, work: Option<Work>) {
        let mut handled_refresh = false;
        let mut ready = None;
        match work {
            Some(Work::Command(command)) => {
                handled_refresh = matches!(command, Command::Refresh);
                self.command(command);
            }
            Some(Work::Publish(sender)) => ready = Some(sender),
            None => {}
        }
        let frame = self.update();
        let previous = {
            let mut slot = output.lock().unwrap();
            if handled_refresh {
                slot.refresh_queued = false;
            }
            slot.frame.replace(frame)
        };
        drop(previous);
        if let Some(sender) = ready {
            let _ = sender.send(());
        }
        #[cfg(test)]
        crate::bench::published(self.session.engine().received());
    }

    fn run(mut self, commands: mpsc::Receiver<Work>, output: Latest) {
        // Report an unavailable socket only after actually trying to connect.
        self.refresh();
        self.poll();
        let mut dirty = true;
        let mut publish_at = Instant::now();
        loop {
            let work = match commands.try_recv() {
                Ok(work) => Some(work),
                Err(mpsc::TryRecvError::Disconnected) => break,
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if work.is_some() || (dirty && Instant::now() >= publish_at) {
                self.publish(&output, work);
                publish_at = Instant::now() + Duration::from_millis(33);
                dirty = false;
            }
            if self.scan == Scan::Queued {
                self.refresh();
                dirty = true;
            }
            dirty |= self.poll();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;
    use volume_scout_core::{ProfileKey, ProfileStatus};

    fn paths(root: &Path) -> Paths {
        Paths::resolve(|key| match key {
            "HOME" | "XDG_RUNTIME_DIR" => Some(root.into()),
            _ => None,
        })
        .unwrap()
    }

    pub(crate) fn isolated(root: &Path) -> Backend {
        Backend::spawn(paths(root)).unwrap()
    }

    pub(crate) fn disconnected() -> Backend {
        let (sender, _) = mpsc::channel();
        Backend {
            sender: Some(sender),
            latest: Latest::default(),
            thread: None,
        }
    }

    #[test]
    fn unavailable_config_cannot_acknowledge_a_successful_write() {
        let dir = tempfile::tempdir().unwrap();
        let files = paths(dir.path());
        let invalid = "version = 1\n[protection]\nsuspended = true\n";
        write(&files.config, invalid);
        write(
            &files.history,
            r#"{"known":{"application.name:Radio":{"title":"Radio","volume":0.4,"mute":null}},"forgotten":[]}"#,
        );
        let mut worker = Worker::load(files);
        assert!(worker.config.is_none());
        let mut demo = crate::demo::Demo::new(crate::i18n::EN);
        let app = demo.take().unwrap().snapshot.apps[0].id;
        worker.command(Command::Favorite(app, true));
        let frame = worker.update();
        assert_eq!(frame.saves, 1);
        assert!(matches!(
            frame.save_error.as_deref(),
            Some(SaveError::Unavailable)
        ));
        assert!(!frame.editable);
        assert!(
            crate::i18n::EN
                .warnings(&frame)
                .contains(" · protection — Unknown key")
        );
        assert_eq!(frame.snapshot.history[0].gain, Some(0.4));
        assert_eq!(fs::read_to_string(&worker.paths.config).unwrap(), invalid);
    }

    #[test]
    fn group_favorite_survives_offline_reloads_and_failed_edits() {
        use crate::model::Filter;
        let dir = tempfile::tempdir().unwrap();
        let path = paths(dir.path()).config;
        write(
            &path,
            r#"
version = 1
[applications.studio]
name = "My studio"
identities = [
    { label = "Player", app_id = "shared", binary = "play" },
    { label = "Editor", app_id = "shared", binary = "edit" },
]
[applications.radio]
name = "Other app"
favorite = true
identities = [{ label = "Station", name = "Radio" }]
"#,
        );
        let mut expected = Config::load(&path).unwrap().preferences().clone();
        assert_eq!(expected.applications[0].key, "studio");
        assert_eq!(expected.applications[1].key, "radio");
        let mut worker = Worker::load(paths(dir.path()));
        for favorite in [true, false] {
            let before = worker.update().snapshot;
            assert_ne!(before.apps[0].favorite, favorite);
            worker.command(Command::Favorite(before.apps[0].id, favorite));
            assert!(worker.update().save_error.is_none());
            expected.applications[0].favorite = favorite;
            assert_eq!(
                worker.session.catalog().export_preferences().unwrap(),
                expected
            );

            worker = Worker::load(paths(dir.path()));
            assert_eq!(worker.config.as_ref().unwrap().preferences(), &expected);
            assert_eq!(
                worker.session.catalog().export_preferences().unwrap(),
                expected
            );
            let frame = worker.update();
            let group = &frame.snapshot.apps[0];
            assert_eq!(group.label, "My studio");
            assert!(group.open.is_none());
            assert_eq!(Filter::Main.includes(group), favorite);
            assert!(Filter::All.includes(group));
            assert!(Filter::Main.includes(&frame.snapshot.apps[1]));
            let members: Vec<_> = group
                .members
                .iter()
                .map(|m| {
                    let props = m.criteria.as_ref().unwrap().properties();
                    (m.identity.label.as_str(), props.app_id, props.binary)
                })
                .collect();
            assert_eq!(
                members,
                [
                    ("Player", Some("shared"), Some("play")),
                    ("Editor", Some("shared"), Some("edit")),
                ]
            );
        }

        let confirmed = worker.update().snapshot;
        let external = fs::read_to_string(&path).unwrap() + "\n# External edit\n";
        write(&path, &external);
        worker.command(Command::Favorite(confirmed.apps[0].id, true));
        let failed = worker.update();
        assert!(matches!(
            failed.save_error.as_deref(),
            Some(SaveError::File(_))
        ));
        assert_eq!(failed.snapshot, confirmed);
        assert_eq!(worker.config.as_ref().unwrap().preferences(), &expected);
        assert_eq!(fs::read_to_string(&path).unwrap(), external);
    }

    #[test]
    fn resolve_relative_xdg_values_against_defaults_only() {
        let p = Paths::resolve(|key| match key {
            "HOME" => Some("/sample".into()),
            "XDG_STATE_HOME" | "XDG_CONFIG_HOME" => Some("relative".into()),
            "PIPEWIRE_REMOTE" => Some("/run/sample/remote".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(
            p.config,
            Path::new("/sample/.config/volume-scout/config.toml")
        );
        assert_eq!(
            p.history,
            Path::new("/sample/.local/state/gains-audio/history.json")
        );
        assert_eq!(
            p.profiles,
            Path::new("/sample/.local/state/wireplumber/stream-properties")
        );
        assert_eq!(p.socket.unwrap(), Path::new("/run/sample/remote"));
        assert!(Paths::resolve(|_| None).is_none());
    }

    fn write(path: &Path, contents: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    #[test]
    fn queued_refresh_keeps_older_frames_busy_until_worker_publication() {
        // Drive the production queue and publication steps separately to keep
        // the pre-click frame and the intervening favorite deterministic.
        let dir = tempfile::tempdir().unwrap();
        let files = paths(dir.path());
        write(
            &files.config,
            "version = 1\n[applications.radio]\nname = 'Radio'\nfavorite = true\n[[applications.radio.identities]]\nbinary = 'radio'\n",
        );
        write(
            &files.profiles,
            r#"Output/Audio:application.id:radio={"volume":0}"#,
        );
        let mut worker = Worker::load(files);
        worker.refresh();
        let initial = worker.update();
        assert!(!initial.scanning);
        let app = initial.snapshot.apps[0].id;
        let (sender, queue) = mpsc::channel();
        let backend = Backend {
            sender: Some(sender),
            latest: Latest::default(),
            thread: None,
        };
        worker.publish(&backend.latest, None);
        assert!(backend.send(Command::Favorite(app, false)));
        assert!(backend.send(Command::Refresh));
        assert!(backend.send(Command::Refresh));
        let old = backend.take().unwrap();
        assert!(old.scanning && old.snapshot.apps[0].favorite);
        assert_eq!(old.snapshot.profiles[0].0.gain, Some(0.0));
        assert!(backend.take().is_none());

        worker.publish(&backend.latest, Some(queue.try_recv().unwrap()));
        let saved = backend.take().unwrap();
        assert!(saved.scanning && !saved.snapshot.apps[0].favorite);
        assert_eq!(saved.saves, 1);
        assert!(saved.save_error.is_none());

        worker.publish(&backend.latest, Some(queue.try_recv().unwrap()));
        assert!(matches!(queue.try_recv(), Err(mpsc::TryRecvError::Empty)));
        assert!(backend.take().unwrap().scanning);
        worker.refresh();
        worker.publish(&backend.latest, None);
        assert!(!backend.take().unwrap().scanning);

        // A rapid scan may replace the busy publication before the next poll.
        write(
            &worker.paths.profiles,
            r#"Output/Audio:application.id:radio={"volume":0.5}"#,
        );
        assert!(backend.send(Command::Refresh));
        worker.publish(&backend.latest, Some(queue.try_recv().unwrap()));
        worker.refresh();
        worker.publish(&backend.latest, None);
        let done = backend.take().unwrap();
        assert!(!done.scanning);
        assert_eq!(done.snapshot.profiles[0].0.gain, Some(0.5));
        assert_eq!(done.saves, 1);

        // A failed send cannot mark a valid idle frame busy.
        worker.publish(&backend.latest, None);
        drop(queue);
        assert!(!backend.send(Command::Refresh));
        assert!(!backend.take().unwrap().scanning);
    }

    #[test]
    fn offline_refresh_masks_forgotten_keys_and_preserves_the_last_complete_read() {
        let dir = tempfile::tempdir().unwrap();
        let files = paths(dir.path());
        write(&files.config, "version = -1");
        write(
            &files.history,
            r#"{"known":{},"forgotten":["application.id:hidden"]}"#,
        );
        write(
            &files.profiles,
            concat!(
                "Output/Audio:application.id:hidden={\"volume\":0.25}\n",
                "Output/Audio:application.id:visible={\"volume\":0}\n"
            ),
        );
        let mut worker = Worker::load(files);
        worker.refresh();
        let frame = worker.update();
        assert!(!frame.editable);
        assert!(!frame.startup_errors.is_empty());
        assert_eq!(frame.snapshot.profiles.len(), 1);
        let (profile, identity) = &frame.snapshot.profiles[0];
        assert_eq!(profile.gain, Some(0.0));
        assert!(identity.is_none());
        assert_eq!(frame.snapshot.freshness, ProfileStatus::Current);

        write(
            &worker.paths.profiles,
            "Output/Audio:application.id:broken={",
        );
        worker.command(Command::Refresh);
        worker.refresh();
        let stale = worker.update();
        assert_eq!(stale.snapshot.profiles, frame.snapshot.profiles);
        assert_eq!(stale.snapshot.freshness, ProfileStatus::Stale);
        assert_eq!(
            stale.profile_diagnostic,
            Some(ProfileDiagnostic::Line(
                1,
                volume_scout_observer::ProfileProblem::InvalidJson
            ))
        );
    }

    #[test]
    fn profile_warnings_errors_and_recovery_are_localized_without_private_values() {
        use crate::i18n::{EN as En, FR as Fr};
        use volume_scout_observer::ProfileProblem::{InvalidJson, UnsupportedType};
        let dir = tempfile::tempdir().unwrap();
        let files = paths(dir.path());
        write(
            &files.history,
            r#"{"known":{},"forgotten":["media.name:Private"]}"#,
        );
        let path = files.profiles.clone();
        write(
            &path,
            concat!(
                "[stream-properties]\n",
                "Output/Audio:media.name:Private={}\n",
                "Output/Audio:future.type:Private={\"volume\":0.8}\n",
                "Output/Audio:node.name:Radio={\"volume\":0.25}\n",
            ),
        );
        let mut worker = Worker::load(files);
        worker.refresh();
        let current = worker.update();
        let warning = current.profile_diagnostic.unwrap();
        assert_eq!(warning, ProfileDiagnostic::Line(3, UnsupportedType));
        assert_eq!(current.snapshot.freshness, ProfileStatus::Current);
        assert_eq!(current.snapshot.profiles.len(), 1);
        assert!(current.snapshot.apps.is_empty());
        assert_eq!(
            current.snapshot.profiles[0].0.key,
            ProfileKey::NodeName("Radio".into())
        );

        write(
            &path,
            "Output/Audio:future.type:Private={}\nOutput/Audio:media.name:Private={Private",
        );
        worker.command(Command::Refresh);
        worker.refresh();
        let stale = worker.update();
        assert_eq!(stale.snapshot.freshness, ProfileStatus::Stale);
        assert_eq!(stale.snapshot.profiles, current.snapshot.profiles);
        let invalid = stale.profile_diagnostic.unwrap();
        assert_eq!(invalid, ProfileDiagnostic::Line(2, InvalidJson));

        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        worker.command(Command::Refresh);
        worker.refresh();
        let failed = worker.update();
        assert_eq!(failed.snapshot.profiles, current.snapshot.profiles);
        let read_error = failed.profile_diagnostic.unwrap();
        assert_eq!(
            read_error,
            ProfileDiagnostic::Read(io::ErrorKind::InvalidInput)
        );
        for (lang, line, reason, read) in [
            (En, "line", "Invalid JSON", "regular file"),
            (Fr, "ligne", "JSON invalide", "fichier ordinaire"),
        ] {
            assert!(lang.profile_message(warning).contains(&format!("{line} 3")));
            assert!(lang.profile_message(invalid).contains(&format!("{line} 2")));
            assert!(lang.profile_message(invalid).contains(reason));
            assert!(lang.profile_message(read_error).contains(read));
            for diagnostic in [warning, invalid, read_error] {
                let message = lang.profile_message(diagnostic);
                assert!(!message.contains("Private") && !message.contains("future.type"));
                assert!(!message.contains(dir.path().to_str().unwrap()));
            }
        }
        fs::remove_dir(&path).unwrap();
        write(&path, r#"Output/Audio:media.role:Music={"volume":0}"#);
        worker.command(Command::Refresh);
        worker.refresh();
        let recovered = worker.update();
        assert_eq!(recovered.profile_diagnostic, None);
        assert_eq!(recovered.snapshot.freshness, ProfileStatus::Current);
        assert_eq!(recovered.snapshot.profiles[0].0.gain, Some(0.));
        assert_eq!(
            recovered.snapshot.profiles[0].0.key,
            ProfileKey::MediaRole("Music".into())
        );
    }

    #[test]
    fn absent_socket_keeps_favorites_editable_and_shutdown_drains_saves() {
        let dir = tempfile::tempdir().unwrap();
        let files = paths(dir.path());
        let config_path = files.config.clone();
        write(
            &config_path,
            "version = 1\n[applications.radio]\nname = 'Radio'\nfavorite = true\n[[applications.radio.identities]]\nbinary = 'radio'\n",
        );
        write(&files.history, "truncated");
        write(
            &files.profiles,
            "Output/Audio:application.id:radio={\"volume\":0.25}",
        );
        let backend = Backend::spawn(files).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let frame = loop {
            if let Some(frame) = backend.take()
                && !frame.scanning
            {
                break frame;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        };
        assert!(frame.editable);
        assert_eq!(frame.status, ConnectionStatus::Offline);
        assert!(frame.history_failed);
        assert!(frame.snapshot.profiles.is_empty());
        let radio = &frame.snapshot.apps[0];
        assert!(radio.favorite);
        assert!(radio.open.is_none());
        assert!(backend.publish_now());
        assert!(backend.take().unwrap().recent.is_empty());
        backend.send(Command::Favorite(radio.id, false));
        drop(backend);
        let reloaded = Worker::load(paths(dir.path()));
        assert!(!reloaded.update().snapshot.apps[0].favorite);
    }
}
