//! What the dashboard and agents can see and do, in one place, so the two can
//! never disagree: a page and an MCP tool call the same functions.
//!
//! Everything here answers from the database (db.rs) and changes it. What
//! the controller should hold goes to it in the background (worker.rs), so
//! a change answers at once and says whether the controller has it yet.
//! Watering now, stopping and the rain delay are commands: they wait for the
//! controller.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, Notify};

use crate::controller::{Controller, ControllerError};
use crate::db::{self, Db};
use crate::planner;
use crate::profiles;
use crate::restrictions::{self, Applied, Site};
use crate::schedule::{self, Frequency, Pages, Program, ProgramChange, ZoneMinutes};
use crate::settings::{self, ConnectionChange, Source};
use crate::sip::{self, Command};
use crate::worker::{self, Fixed, Worker};

/// The longest manual run accepted. The frame holds up to 255 minutes; three
/// hours is already more than any zone here needs.
pub(crate) const MAX_MINUTES: u8 = 180;
/// The longest rain delay the controller takes.
pub(crate) const MAX_DELAY_DAYS: u16 = 14;
/// A reading older than this is read again in the background when a page
/// asks. Each reading is three or four requests, and the module serves one
/// client at a time.
const STALE: u64 = 15;
/// How long a page waits for the programs to be read the first time.
const FIRST_READ_WITHIN: Duration = Duration::from_secs(90);

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error(transparent)]
    Controller(#[from] ControllerError),
    #[error("no controller is set up yet: add one in Settings")]
    NotSetUp,
    #[error("zone {zone} is not wired to this controller (zones: {wired:?})")]
    UnknownZone { zone: u16, wired: Vec<u16> },
    #[error("minutes must be 1 to {MAX_MINUTES}")]
    Minutes,
    #[error("a rain delay is 0 to {MAX_DELAY_DAYS} days")]
    Days,
    #[error("{0}")]
    Invalid(String),
    #[error("there is no run {0}")]
    UnknownProgram(String),
    #[error("programs can be read and set only on an ESP-TM2, not a {0}")]
    NoPrograms(&'static str),
    #[error("there is no schedule {0}")]
    UnknownProfile(String),
    #[error("the programs have not been read from the controller yet{}", .0.as_ref().map(|e| format!(": {e}")).unwrap_or_default())]
    NotReadYet(Option<String>),
    #[error("{0}")]
    Storage(String),
}

impl From<sqlx::Error> for Error {
    fn from(e: sqlx::Error) -> Self {
        tracing::error!(error = %e, "the database failed");
        Error::Storage(format!("the app's database failed: {e}"))
    }
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Zone {
    pub(crate) zone: u16,
    pub(crate) name: String,
    pub(crate) running: bool,
}

/// One reading of the controller.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Status {
    /// "ESP-TM2".
    pub(crate) model: String,
    /// The model ID the controller reports, e.g. "010A".
    pub(crate) model_id: String,
    pub(crate) protocol: String,
    /// Every zone wired to the controller, in order.
    pub(crate) zones: Vec<Zone>,
    /// The zones watering now: on a residential controller, at most one.
    pub(crate) running: Vec<u16>,
    /// True while the rain sensor reports rain. It holds back the schedule
    /// only while `rain_sensor_enabled`.
    pub(crate) rain_sensor_active: bool,
    /// Whether the controller obeys the rain sensor; false when it is
    /// bypassed. Absent on controllers whose settings this cannot read. As
    /// set in the app, even before the controller has it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rain_sensor_enabled: Option<bool>,
    /// The rain sensor setting has not reached the controller yet.
    pub(crate) rain_sensor_pending: bool,
    /// Days left of a rain delay; 0 is none.
    pub(crate) rain_delay_days: u16,
    /// When this was read, in Unix seconds.
    pub(crate) read_at: u64,
}

/// Every schedule with its runs, which one is in use, and how far the
/// controller has caught up.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Schedule {
    /// Every schedule, oldest first.
    pub(crate) schedules: Vec<ScheduleView>,
    /// The id of the schedule in use: its runs water.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) in_use: Option<i64>,
    /// The water restriction rules a schedule can be set for.
    pub(crate) rules: Vec<RuleView>,
    /// When the controller's schedule was last read or written, in Unix
    /// seconds.
    pub(crate) read_at: u64,
    pub(crate) sync: SyncView,
    /// Programs someone changed at the controller, which the app's replaced.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) drift: Option<DriftView>,
    /// More programs in the schedule water at once than the controller
    /// holds: the ones that miss a slot miss their starts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) clash: Option<String>,
}

/// A schedule: a named set of runs.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct ScheduleView {
    pub(crate) id: i64,
    pub(crate) name: String,
    /// Its runs water.
    pub(crate) in_use: bool,
    /// The water restriction rule it is for ("stage-1"), and how a page
    /// names it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rule: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rule_label: Option<String>,
    pub(crate) runs: Vec<Program>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct RuleView {
    pub(crate) rule: &'static str,
    pub(crate) label: &'static str,
}

