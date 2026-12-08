//! The one owner of the controller. Every request to it goes through this
//! task, because the module serves one client at a time.
//!
//! Pages and agents never wait on the controller for what the database can
//! answer. They change the database and wake this task, which makes the
//! controller match it: it reads the schedule, writes only the pages that
//! differ, reads each back, and records the revision the controller now
//! holds. A change that fails is tried again, sooner at first, then every
//! ten minutes. Once an hour it reads the schedule even with nothing to send,
//! to find changes someone made at the controller (the dial, the Rain Bird
//! app). The database wins: they are replaced, and recorded so the app can
//! offer them back.
//!
//! Watering now and stopping are commands, not state, and do not wait: they
//! jump the queue, even between the pages of a sync.
//!
//! It also runs the planner (planner.rs) every few minutes and after every
//! change: which programs of the library the three slots should hold now.
//! When that changes it records the new slots, which takes a revision like
//! any change, and the next sync writes them.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::time::Instant;

use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::clock;
use crate::controller::{Controller, ControllerError};
use crate::db::Db;
use crate::planner;
use crate::profiles;
use crate::restrictions::Date;
use crate::schedule::{self, Global, Pages, Plan};
use crate::sip::{self, Body, Command};
use crate::sprinklers::Error;

/// How long a reading of what the controller is doing answers every page.
const FRESH: Duration = Duration::from_secs(5);
/// How long a reading of the controller's settings page answers.
const SETTINGS_FRESH: Duration = Duration::from_secs(60);
/// How often the schedule is read with nothing to send, to find changes made
/// at the controller. Each reading is twelve requests, about fifteen seconds
/// the Rain Bird app cannot use the module.
const CHECK_EVERY: Duration = Duration::from_secs(60 * 60);
/// The first wait after a sync fails, doubled each time up to `RETRY_MOST`.
const RETRY_FIRST: Duration = Duration::from_secs(30);
const RETRY_MOST: Duration = Duration::from_secs(10 * 60);
/// The longest a request waits for its turn and its answer.
const ANSWER_WITHIN: Duration = Duration::from_secs(120);
/// How often the planner looks again with nothing changed. A swap is due a
/// half hour before a start at the latest (planner.rs), so this leaves time
/// for a sync that fails once or twice.
const PLAN_EVERY: Duration = Duration::from_secs(5 * 60);
/// How often the controller's clock is read again: it moves for daylight
/// saving, and drifts.
const CLOCK_EVERY: Duration = Duration::from_secs(60 * 60);

type Reply<T> = oneshot::Sender<Result<T, Error>>;

enum Job {
    Start {
        zone: u16,
        minutes: u8,
        reply: Reply<()>,
    },
    Stop {
        reply: Reply<()>,
    },
    RainDelay {
        days: u16,
        reply: Reply<()>,
    },
    Today {
        reply: Reply<Date>,
    },
    /// Read what the controller is doing into the database.
    Read {
        reply: Option<Reply<()>>,
    },
    /// Talk to another controller from now on.
    Connect {
        controller: Arc<Controller>,
        reply: Reply<()>,
    },
}

/// The model and wiring, read once per controller.
#[derive(Clone)]
pub(crate) struct Fixed {
    pub(crate) model_id: String,
    pub(crate) wired: Vec<u16>,
}

/// The handle pages and agents use.
pub(crate) struct Worker {
    urgent: mpsc::UnboundedSender<Job>,
    jobs: mpsc::UnboundedSender<Job>,
    sync: Arc<Notify>,
    attempts: watch::Receiver<u64>,
    time_zone: watch::Sender<Option<TimeZone>>,
}

