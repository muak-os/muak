//! Event loop mapping OS events to supervisor inputs and effects to OS actions.

mod input;

use core::time::Duration;
use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::path::Path;

use anyhow::{Context as _, Result};
use granola_api_io::Snapshot;
use granola_supervisor::Supervisor;
use granola_supervisor::runtime::{Input, Step};
use input::{Clock, Event, OwnedNotification, PendingEffect, log_observation, wait};
use tokio::signal::unix::{self, SignalKind};
use tokio::sync::watch;

use crate::confinement::Sandbox;
use crate::logger::LogWriter;
use crate::notify::Listener;
use crate::reaper::{ChildExit, Reaper};
use crate::spawner::{Spawner, Target};
use crate::{cgroup, loader, logger, socket, status};

const DEFAULT_SERVICES_DIR: &str = "/run/services";

// Adapter-owned resources retained per supervised service.
struct Assets {
    sandbox: Option<Sandbox>,
    listener_fd: Option<OwnedFd>,
}

/// Event driver executing supervisor effects against Unix resources.
pub(crate) struct Driver {
    supervisor: Supervisor,
    logger: LogWriter,
    status: watch::Sender<Snapshot>,
    spawner: Spawner,
    assets: HashMap<String, Assets>,
    reaper: Reaper,
    notify: Listener,
    clock: Clock,
}

impl Driver {
    /// Creates the driver and initializes the default services directory.
    pub(crate) fn new(
        loaded: loader::Loaded,
        logger: LogWriter,
        status: watch::Sender<Snapshot>,
    ) -> Result<Self> {
        Self::with_dir(loaded, logger, status, Path::new(DEFAULT_SERVICES_DIR))
    }

    /// Creates the driver using `services_dir` for sockets and notification bindings.
    pub(crate) fn with_dir(
        loaded: loader::Loaded,
        logger: LogWriter,
        status: watch::Sender<Snapshot>,
        services_dir: &Path,
    ) -> Result<Self> {
        let reaper = Reaper::new()?;
        let loader::Loaded {
            services,
            mut sandboxes,
        } = loaded;
        let supervisor = Supervisor::new(services)?;
        std::fs::create_dir_all(services_dir).context("Failed to create services dir")?;

        let mut listeners =
            socket::pre_bind_all(services_dir, supervisor.states().map(|state| state.name));
        let mut assets = HashMap::new();
        for state in supervisor.states() {
            let listener_fd = listeners.remove(state.name);
            let sandbox = sandboxes.remove(state.name);
            assets.insert(
                state.name.to_owned(),
                Assets {
                    sandbox,
                    listener_fd,
                },
            );
        }

        let notify = Listener::new(services_dir)?;
        let spawner = Spawner::new(sandbox::probe::current());

        Ok(Self {
            supervisor,
            logger,
            status,
            spawner,
            assets,
            reaper,
            notify,
            clock: Clock::new(),
        })
    }

    /// Runs the OS event loop until the process shutdown signal path is reached.
    pub(crate) async fn run(&mut self) -> Result<()> {
        let mut sigterm = unix::signal(SignalKind::terminate())?;
        let mut sigint = unix::signal(SignalKind::interrupt())?;

        self.dispatch(Event::Start).await;
        let mut sweep = tokio::time::interval(Duration::from_secs(5));

        loop {
            let next_due = self
                .supervisor
                .next_wake()
                .map(|due| self.clock.deadline(due));
            tokio::select! {
                biased;

                exits = self.reaper.wait_for_exits() => self.process_exits(exits).await,

                _ = sigterm.recv() => {
                    kmsg::warn!("Received SIGTERM");
                }

                _ = sigint.recv() => {
                    kmsg::warn!("Received SIGINT");
                }

                () = self.notify.wait_readable() => self.process_notifications().await,

                () = wait(next_due), if next_due.is_some() => self.dispatch(Event::Timer).await,

                _ = sweep.tick() => {
                    let exits = self.reaper.reap_all();
                    if !exits.is_empty() {
                        self.process_exits(exits).await;
                    }
                }
            }
        }
    }

    async fn dispatch(&mut self, event: Event) {
        let mut next = Some(event);
        loop {
            let effect = self.advance(next.take());
            match effect {
                Some(effect) => next = self.execute(effect).await,
                None => return,
            }
        }
    }

    fn advance(&mut self, event: Option<Event>) -> Option<PendingEffect> {
        let now = self.clock.now();
        let step = match event {
            Some(event) => self.supervisor.step(now, event.as_input()),
            None => self.supervisor.step(now, Input::Poll),
        };
        let effect = match step {
            Step::Effect(effect) => Some(PendingEffect::from_effect(effect)),
            Step::Wait => None,
        };
        self.drain_observations();

        effect
    }

    async fn execute(&mut self, effect: PendingEffect) -> Option<Event> {
        match effect {
            PendingEffect::Spawn { name, command } => Some(self.spawn(&name, &command)),
            PendingEffect::ReleaseCgroup(name) => {
                cgroup::release::run(&name).await;

                None
            }
            PendingEffect::PublishStatus => {
                status::publish(self.supervisor.states(), &self.status);

                None
            }
        }
    }

    fn spawn(&mut self, name: &str, command: &str) -> Event {
        let assets = self.assets.get(name);
        let target = Target {
            name,
            command,
            sandbox: assets.and_then(|assets| assets.sandbox.as_ref()),
            listener_fd: assets.and_then(|assets| assets.listener_fd.as_ref()),
        };
        match self.spawner.spawn(&target) {
            Ok(result) => {
                self.reaper.track(result.pid, name.to_owned());
                logger::sources::capture(name, result.stdout, result.stderr, &self.logger);
                Event::Spawned {
                    name: name.to_owned(),
                    pid: result.pid,
                }
            }
            Err(error) => Event::SpawnFailed {
                name: name.to_owned(),
                error: error.to_string(),
            },
        }
    }

    async fn process_exits(&mut self, exits: Vec<(String, ChildExit)>) {
        for (name, exit) in exits {
            self.dispatch(Event::Exited {
                name,
                pid: exit.pid,
                exit_code: exit.exit_code,
                signal: exit.signal,
            })
            .await;
        }
    }

    async fn process_notifications(&mut self) {
        for notification in self.collect_notifications() {
            self.dispatch(Event::Notification(notification)).await;
        }
    }

    fn collect_notifications(&self) -> Vec<OwnedNotification> {
        let mut notifications = Vec::new();
        let _received: bool = self.notify.drain(|notification| {
            notifications.extend(OwnedNotification::from_api(notification));
        });

        notifications
    }

    fn drain_observations(&mut self) {
        for observation in self.supervisor.drain_observations() {
            log_observation(&observation);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::loader::Loaded;

    #[tokio::test]
    async fn empty_exit_batch_publishes_nothing() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let (writer, _reader, actor) = logger::create();
        tokio::spawn(actor.run());
        let (status, mut status_rx) = status::channel();
        let loaded = Loaded {
            services: Vec::new(),
            sandboxes: HashMap::new(),
        };
        let mut driver =
            Driver::with_dir(loaded, writer, status, dir.path()).expect("driver setup");
        status_rx.borrow_and_update();

        // ACT
        driver.process_exits(Vec::new()).await;

        // ASSERT
        assert!(!status_rx.has_changed().expect("sender alive"));
    }
}