/// A run as a page or an agent sends it: all of it, and its name if given.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProgramBody {
    #[serde(default)]
    pub(crate) name: Option<String>,
    #[serde(default)]
    pub(crate) frequency: Frequency,
    #[serde(default)]
    pub(crate) weekdays: Vec<String>,
    #[serde(default)]
    pub(crate) every_days: Option<u8>,
    pub(crate) starts: Vec<String>,
    pub(crate) run_times: Vec<ZoneMinutes>,
}

impl ProgramBody {
    fn split(self) -> (Option<String>, ProgramChange) {
        let change = ProgramChange {
            frequency: self.frequency,
            weekdays: self.weekdays,
            every_days: self.every_days,
            starts: self.starts,
            run_times: self.run_times,
        };
        (self.name, change)
    }
}

/// Whether the controller holds what the app says.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct SyncView {
    /// "synced": the controller has every change. "pending": a change is on
    /// its way. "failing": the last try to send one failed, see `error`.
    pub(crate) state: &'static str,
    /// When the oldest change it does not have was made, in Unix seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) pending_since: Option<u64>,
    /// When the controller last caught up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) synced_at: Option<u64>,
    /// Why the last try failed. Also set while synced, when the hourly check
    /// of the controller could not reach it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) attempted_at: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct DriftView {
    /// When it was found, in Unix seconds.
    pub(crate) at: u64,
    /// The controller's version of each program that was changed there.
    pub(crate) programs: Vec<Program>,
}

/// The water utility's restrictions, as last checked.
#[derive(Clone, Debug, Default, Serialize)]
pub(crate) struct Restrictions {
    /// Whether the api follows them, applying the profile each stage calls
    /// for when the stage changes.
    pub(crate) following: bool,
    /// Where the stage is read.
    pub(crate) source: &'static str,
    /// The stage in force today.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) stage: Option<u8>,
    /// Since when ("2026-11-20"), if the site says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) since: Option<String>,
    /// A stage announced for a later day.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) upcoming: Option<Upcoming>,
    /// The rule today's stage calls for ("stage-3-winter"), how a page names
    /// it, and the schedule set for it, if one is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rule: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rule_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) profile: Option<String>,
    /// The schedule last put in use for the restrictions, and when (Unix
    /// seconds). A schedule chosen by hand since stays until the stage calls
    /// for another rule.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) applied: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) applied_at: Option<u64>,
    /// When the site was last read, in Unix seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) checked_at: Option<u64>,
    /// What kept the last check from following the stage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) problem: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Upcoming {
    pub(crate) stage: u8,
    /// "2026-12-15".
    pub(crate) from: String,
}

pub(crate) struct Sprinklers {
    db: Db,
    /// The settings in force; held only to read or write them, never across
    /// an await.
    config: std::sync::Mutex<settings::Store>,
    /// One change to the store at a time, so no two read and write over
    /// each other.
    writing: Mutex<()>,
    data_dir: PathBuf,
    worker: Worker,
    site: Site,
    /// Wakes the restrictions loop when following is switched on or off.
    pub(crate) wake: Notify,
    /// One check of the restrictions at a time.
    checking: Mutex<()>,
}

impl Sprinklers {
    pub(crate) fn new(
        db: Db,
        config: settings::Store,
        data_dir: PathBuf,
        site: Site,
    ) -> anyhow::Result<Self> {
        let controller = match config.connection() {
            Some(c) => Some(Arc::new(Controller::new(c.url(), &c.pin)?)),
            None => None,
        };
        let time_zone = config.time_zone().and_then(|z| crate::clock::zone(&z).ok());
        Ok(Self {
            worker: Worker::spawn(db.clone(), controller, time_zone),
            db,
            config: std::sync::Mutex::new(config),
            writing: Mutex::new(()),
            data_dir,
            site,
            wake: Notify::new(),
            checking: Mutex::new(()),
        })
    }

    fn config(&self) -> std::sync::MutexGuard<'_, settings::Store> {
        self.config.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_up(&self) -> Result<(), Error> {
        match self.config().connection() {
            Some(_) => Ok(()),
            None => Err(Error::NotSetUp),
        }
    }

    pub(crate) fn following(&self) -> Option<Source> {
        self.config().restrictions()
    }

    /// The restrictions as last checked.
    pub(crate) async fn restrictions(&self) -> Restrictions {
        let mut out = Restrictions {
            following: self.following().is_some(),
            source: restrictions::HOME,
            ..Restrictions::default()
        };
        match self.db.last_check().await {
            Ok(Some(c)) => {
                out.checked_at = Some(c.checked_at);
                out.stage = c.stage;
                out.since = c.since;
                out.upcoming = c.upcoming.map(|(stage, from)| Upcoming { stage, from });
                out.profile = c.profile;
                if let Some(stage) = c.stage {
                    let today = self.local_date().await;
                    let rule = restrictions::rule_for(stage, today);
                    out.rule_label = Some(restrictions::rule_label(&rule));
                    out.rule = Some(rule);
                }
                out.problem = c.problem;
            }
            Ok(None) => {}
            Err(e) => out.problem = Some(Error::from(e).to_string()),
        }
        if let Ok(Some(a)) = self.db.applied().await {
            out.applied = Some(a.profile);
            out.applied_at = Some(a.at);
        }
        if !out.following {
            out.problem = None;
        }
        out
    }