impl Worker {
    /// `time_zone`: the zone to keep the controller's clock in, if any.
    pub(crate) fn spawn(
        db: Db,
        controller: Option<Arc<Controller>>,
        time_zone: Option<TimeZone>,
    ) -> Self {
        let (urgent, urgent_rx) = mpsc::unbounded_channel();
        let (jobs, jobs_rx) = mpsc::unbounded_channel();
        let sync = Arc::new(Notify::new());
        let (attempts_tx, attempts) = watch::channel(0);
        let (time_zone, time_zone_rx) = watch::channel(time_zone);
        let task = Task {
            db,
            controller,
            urgent: urgent_rx,
            jobs: jobs_rx,
            sync: sync.clone(),
            attempts: attempts_tx,
            fixed: None,
            global: None,
            last_read: None,
            next_check: Instant::now(),
            retry: None,
            next_plan: Instant::now(),
            clock: None,
            time_zone: time_zone_rx,
        };
        tokio::spawn(task.run());
        Self {
            urgent,
            jobs,
            sync,
            attempts,
            time_zone,
        }
    }

    /// Keep the controller's clock in this zone from now on, or leave it
    /// alone. The worker reads the clock again at its next plan.
    pub(crate) fn keep_clock_in(&self, time_zone: Option<TimeZone>) {
        self.time_zone.send_replace(time_zone);
    }

    /// Water a zone now. Answers once the controller has it and a fresh
    /// reading is in the database.
    pub(crate) async fn start(&self, zone: u16, minutes: u8) -> Result<(), Error> {
        ask(&self.urgent, |reply| Job::Start {
            zone,
            minutes,
            reply,
        })
        .await
    }

    pub(crate) async fn stop(&self) -> Result<(), Error> {
        ask(&self.urgent, |reply| Job::Stop { reply }).await
    }

    pub(crate) async fn rain_delay(&self, days: u16) -> Result<(), Error> {
        ask(&self.jobs, |reply| Job::RainDelay { days, reply }).await
    }

    /// Today by the controller's clock: the day it waters by.
    pub(crate) async fn today(&self) -> Result<Date, Error> {
        ask(&self.jobs, |reply| Job::Today { reply }).await
    }

    /// Read what the controller is doing, and wait for it.
    pub(crate) async fn read(&self) -> Result<(), Error> {
        ask(&self.jobs, |reply| Job::Read { reply: Some(reply) }).await
    }

    /// Read what the controller is doing when its turn comes, unless a
    /// reading is a few seconds old.
    pub(crate) fn read_soon(&self) {
        let _ = self.jobs.send(Job::Read { reply: None });
    }

    pub(crate) async fn connect(&self, controller: Arc<Controller>) -> Result<(), Error> {
        ask(&self.jobs, |reply| Job::Connect { controller, reply }).await
    }

    /// Something the controller should hold has changed: send it now, even
    /// if the last try failed a moment ago.
    pub(crate) fn sync_soon(&self) {
        self.sync.notify_one();
    }

    /// Wait for the next sync to finish, or for `within`.
    pub(crate) async fn synced(&self, within: Duration) {
        let mut attempts = self.attempts.clone();
        attempts.mark_unchanged();
        self.sync_soon();
        let _ = tokio::time::timeout(within, attempts.changed()).await;
    }
}

async fn ask<T>(
    queue: &mpsc::UnboundedSender<Job>,
    job: impl FnOnce(Reply<T>) -> Job,
) -> Result<T, Error> {
    let (reply, answer) = oneshot::channel();
    queue
        .send(job(reply))
        .map_err(|_| unanswered("the controller's worker has stopped"))?;
    match tokio::time::timeout(ANSWER_WITHIN, answer).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err(unanswered("the controller's worker has stopped")),
        Err(_) => Err(unanswered("the controller did not answer in time")),
    }
}

fn unanswered(why: &str) -> Error {
    Error::Controller(ControllerError::Unreachable(why.into()))
}

struct Task {
    db: Db,
    controller: Option<Arc<Controller>>,
    urgent: mpsc::UnboundedReceiver<Job>,
    jobs: mpsc::UnboundedReceiver<Job>,
    sync: Arc<Notify>,
    attempts: watch::Sender<u64>,
    fixed: Option<Fixed>,
    global: Option<(Instant, Global)>,
    last_read: Option<Instant>,
    /// When to read the schedule even with nothing to send.
    next_check: Instant,
    /// After a failed sync: when to try again, and the wait before that.
    retry: Option<(Instant, Duration)>,
    /// When the planner looks next.
    next_plan: Instant,
    /// When the controller's clock was last read.
    clock: Option<Instant>,
    /// The zone to keep the controller's clock in (clock.rs), if any.
    time_zone: watch::Receiver<Option<TimeZone>>,
}

impl Task {
    async fn run(mut self) {
        loop {
            while let Ok(job) = self.urgent.try_recv() {
                self.handle(job).await;
            }
            if let Ok(job) = self.jobs.try_recv() {
                self.handle(job).await;
                continue;
            }
            if self.controller.is_some() && Instant::now() >= self.next_plan {
                self.plan().await;
            }
            if self.sync_due().await {
                self.sync().await;
                continue;
            }
            let wake = self
                .retry
                .map_or(self.next_check, |(at, _)| at)
                .min(self.next_plan);
            tokio::select! {
                biased;
                job = self.urgent.recv() => match job {
                    Some(job) => self.handle(job).await,
                    None => return,
                },
                job = self.jobs.recv() => match job {
                    Some(job) => self.handle(job).await,
                    None => return,
                },
                _ = self.sync.notified() => {
                    self.retry = None;
                    self.next_plan = Instant::now();
                }
                _ = tokio::time::sleep_until(wake) => {}
            }
        }
    }

    /// Whether to sync now: a change waits, the programs have never been
    /// read, or the hourly check is due. Never while a failed try waits out
    /// its pause, and never for a controller without programs.
    async fn sync_due(&self) -> bool {
        if self.controller.is_none() {
            return false;
        }
        if self
            .fixed
            .as_ref()
            .is_some_and(|f| !schedule::supported(&f.model_id))
        {
            return false;
        }
        if self.retry.is_some_and(|(at, _)| Instant::now() < at) {
            return false;
        }
        if Instant::now() >= self.next_check {
            return true;
        }
        let (Ok(sync), Ok(desired)) = (self.db.sync().await, self.db.desired().await) else {
            return false;
        };
        sync.revision > sync.synced_revision || !desired.imported()
    }

    async fn handle(&mut self, job: Job) {
        match job {
            Job::Start {
                zone,
                minutes,
                reply,
            } => {
                let result = self
                    .command(Command::RunZone { zone, minutes })
                    .await
                    .map(|_| tracing::info!(zone, minutes, "started watering"));
                self.event(
                    &result,
                    "started",
                    serde_json::json!({ "zone": zone, "minutes": minutes }),
                )
                .await;
                let _ = reply.send(self.then_read(result).await);
            }
            Job::Stop { reply } => {
                let result = self
                    .command(Command::StopIrrigation)
                    .await
                    .map(|_| tracing::info!("stopped watering"));
                self.event(&result, "stopped", serde_json::json!({})).await;
                let _ = reply.send(self.then_read(result).await);
            }
            Job::RainDelay { days, reply } => {
                let result = self
                    .command(Command::SetRainDelay { days })
                    .await
                    .map(|_| tracing::info!(days, "set rain delay"));
                // The settings page holds the rain delay too.
                self.global = None;
                self.event(&result, "rain_delay", serde_json::json!({ "days": days }))
                    .await;
                let _ = reply.send(self.then_read(result).await);
            }
            Job::Today { reply } => {
                let result = match self.command(Command::CurrentDate).await {
                    Ok(answer) => sip::date(&answer)
                        .map(|(year, month, day)| Date { year, month, day })
                        .map_err(Error::from),
                    Err(e) => Err(e),
                };
                let _ = reply.send(result);
            }
            Job::Read { reply } => {
                let fresh = self.last_read.is_some_and(|at| at.elapsed() < FRESH);
                match reply {
                    Some(reply) => {
                        let _ = reply.send(self.read().await);
                    }
                    None if fresh => {}
                    None => {
                        if let Err(e) = self.read().await {
                            tracing::warn!(error = %e, "could not read the controller");
                        }
                    }
                }
            }
            Job::Connect { controller, reply } => {
                self.controller = Some(controller);
                self.fixed = None;
                self.global = None;
                self.last_read = None;
                self.retry = None;
                self.clock = None;
                // Read the schedule of the new controller at once: the app's
                // programs go to it.
                self.next_check = Instant::now();
                self.next_plan = Instant::now();
                let _ = reply.send(self.db.forget_controller().await.map_err(Error::from));
            }
        }
    }