    /// The settings as the Settings pages show them.
    pub(crate) fn settings(&self) -> settings::View {
        self.config().view(&self.data_dir)
    }

    /// Reach a controller with `change` made to the connection, without
    /// keeping it: its model, firmware and zones. One try, so a wrong PIN
    /// counts once towards the module's lockout.
    pub(crate) async fn try_connection(&self, change: &ConnectionChange) -> Result<Reached, Error> {
        let connection = self
            .config()
            .with_connection(change)
            .map_err(Error::Invalid)?;
        let controller = Controller::new(connection.url(), &connection.pin)
            .map_err(|e| Error::Invalid(e.to_string()))?;
        reach(&controller).await
    }

    /// Keep a connection once it answers, and talk to that controller from
    /// now on. The app's programs go to it.
    pub(crate) async fn set_connection(&self, change: &ConnectionChange) -> Result<Reached, Error> {
        let connection = self
            .config()
            .with_connection(change)
            .map_err(Error::Invalid)?;
        let controller = Controller::new(connection.url(), &connection.pin)
            .map_err(|e| Error::Invalid(e.to_string()))?;
        let reached = reach(&controller).await?;
        let _one = self.writing.lock().await;
        let next = self.config().with_kept_connection(connection.clone());
        self.db.save_settings(&next).await?;
        self.config().keep(next);
        self.worker.connect(Arc::new(controller)).await?;
        tracing::info!(host = %connection.host, model = %reached.model, "set up the controller");
        Ok(reached)
    }

    /// Rename zones. Programs keep their own names (`set_program`).
    pub(crate) async fn set_zone_names(
        &self,
        zones: &BTreeMap<String, String>,
    ) -> Result<settings::View, Error> {
        let _one = self.writing.lock().await;
        let next = self
            .config()
            .with_zone_names(zones)
            .map_err(Error::Invalid)?;
        self.db.save_settings(&next).await?;
        self.config().keep(next);
        Ok(self.settings())
    }

    /// Rename one zone; an empty name goes back to its number.
    pub(crate) async fn rename_zone(&self, zone: u16, name: &str) -> Result<Status, Error> {
        let wired = self.fixed().await?.wired;
        if !wired.contains(&zone) {
            return Err(Error::UnknownZone { zone, wired });
        }
        let mut names: BTreeMap<String, String> = self
            .config()
            .zone_names()
            .into_iter()
            .map(|(z, n)| (z.to_string(), n))
            .collect();
        names.insert(zone.to_string(), name.trim().to_string());
        self.set_zone_names(&names).await?;
        self.status_view().await
    }

    /// Follow a utility's water restrictions, or stop following them.
    pub(crate) async fn set_restrictions(
        &self,
        source: Option<Source>,
    ) -> Result<settings::View, Error> {
        {
            let _one = self.writing.lock().await;
            let next = self
                .config()
                .with_restrictions(source)
                .map_err(Error::Invalid)?;
            self.db.save_settings(&next).await?;
            self.config().keep(next);
        }
        self.wake.notify_one();
        tracing::info!(?source, "set the water restrictions to follow");
        Ok(self.settings())
    }

    /// Keep the controller's clock in this time zone, or (none) leave it
    /// alone.
    pub(crate) async fn set_time_zone(
        &self,
        time_zone: Option<&str>,
    ) -> Result<settings::View, Error> {
        let kept = {
            let _one = self.writing.lock().await;
            let next = self
                .config()
                .with_time_zone(time_zone)
                .map_err(Error::Invalid)?;
            self.db.save_settings(&next).await?;
            let kept = next.time_zone.clone();
            self.config().keep(next);
            kept
        };
        self.worker
            .keep_clock_in(kept.as_deref().and_then(|z| crate::clock::zone(z).ok()));
        tracing::info!(time_zone = ?kept, "set the time zone for the controller's clock");
        Ok(self.settings())
    }

    /// Read the stage now, and apply the profile it calls for if that is not
    /// the one last applied for the restrictions.
    pub(crate) async fn check_restrictions(&self) -> Result<Restrictions, Error> {
        if self.following().is_none() {
            return Err(Error::Invalid(
                "water restrictions are not followed: choose a water utility in Settings".into(),
            ));
        }
        let _one = self.checking.lock().await;
        let mut check = db::Check {
            checked_at: now(),
            ..db::Check::default()
        };
        let result = self.follow_stage(&mut check).await;
        if let Err(problem) = &result {
            tracing::warn!(%problem, "could not follow the water restrictions");
        }
        check.problem = result.err();
        self.db.record_check(&check).await?;
        Ok(self.restrictions().await)
    }