    /// Record a command that worked; one that failed is the caller's to see.
    async fn event(&self, result: &Result<(), Error>, kind: &str, detail: serde_json::Value) {
        if result.is_ok()
            && let Err(e) = self.db.event(kind, &detail).await
        {
            tracing::warn!(error = %e, kind, "could not record what happened");
        }
    }

    /// After a command, a reading that shows it.
    async fn then_read(&mut self, result: Result<(), Error>) -> Result<(), Error> {
        result?;
        self.read().await
    }

    fn controller(&self) -> Result<Arc<Controller>, Error> {
        self.controller.clone().ok_or(Error::NotSetUp)
    }

    async fn command(&self, command: Command) -> Result<String, Error> {
        Ok(self.controller()?.send(command).await?)
    }

    /// A request in the middle of a sync: watering now and stopping go
    /// first.
    async fn send(&mut self, command: Command) -> Result<String, Error> {
        while let Ok(job) = self.urgent.try_recv() {
            self.handle(job).await;
        }
        self.command(command).await
    }

    async fn fixed(&mut self) -> Result<Fixed, Error> {
        if let Some(f) = &self.fixed {
            return Ok(f.clone());
        }
        let (model_id, protocol) =
            sip::model_and_version(&self.command(Command::ModelAndVersion).await?)?;
        let wired = sip::zones(&self.command(Command::AvailableStations).await?)?;
        self.db.set_fixed(&model_id, &protocol, &wired).await?;
        let fixed = Fixed { model_id, wired };
        self.fixed = Some(fixed.clone());
        Ok(fixed)
    }

    /// Load the programs the planner wants into the slots, as a change for
    /// the next sync. Nothing happens until the programs have been read from
    /// the controller once, or while its clock cannot be read.
    async fn plan(&mut self) {
        self.next_plan = Instant::now() + PLAN_EVERY;
        if let Err(e) = self.try_plan().await {
            tracing::warn!(error = %e, "could not plan which programs the controller holds");
        }
    }

    async fn try_plan(&mut self) -> Result<(), Error> {
        let fixed = self.fixed().await?;
        if !schedule::supported(&fixed.model_id) || !self.db.desired().await?.imported() {
            return Ok(());
        }
        let now = self.local_minute().await?;
        let pages = self.db.observed().await?.pages;
        let entries = entries(&self.db.programs().await?, pages.as_ref());
        let held = self.db.held().await?;
        let outcome = planner::plan(&entries, held, now);
        if let Some(clash) = &outcome.clash {
            tracing::warn!(programs = ?clash.programs, "more programs need the controller than it holds");
        }
        if outcome.slots != held
            && let Some(revision) = self.db.load(outcome.slots).await?
        {
            tracing::info!(slots = ?outcome.slots, was = ?held, revision, "loaded programs into the controller's slots");
            self.db
                .event(
                    "loaded",
                    &serde_json::json!({ "slots": outcome.slots, "was": held }),
                )
                .await?;
        }
        Ok(())
    }