    async fn follow_stage(&self, check: &mut db::Check) -> Result<(), String> {
        let (home, notice) = self.site.read().await?;
        let today = self
            .worker
            .today()
            .await
            .map_err(|e| format!("could not read the controller's date: {e}"))?;
        let reading = restrictions::decide(home, notice, today);
        check.stage = reading.stage;
        check.since = reading.since.map(|d| d.to_string());
        check.upcoming = reading
            .upcoming
            .map(|(stage, from)| (stage, from.to_string()));
        tracing::info!(stage = ?reading.stage, upcoming = ?reading.upcoming, "checked the water restrictions");
        if let Some(problem) = reading.problem {
            return Err(problem);
        }
        // A stage announced for later, and today's unknown: nothing changes.
        let Some(stage) = reading.stage else {
            return Ok(());
        };
        let rule = restrictions::rule_for(stage, today);
        let label = restrictions::rule_label(&rule);
        let storage = |e: sqlx::Error| Error::from(e).to_string();
        let Some(wanted) = self.db.profile_for_rule(&rule).await.map_err(storage)? else {
            return Err(format!(
                "Stage {stage} is in force, but no schedule is set for {label}: choose one on the Schedules page"
            ));
        };
        check.profile = Some(wanted.name.clone());
        let done = self
            .db
            .applied()
            .await
            .map_err(storage)?
            .is_some_and(|a| match &a.rule {
                Some(r) => *r == rule,
                None => profiles::same(&a.profile, &wanted.name),
            });
        if done {
            return Ok(());
        }
        self.use_schedule(&wanted.id.to_string())
            .await
            .map_err(|e| format!("could not put {} in use: {e}", wanted.name))?;
        self.db
            .set_applied(&Applied {
                profile: wanted.name.clone(),
                rule: Some(rule.clone()),
                stage,
                at: now(),
            })
            .await
            .map_err(|e| format!("put {} in use, but could not record it: {e}", wanted.name))?;
        tracing::info!(stage, schedule = %wanted.name, "put the schedule for the water restrictions in use");
        Ok(())
    }

    /// The model and wiring, from the database, or read if they never were.
    async fn fixed(&self) -> Result<Fixed, Error> {
        self.set_up()?;
        if let Some(f) = self.known_fixed().await? {
            return Ok(f);
        }
        self.worker.read().await?;
        self.known_fixed()
            .await?
            .ok_or_else(|| Error::Storage("the controller's model was not recorded".into()))
    }

    async fn known_fixed(&self) -> Result<Option<Fixed>, Error> {
        let seen = self.db.observed().await?;
        Ok(seen
            .model_id
            .zip(seen.wired)
            .map(|(model_id, wired)| Fixed { model_id, wired }))
    }

    /// The model and wiring, if this controller keeps its schedule in the
    /// layout schedule.rs knows.
    async fn programmable(&self) -> Result<Fixed, Error> {
        let fixed = self.fixed().await?;
        if !schedule::supported(&fixed.model_id) {
            return Err(Error::NoPrograms(sip::model_name(&fixed.model_id)));
        }
        Ok(fixed)
    }

    /// The controller as last read: at once, from the database. A reading
    /// more than a few seconds old is taken again in the background.
    pub(crate) async fn status(&self) -> Result<Status, Error> {
        self.set_up()?;
        let seen = self.db.observed().await?;
        match seen.read_at {
            None => self.worker.read().await?,
            Some(at) if now().saturating_sub(at) >= STALE => self.worker.read_soon(),
            Some(_) => {}
        }
        self.status_view().await
    }

    async fn status_view(&self) -> Result<Status, Error> {
        let seen = self.db.observed().await?;
        let desired = self.db.desired().await?;
        let sync = self.db.sync().await?;
        let (Some(model_id), Some(wired)) = (seen.model_id, seen.wired) else {
            return Err(Error::Storage(
                "the controller has not been read yet".into(),
            ));
        };
        let names = self.config().zone_names();
        let zones = wired
            .iter()
            .map(|&zone| Zone {
                zone,
                name: zone_name(&names, zone),
                running: seen.running.contains(&zone),
            })
            .collect();
        let programmable = schedule::supported(&model_id);
        Ok(Status {
            model: sip::model_name(&model_id).to_string(),
            model_id,
            protocol: seen.protocol.unwrap_or_default(),
            zones,
            running: seen.running,
            rain_sensor_active: seen.rain_sensor_active.unwrap_or(false),
            rain_sensor_enabled: programmable
                .then(|| desired.rain_sensor.or(seen.rain_sensor_enabled))
                .flatten(),
            rain_sensor_pending: programmable
                && desired.rain_sensor.is_some()
                && desired.rain_sensor_revision > sync.synced_revision,
            rain_delay_days: seen.rain_delay_days.unwrap_or(0),
            read_at: seen.read_at.unwrap_or(0),
        })
    }

    /// Water one zone now, for `minutes`. Whatever was running stops: the
    /// controller runs one zone at a time.
    pub(crate) async fn start(&self, zone: u16, minutes: u8) -> Result<Status, Error> {
        if minutes == 0 || minutes > MAX_MINUTES {
            return Err(Error::Minutes);
        }
        let wired = self.fixed().await?.wired;
        if !wired.contains(&zone) {
            return Err(Error::UnknownZone { zone, wired });
        }
        self.worker.start(zone, minutes).await?;
        self.status_view().await
    }