    /// Now on the controller's clock, in minutes since 1970: its clock read
    /// up to an hour ago, moved on by the time since. With a time zone set,
    /// a clock found off is set right first (clock.rs).
    async fn local_minute(&mut self) -> Result<i64, Error> {
        let zone_changed = self.time_zone.has_changed().unwrap_or(false);
        let stale = zone_changed || self.clock.is_none_or(|at| at.elapsed() >= CLOCK_EVERY);
        if stale {
            let mut local = self.read_clock().await?;
            let time_zone = self.time_zone.borrow_and_update().clone();
            if let Some(time_zone) = time_zone {
                match self.keep_clock(&time_zone, local).await {
                    Ok(Some(set)) => local = set,
                    Ok(None) => {}
                    Err(e) => tracing::warn!(error = %e, "could not set the controller's clock"),
                }
            }
            self.db
                .set_clock(local - crate::sprinklers::now() as i64)
                .await?;
            self.clock = Some(Instant::now());
        }
        let (offset, _) = self
            .db
            .clock()
            .await?
            .ok_or_else(|| Error::Invalid("the controller's clock has not been read".into()))?;
        Ok((crate::sprinklers::now() as i64 + offset).div_euclid(60))
    }

    /// The controller's clock as local seconds since 1970.
    async fn read_clock(&mut self) -> Result<i64, Error> {
        let (year, month, day) = sip::date(&self.command(Command::CurrentDate).await?)?;
        let (hour, minute, second) = sip::time(&self.command(Command::CurrentTime).await?)?;
        Ok(planner::minute(year, month, day, hour, minute) * 60 + i64::from(second))
    }

    /// Set the controller's clock if it reads more than the tolerance off,
    /// then read it again: the new reading, or none when it was left alone.
    async fn keep_clock(&mut self, time_zone: &TimeZone, read: i64) -> Result<Option<i64>, Error> {
        let now = Timestamp::now().to_zoned_datetime(time_zone.clone());
        let watering = !sip::zones(&self.command(Command::ActiveStations).await?)?.is_empty();
        let off_by = match clock::verdict(read, &now, watering) {
            clock::Verdict::Right => return Ok(None),
            clock::Verdict::Later { off_by, why } => {
                tracing::info!(
                    off_by,
                    why,
                    "the controller's clock is off; leaving it for now"
                );
                return Ok(None);
            }
            clock::Verdict::Set { off_by } => off_by,
        };
        let now = Timestamp::now().to_zoned_datetime(time_zone.clone());
        self.command(Command::SetDate {
            year: now.year() as u16,
            month: now.month() as u8,
            day: now.day() as u8,
        })
        .await?;
        // The time as it is once the date has gone, not as it was before.
        let now = Timestamp::now().to_zoned_datetime(time_zone.clone());
        self.command(Command::SetTime {
            hour: now.hour() as u8,
            minute: now.minute() as u8,
            second: now.second() as u8,
        })
        .await?;
        let after = self.read_clock().await?;
        let still_off =
            after - clock::local_seconds(&Timestamp::now().to_zoned_datetime(time_zone.clone()));
        tracing::info!(off_by, still_off, zone = %time_zone.iana_name().unwrap_or("?"), "set the controller's clock");
        self.db
            .event(
                "clock_set",
                &serde_json::json!({ "off_by": off_by, "still_off": still_off }),
            )
            .await?;
        Ok(Some(after))
    }

    /// What the controller is doing now, into the database.
    async fn read(&mut self) -> Result<(), Error> {
        let fixed = self.fixed().await?;
        let running = sip::zones(&self.command(Command::ActiveStations).await?)?;
        let rain_sensor_active = sip::rain_sensor(&self.command(Command::RainSensor).await?)?;
        let rain_delay_days = sip::rain_delay(&self.command(Command::RainDelay).await?)?;
        let rain_sensor_enabled = if schedule::supported(&fixed.model_id) {
            Some(self.global().await?.sensor_obeyed())
        } else {
            None
        };
        self.db
            .set_reading(
                &running,
                rain_sensor_active,
                rain_sensor_enabled,
                rain_delay_days,
            )
            .await?;
        self.last_read = Some(Instant::now());
        Ok(())
    }