    /// Stop all watering, manual or scheduled.
    pub(crate) async fn stop(&self) -> Result<Status, Error> {
        self.set_up()?;
        self.worker.stop().await?;
        self.status_view().await
    }

    /// Hold back the schedule for `days` (0 clears the delay).
    pub(crate) async fn set_rain_delay(&self, days: u16) -> Result<Status, Error> {
        if days > MAX_DELAY_DAYS {
            return Err(Error::Days);
        }
        self.set_up()?;
        self.worker.rain_delay(days).await?;
        self.status_view().await
    }

    /// Obey the rain sensor, or bypass it. The controller gets it in the
    /// background; the answer says whether it has.
    pub(crate) async fn set_rain_sensor(&self, enabled: bool) -> Result<Status, Error> {
        self.programmable().await?;
        {
            let _one = self.writing.lock().await;
            self.db.set_rain_sensor(enabled).await?;
        }
        self.worker.sync_soon();
        tracing::info!(enabled, "set rain sensor");
        self.status().await
    }

    /// Every schedule and its runs, as the app holds them.
    pub(crate) async fn schedules(&self) -> Result<Schedule, Error> {
        let fixed = self.programmable().await?;
        self.imported().await?;
        self.schedule_view(&fixed).await
    }

    /// Wait for the programs to be read from the controller the first time,
    /// on a new install.
    async fn imported(&self) -> Result<(), Error> {
        if self.db.desired().await?.imported() {
            return Ok(());
        }
        self.worker.synced(FIRST_READ_WITHIN).await;
        if self.db.desired().await?.imported() {
            return Ok(());
        }
        Err(Error::NotReadYet(self.db.sync().await?.error))
    }

    /// A program by its number, its name, or "A" to "C" for the one that
    /// slot holds now.
    async fn program(&self, reference: &str) -> Result<db::Stored, Error> {
        let reference = reference.trim();
        let unknown = || Error::UnknownProgram(reference.to_string());
        if let Some(slot) = schedule::program_index(reference) {
            let id = self.db.held().await?[slot].ok_or_else(unknown)?;
            return self
                .db
                .find_program(Some(id), "")
                .await?
                .ok_or_else(unknown);
        }
        self.db
            .find_program(reference.parse().ok(), reference)
            .await?
            .ok_or_else(unknown)
    }

    /// Add a run to a schedule, the one in use unless `schedule` names
    /// another. It waters if its schedule is in use; the planner loads it
    /// ahead of its first start.
    pub(crate) async fn create_program(
        &self,
        schedule: Option<&str>,
        body: ProgramBody,
    ) -> Result<Schedule, Error> {
        let fixed = self.programmable().await?;
        self.imported().await?;
        let (name, change) = body.split();
        let name =
            profiles::program_name(name.as_deref().unwrap_or_default()).map_err(Error::Invalid)?;
        schedule::plan(&change, &fixed.wired).map_err(Error::Invalid)?;
        let (id, profile) = {
            let _one = self.writing.lock().await;
            let profile = match schedule {
                Some(reference) => self.profile(reference).await?,
                None => {
                    let id = self.db.in_use().await?.ok_or_else(|| {
                        Error::Invalid(
                            "no schedule is in use: name the schedule to add it to".into(),
                        )
                    })?;
                    self.profile(&id.to_string()).await?
                }
            };
            let mut all = self.db.programs().await?;
            if all.len() >= profiles::MAX_PROGRAMS {
                return Err(Error::Invalid(format!(
                    "there are already {} runs: delete one first",
                    profiles::MAX_PROGRAMS
                )));
            }
            if self.db.name_taken(profile.id, &name, None).await? {
                return Err(Error::Invalid(format!(
                    "{} has a run named {name} already",
                    profile.name
                )));
            }
            if self.db.in_use().await? == Some(profile.id) {
                all.push(db::Stored {
                    id: -1,
                    name: name.clone(),
                    change: Some(change.clone()),
                    enabled: true,
                    slot: None,
                    schedule: Some(profile.id),
                });
                self.check_room(&all).await?;
            }
            (
                self.db.create_program(profile.id, &name, &change).await?,
                profile,
            )
        };
        self.worker.sync_soon();
        self.record(
            "program_added",
            serde_json::json!({ "program": id, "name": name, "schedule": profile.name, "change": change }),
        )
        .await;
        tracing::info!(program = id, %name, schedule = %profile.name, "added run");
        self.schedules().await
    }