    /// The controller's settings page, as read up to a minute ago.
    async fn global(&mut self) -> Result<Global, Error> {
        if let Some((at, global)) = self.global
            && at.elapsed() < SETTINGS_FRESH
        {
            return Ok(global);
        }
        let reply = self
            .command(Command::SchedulePage {
                page: schedule::GLOBAL_PAGE,
            })
            .await?;
        let global = Global::decode(&sip::schedule_page(&reply, schedule::GLOBAL_PAGE)?)?;
        self.global = Some((Instant::now(), global));
        Ok(global)
    }

    async fn sync(&mut self) {
        let result = self.reconcile().await;
        let now = Instant::now();
        match result {
            Ok(()) => {
                self.retry = None;
                self.next_check = now + CHECK_EVERY;
                // The first sync imports the programs, and a later one may
                // find them changed at the controller: plan with what it read.
                self.next_plan = now;
            }
            Err(e) => {
                let wait = self
                    .retry
                    .map_or(RETRY_FIRST, |(_, last)| (last * 2).min(RETRY_MOST));
                self.retry = Some((now + wait, wait));
                self.next_check = self.next_check.max(now + wait);
                tracing::warn!(error = %e, retry_in = wait.as_secs(), "could not bring the controller up to date");
                if let Err(e) = self.db.sync_failed(&e.to_string()).await {
                    tracing::warn!(error = %e, "could not record the failed sync");
                }
            }
        }
        self.attempts.send_modify(|n| *n += 1);
    }

    /// Make the controller hold what the database says.
    async fn reconcile(&mut self) -> Result<(), Error> {
        let fixed = self.fixed().await?;
        if !schedule::supported(&fixed.model_id) {
            return Ok(());
        }
        let wired = fixed.wired.clone();
        // A program the controller cannot take fails here, before any of
        // its time is spent.
        let mut desired = self.db.desired().await?;
        plans(&desired, &wired)?;

        let read = self.read_pages().await?;
        if !desired.imported() {
            for slot in desired.slots.iter().filter(|s| s.change.is_none()) {
                self.db
                    .import_program(slot.index, &read.change(slot.index, &wired))
                    .await?;
            }
            tracing::info!("read the programs from the controller into the database");
            self.db.upgrade_profiles().await?;
            self.db.own_programs().await?;
            desired = self.db.desired().await?;
        }
        let plans = plans(&desired, &wired)?;
        let next = plans
            .iter()
            .fold(read.clone(), |pages, (p, plan)| pages.with(*p, plan));

        // Programs that differ from what the controller last held were
        // changed there. Ones that now match the app's lose nothing.
        let mut drift = BTreeMap::new();
        let mut drift_held = BTreeMap::new();
        let held = self.db.held().await?;
        if let Some(known) = self.db.observed().await?.pages {
            for slot in &desired.slots {
                let p = slot.index;
                let there = read.change(p, &wired);
                let wanted = slot.change.clone().unwrap_or_default();
                if !schedule::same(&there, &known.change(p, &wired), &wired)
                    && !schedule::same(&there, &wanted, &wired)
                {
                    drift.insert(profiles::letter(p), there);
                    if let Some(id) = held[p] {
                        drift_held.insert(profiles::letter(p), id);
                    }
                }
            }
        }

        let writes = next.changed(&read);
        for (page, body) in &writes {
            self.write_page(*page, body).await?;
        }
        let mut wrote = writes.len();
        if let Some(obeyed) = desired.rain_sensor {
            let global = Global::decode(&self.page(schedule::GLOBAL_PAGE).await?)?;
            let wanted = global.with_sensor(obeyed);
            if wanted != global {
                self.write_page(schedule::GLOBAL_PAGE, &wanted.encode())
                    .await?;
                wrote += 1;
            }
            self.global = Some((Instant::now(), wanted));
        }
        if !drift.is_empty() {
            tracing::warn!(programs = ?drift.keys().collect::<Vec<_>>(), "replaced programs changed at the controller");
        }
        if wrote > 0 {
            tracing::info!(
                revision = desired.revision,
                pages = wrote,
                "brought the controller up to date"
            );
        }
        self.db
            .synced(desired.revision, &next, wrote, &drift, &drift_held)
            .await?;
        Ok(())
    }