    /// Replace a run: its days, start times and run times, and its name if
    /// given. The app keeps it at once; the controller gets it in the
    /// background if a slot holds it.
    pub(crate) async fn set_program(
        &self,
        reference: &str,
        body: ProgramBody,
    ) -> Result<Schedule, Error> {
        let fixed = self.programmable().await?;
        self.imported().await?;
        let (name, change) = body.split();
        let name = name
            .map(|n| profiles::program_name(&n))
            .transpose()
            .map_err(Error::Invalid)?;
        schedule::plan(&change, &fixed.wired).map_err(Error::Invalid)?;
        let program = {
            let _one = self.writing.lock().await;
            let program = self.program(reference).await?;
            if let (Some(name), Some(schedule)) = (&name, program.schedule)
                && self.db.name_taken(schedule, name, Some(program.id)).await?
            {
                return Err(Error::Invalid(format!(
                    "this schedule has a run named {name} already"
                )));
            }
            if program.enabled {
                let mut all = self.db.programs().await?;
                for p in all.iter_mut().filter(|p| p.id == program.id) {
                    p.change = Some(change.clone());
                }
                self.check_room(&all).await?;
            }
            self.db
                .update_program(program.id, name.as_deref(), &change)
                .await?;
            program
        };
        self.worker.sync_soon();
        self.record(
            "program_set",
            serde_json::json!({ "program": program.id, "name": name, "change": change }),
        )
        .await;
        tracing::info!(
            program = program.id,
            frequency = ?change.frequency,
            weekdays = ?change.weekdays,
            starts = ?change.starts,
            "set run"
        );
        self.schedules().await
    }

    /// Delete a run from its schedule.
    pub(crate) async fn delete_program(&self, reference: &str) -> Result<Schedule, Error> {
        self.programmable().await?;
        self.imported().await?;
        let program = {
            let _one = self.writing.lock().await;
            let program = self.program(reference).await?;
            self.db.delete_program(program.id).await?;
            program
        };
        self.worker.sync_soon();
        self.record(
            "program_deleted",
            serde_json::json!({ "program": program.id, "name": program.name, "change": program.change }),
        )
        .await;
        tracing::info!(program = program.id, name = %program.name, "deleted run");
        self.schedules().await
    }

    /// Refuse a schedule in which more programs water at once than the
    /// controller holds: one of them would miss its starts.
    async fn check_room(&self, programs: &[db::Stored]) -> Result<(), Error> {
        let pages = self.db.observed().await?.pages;
        let entries = worker::entries(programs, pages.as_ref());
        match planner::clash(&entries, self.local_minute().await?) {
            Some(clash) => Err(Error::Invalid(clash.message())),
            None => Ok(()),
        }
    }

    /// Today on the controller's clock, as the worker last read it.
    async fn local_date(&self) -> restrictions::Date {
        let minute = self.local_minute().await.unwrap_or(0);
        let (year, month, day) = planner::civil(minute.div_euclid(24 * 60));
        restrictions::Date {
            year: year as u16,
            month: month as u8,
            day: day as u8,
        }
    }

    /// Now on the controller's clock, in minutes since 1970, as the worker
    /// last read it; UTC until it has.
    async fn local_minute(&self) -> Result<i64, Error> {
        let offset = self.db.clock().await?.map_or(0, |(offset, _)| offset);
        Ok((now() as i64 + offset).div_euclid(60))
    }

    /// A schedule by its number or its name.
    async fn profile(&self, reference: &str) -> Result<db::ProfileSet, Error> {
        let reference = reference.trim();
        self.db
            .profile(reference.parse().ok(), reference)
            .await?
            .ok_or_else(|| Error::UnknownProfile(reference.to_string()))
    }

    /// Add a schedule: empty, or a copy of every run in `copy_of`. It is not
    /// in use until it is put in use.
    pub(crate) async fn create_schedule(
        &self,
        name: &str,
        copy_of: Option<&str>,
    ) -> Result<Schedule, Error> {
        let name = profiles::name(name).map_err(Error::Invalid)?;
        self.programmable().await?;
        self.imported().await?;
        {
            let _one = self.writing.lock().await;
            if self.db.profile_name_taken(&name, None).await? {
                return Err(Error::Invalid(format!(
                    "there is a schedule named {name} already"
                )));
            }
            let all = self.db.profiles().await?;
            if all.len() >= profiles::MAX_PROFILES {
                return Err(Error::Invalid(format!(
                    "there are already {} schedules: delete one first",
                    profiles::MAX_PROFILES
                )));
            }
            let from = match copy_of {
                Some(reference) => Some(self.profile(reference).await?),
                None => None,
            };
            let runs =
                self.db.programs().await?.len() + from.as_ref().map_or(0, |f| f.programs.len());
            if runs > profiles::MAX_PROGRAMS {
                return Err(Error::Invalid(format!(
                    "a copy would make more than {} runs: delete some first",
                    profiles::MAX_PROGRAMS
                )));
            }
            self.db.create_profile(&name, from.map(|f| f.id)).await?;
        }
        tracing::info!(schedule = %name, ?copy_of, "added schedule");
        self.schedules().await
    }

    /// Rename a schedule, or set the water restriction rule it is for
    /// (`Some(None)` clears it). A rule another schedule had moves to this
    /// one.
    pub(crate) async fn update_schedule(
        &self,
        reference: &str,
        name: Option<&str>,
        rule: Option<Option<&str>>,
    ) -> Result<Schedule, Error> {
        let name = name
            .map(profiles::name)
            .transpose()
            .map_err(Error::Invalid)?;
        if let Some(Some(rule)) = rule
            && !restrictions::RULES.iter().any(|(key, _)| *key == rule)
        {
            let known: Vec<&str> = restrictions::RULES.iter().map(|(key, _)| *key).collect();
            return Err(Error::Invalid(format!(
                "{rule} is not a rule: one of {}",
                known.join(", ")
            )));
        }
        self.programmable().await?;
        let profile = {
            let _one = self.writing.lock().await;
            let profile = self.profile(reference).await?;
            if let Some(name) = &name {
                if self.db.profile_name_taken(name, Some(profile.id)).await? {
                    return Err(Error::Invalid(format!(
                        "there is a schedule named {name} already"
                    )));
                }
                self.db.rename_profile(profile.id, name).await?;
            }
            if let Some(rule) = rule {
                self.db.set_rule(profile.id, rule).await?;
            }
            profile
        };
        tracing::info!(schedule = %profile.name, ?name, ?rule, "changed schedule");
        self.schedules().await
    }

    /// Put a schedule in use: its runs water and every other schedule's do
    /// not. The controller gets the change in the background.
    pub(crate) async fn use_schedule(&self, reference: &str) -> Result<Schedule, Error> {
        self.programmable().await?;
        self.imported().await?;
        let profile = {
            let _one = self.writing.lock().await;
            let profile = self.profile(reference).await?;
            let mut all = self.db.programs().await?;
            for p in &mut all {
                p.enabled = p.schedule == Some(profile.id);
            }
            self.check_room(&all).await.map_err(|e| {
                Error::Invalid(format!("{} cannot be put in use: {e}", profile.name))
            })?;
            self.db.use_profile(profile.id).await?;
            profile
        };
        self.worker.sync_soon();
        self.record(
            "profile_applied",
            serde_json::json!({ "profile": profile.name, "programs": profile.programs }),
        )
        .await;
        tracing::info!(schedule = %profile.name, "put schedule in use");
        self.schedules().await
    }

    /// Delete a schedule and its runs. The one in use cannot be deleted.
    pub(crate) async fn delete_schedule(&self, reference: &str) -> Result<Schedule, Error> {
        self.programmable().await?;
        self.imported().await?;
        let profile = {
            let _one = self.writing.lock().await;
            let profile = self.profile(reference).await?;
            if self.db.in_use().await? == Some(profile.id) {
                return Err(Error::Invalid(format!(
                    "{} is in use: put another schedule in use first",
                    profile.name
                )));
            }
            self.db.delete_profile(profile.id).await?;
            profile
        };
        self.worker.sync_soon();
        tracing::info!(schedule = %profile.name, "deleted schedule");
        self.schedules().await
    }

    /// Take back the programs someone changed at the controller, which the
    /// app's replaced: each becomes the version of the program its slot held
    /// then, and goes back to the controller.
    pub(crate) async fn keep_drift(&self) -> Result<Schedule, Error> {
        let fixed = self.programmable().await?;
        {
            let _one = self.writing.lock().await;
            let drift = self.db.open_drift().await?.ok_or_else(|| {
                Error::Invalid("no change made at the controller is waiting".into())
            })?;
            let held = self.db.held().await?;
            for (letter, change) in drift.programs {
                let index = schedule::program_index(&letter)
                    .ok_or_else(|| Error::UnknownProgram(letter.clone()))?;
                schedule::plan(&change, &fixed.wired)
                    .map_err(|e| Error::Invalid(format!("slot {letter}: {e}")))?;
                let id = drift.held.get(&letter).copied().or(held[index]);
                match id {
                    Some(id) if self.db.find_program(Some(id), "").await?.is_some() => {
                        self.db.update_program(id, None, &change).await?;
                    }
                    // The slot held nothing: what is there now is a new
                    // program.
                    _ => {
                        self.db.set_programs(&[(index, change)]).await?;
                    }
                }
            }
            self.db.resolve_drift().await?;
        }
        self.worker.sync_soon();
        tracing::info!("kept the programs changed at the controller");
        self.schedules().await
    }

    /// Keep the app's programs, and stop showing the ones changed at the
    /// controller.
    pub(crate) async fn dismiss_drift(&self) -> Result<Schedule, Error> {
        self.db.resolve_drift().await?;
        self.schedules().await
    }