    /// A schedule page, in the middle of a sync.
    async fn page(&mut self, page: u8) -> Result<Vec<u8>, Error> {
        let reply = self.send(Command::SchedulePage { page }).await?;
        Ok(sip::schedule_page(&reply, page)?)
    }

    /// Write one schedule page and read it back.
    async fn write_page(&mut self, page: u8, body: &[u8]) -> Result<(), Error> {
        self.send(Command::SetSchedulePage {
            page,
            body: Body::new(body),
        })
        .await?;
        let kept = self.page(page).await?;
        if kept.get(..body.len()) != Some(body) {
            return Err(Error::Controller(ControllerError::Protocol(format!(
                "the controller kept schedule page {page:02X} as {kept:02X?}, not {body:02X?}"
            ))));
        }
        Ok(())
    }

    /// The whole schedule: twelve pages, one request each.
    async fn read_pages(&mut self) -> Result<Pages, Error> {
        let mut info = Vec::with_capacity(schedule::PROGRAMS);
        let mut starts = Vec::with_capacity(schedule::PROGRAMS);
        for p in 0..schedule::PROGRAMS {
            info.push(schedule::Info::decode(
                &self.page(schedule::info_page(p)).await?,
            )?);
            starts.push(schedule::decode_starts(
                &self.page(schedule::starts_page(p)).await?,
            )?);
        }
        let mut runs = [[0; schedule::PROGRAMS]; schedule::ZONES];
        for pair in 0..schedule::PAIRS {
            let [a, b] = schedule::decode_runs(&self.page(schedule::run_page(pair)).await?)?;
            runs[pair * 2] = a;
            runs[pair * 2 + 1] = b;
        }
        Ok(Pages {
            info: info.try_into().expect("one per program"),
            starts: starts.try_into().expect("one per program"),
            runs,
        })
    }
}

/// The programs the database wants, checked against the wiring. Programs
/// not read from the controller yet are left out.
fn plans(desired: &crate::db::Desired, wired: &[u16]) -> Result<Vec<(usize, Plan)>, Error> {
    desired
        .slots
        .iter()
        .filter_map(|slot| Some((slot.index, slot.change.as_ref()?)))
        .map(|(p, change)| {
            schedule::plan(change, wired)
                .map(|plan| (p, plan))
                .map_err(|e| Error::Invalid(format!("program {}: {e}", profiles::letter(p))))
        })
        .collect()
}

/// The programs in the schedule, as the planner takes them: how long a start
/// lasts at the highest seasonal adjust any slot has, since any slot may
/// take it.
pub(crate) fn entries(
    programs: &[crate::db::Stored],
    pages: Option<&Pages>,
) -> Vec<planner::Entry> {
    let adjust = pages
        .map(|p| {
            (0..planner::SLOTS)
                .map(|slot| schedule::seasonal_adjust(p, slot))
                .max()
                .unwrap_or(100)
        })
        .unwrap_or(100);
    programs
        .iter()
        .filter(|p| p.enabled)
        .filter_map(|p| {
            let change = p.change.clone()?;
            let total: i64 = change.run_times.iter().map(|r| i64::from(r.minutes)).sum();
            Some(planner::Entry {
                id: p.id,
                name: p.name.clone(),
                change,
                minutes: (total * i64::from(adjust) + 99) / 100,
            })
        })
        .collect()
}