    async fn schedule_view(&self, fixed: &Fixed) -> Result<Schedule, Error> {
        let seen = self.db.observed().await?;
        let sync = self.db.sync().await?;
        let desired = self.db.desired().await?;
        let library = self.db.programs().await?;
        let programs = self.views(&fixed.wired, &library, seen.pages.as_ref(), |p| {
            p.slot
                .is_some_and(|s| desired.slots[s].revision > sync.synced_revision)
        });
        let entries = worker::entries(&library, seen.pages.as_ref());
        let clash = planner::clash(&entries, self.local_minute().await?).map(|c| c.message());
        let drift = match self.db.open_drift().await? {
            Some(d) => {
                let zones = self.config().zone_names();
                let shown = d
                    .programs
                    .iter()
                    .filter_map(|(letter, change)| {
                        let slot = schedule::program_index(letter)?;
                        let plan = schedule::plan(change, &fixed.wired).ok()?;
                        let adjust = seen
                            .pages
                            .as_ref()
                            .map_or(100, |pages| schedule::seasonal_adjust(pages, slot));
                        let mut view = schedule::view_plan(
                            &plan,
                            &fixed.wired,
                            |z| zone_name(&zones, z),
                            adjust,
                        );
                        view.slot = Some(SLOTS[slot]);
                        if let Some(p) = d
                            .held
                            .get(letter)
                            .and_then(|id| library.iter().find(|p| p.id == *id))
                        {
                            view.id = p.id;
                            view.name = p.name.clone();
                        } else {
                            view.name = format!("Program {letter}");
                        }
                        Some(view)
                    })
                    .collect();
                Some(DriftView {
                    at: d.at,
                    programs: shown,
                })
            }
            None => None,
        };
        let state = if sync.synced_revision >= sync.revision {
            "synced"
        } else if sync.error.is_some()
            && sync
                .attempted_at
                .zip(sync.pending_since)
                .is_some_and(|(tried, since)| tried >= since)
        {
            "failing"
        } else {
            "pending"
        };
        let in_use = self.db.in_use().await?;
        let schedules = self
            .db
            .profiles()
            .await?
            .into_iter()
            .map(|p| ScheduleView {
                id: p.id,
                in_use: in_use == Some(p.id),
                rule_label: p.rule.as_deref().map(restrictions::rule_label),
                rule: p.rule,
                runs: programs
                    .iter()
                    .filter(|r| r.schedule == Some(p.id))
                    .cloned()
                    .collect(),
                name: p.name,
            })
            .collect();
        Ok(Schedule {
            schedules,
            in_use,
            rules: restrictions::RULES
                .iter()
                .map(|&(rule, label)| RuleView { rule, label })
                .collect(),
            read_at: seen.pages_at.unwrap_or(0),
            sync: SyncView {
                state,
                pending_since: sync.pending_since,
                synced_at: sync.synced_at,
                error: sync.error,
                attempted_at: sync.attempted_at,
            },
            drift,
            clash,
        })
    }

    /// The library as programs to show: run times by zone name, at the
    /// seasonal adjust of the slot that holds each, or the highest any slot
    /// has for one no slot holds.
    fn views(
        &self,
        wired: &[u16],
        library: &[db::Stored],
        pages: Option<&Pages>,
        pending: impl Fn(&db::Stored) -> bool,
    ) -> Vec<Program> {
        let zones = self.config().zone_names();
        let highest = pages.map_or(100, |pages| {
            (0..planner::SLOTS)
                .map(|slot| schedule::seasonal_adjust(pages, slot))
                .max()
                .unwrap_or(100)
        });
        library
            .iter()
            .filter_map(|p| {
                let change = p.change.as_ref()?;
                let plan = match schedule::plan(change, wired) {
                    Ok(plan) => plan,
                    Err(e) => {
                        tracing::warn!(program = p.id, error = %e, "a program no longer fits the controller");
                        return None;
                    }
                };
                let adjust = match (p.slot, pages) {
                    (Some(slot), Some(pages)) => schedule::seasonal_adjust(pages, slot),
                    _ => highest,
                };
                let mut view = schedule::view_plan(&plan, wired, |z| zone_name(&zones, z), adjust);
                view.id = p.id;
                view.name = p.name.clone();
                view.enabled = p.enabled;
                view.slot = p.slot.map(|s| SLOTS[s]);
                view.schedule = p.schedule;
                view.pending = pending(p);
                Some(view)
            })
            .collect()
    }

    /// Note what happened; a note that cannot be written is not worth
    /// failing the change for.
    async fn record(&self, kind: &str, detail: serde_json::Value) {
        if let Err(e) = self.db.event(kind, &detail).await {
            tracing::warn!(error = %e, kind, "could not record what happened");
        }
    }
}

const SLOTS: [&str; planner::SLOTS] = ["A", "B", "C"];

/// A zone's name, or "Zone 4" when it has none.
fn zone_name(names: &BTreeMap<u16, String>, zone: u16) -> String {
    names
        .get(&zone)
        .cloned()
        .unwrap_or_else(|| format!("Zone {zone}"))
}

/// A controller that answered: what it is and what is wired to it.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Reached {
    /// "ESP-TM2".
    pub(crate) model: String,
    pub(crate) model_id: String,
    pub(crate) protocol: String,
    pub(crate) zones: Vec<u16>,
}

async fn reach(controller: &Controller) -> Result<Reached, Error> {
    let (model_id, protocol) =
        sip::model_and_version(&controller.send(Command::ModelAndVersion).await?)?;
    let zones = sip::zones(&controller.send(Command::AvailableStations).await?)?;
    Ok(Reached {
        model: sip::model_name(&model_id).to_string(),
        model_id,
        protocol,
        zones,
    })
}

pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
