//! The app's store: a SQLite database, `rainbird.db` in the data directory.
//! It holds the program library and which program each of the controller's
//! three slots should hold, the rain sensor setting, what the controller was
//! last seen doing, how far it has caught up, and what the app keeps that the
//! controller cannot (names, saved schedules, the water restrictions). Pages and agents read and change it at once; the worker
//! (worker.rs) makes the controller match it.
//!
//! The schema is in `migrations/`. A change that the controller should get
//! takes the next revision (`sync.revision`); the worker records the revision
//! it last wrote (`sync.synced_revision`), so what is still to send is
//! everything newer.
//!
//! The database holds the controller's PIN, so the file is readable by its
//! owner only. SQLite gives its `-wal` and `-shm` files the same mode.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use anyhow::Context;
use serde_json::Value;
use sqlx::sqlite::{
    SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteRow, SqliteSynchronous,
};
use sqlx::{Row, SqlitePool};

use crate::planner;
use crate::profiles::{self, Profile};
use crate::restrictions::Applied;
use crate::schedule::{self, Pages, ProgramChange};
use crate::settings::{Saved, Scheme, Source};

pub(crate) const FILE: &str = "rainbird.db";
const LETTERS: [&str; schedule::PROGRAMS] = ["A", "B", "C"];

pub(crate) type Result<T> = std::result::Result<T, sqlx::Error>;

#[derive(Clone)]
pub(crate) struct Db {
    pool: SqlitePool,
}

/// A program slot on the controller and the program the app wants in it.
#[derive(Clone, Debug)]
pub(crate) struct Slot {
    /// 0 to 2: A to C.
    pub(crate) index: usize,
    /// None until the program is read from the controller the first time.
    pub(crate) change: Option<ProgramChange>,
    /// The revision of its last change.
    pub(crate) revision: i64,
}

/// What the controller should hold.
#[derive(Clone, Debug)]
pub(crate) struct Desired {
    pub(crate) revision: i64,
    pub(crate) slots: Vec<Slot>,
    /// Obey the rain sensor, bypass it, or leave it be.
    pub(crate) rain_sensor: Option<bool>,
    pub(crate) rain_sensor_revision: i64,
}

impl Desired {
    /// Every program has been read from the controller once.
    pub(crate) fn imported(&self) -> bool {
        self.slots.iter().all(|s| s.change.is_some())
    }
}

/// How far the controller has caught up.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sync {
    pub(crate) revision: i64,
    pub(crate) synced_revision: i64,
    pub(crate) pending_since: Option<u64>,
    pub(crate) synced_at: Option<u64>,
    pub(crate) attempted_at: Option<u64>,
    pub(crate) error: Option<String>,
}

/// The controller as last read.
#[derive(Clone, Debug, Default)]
pub(crate) struct Observed {
    pub(crate) model_id: Option<String>,
    pub(crate) protocol: Option<String>,
    pub(crate) wired: Option<Vec<u16>>,
    pub(crate) running: Vec<u16>,
    pub(crate) rain_sensor_active: Option<bool>,
    pub(crate) rain_sensor_enabled: Option<bool>,
    pub(crate) rain_delay_days: Option<u16>,
    pub(crate) read_at: Option<u64>,
    pub(crate) pages: Option<Pages>,
    pub(crate) pages_at: Option<u64>,
}

/// One reading of the water utility's stage.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Check {
    pub(crate) checked_at: u64,
    pub(crate) stage: Option<u8>,
    pub(crate) since: Option<String>,
    pub(crate) upcoming: Option<(u8, String)>,
    pub(crate) profile: Option<String>,
    pub(crate) problem: Option<String>,
}

/// Programs someone changed at the controller, which the app's then
/// replaced.
#[derive(Clone, Debug)]
pub(crate) struct Drift {
    pub(crate) at: u64,
    /// The controller's version of each program that differed, by letter.
    pub(crate) programs: BTreeMap<String, ProgramChange>,
    /// The program each of those slots held then, by letter.
    pub(crate) held: BTreeMap<String, i64>,
}

/// A program in the library.
#[derive(Clone, Debug)]
pub(crate) struct Stored {
    pub(crate) id: i64,
    pub(crate) name: String,
    /// None until the program is read from the controller the first time.
    pub(crate) change: Option<ProgramChange>,
    /// In the schedule in use: it waters.
    pub(crate) enabled: bool,
    /// The slot that holds it now, 0 to 2.
    pub(crate) slot: Option<usize>,
    /// The schedule it belongs to; none only until `own_programs` runs.
    pub(crate) schedule: Option<i64>,
}

/// A schedule: a named set of programs, each its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProfileSet {
    pub(crate) id: i64,
    pub(crate) name: String,
    /// The water restriction rule it is for (restrictions.rs `RULES`).
    pub(crate) rule: Option<String>,
    pub(crate) saved_at: u64,
    /// Program ids, lowest first.
    pub(crate) programs: Vec<i64>,
}

impl Db {
    /// The database in `data_dir`, made and brought up to date if need be.
    pub(crate) async fn open(data_dir: &Path) -> anyhow::Result<Self> {
        let path = data_dir.join(FILE);
        owner_only(&path).with_context(|| format!("cannot make {} private", path.display()))?;
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await
            .with_context(|| format!("cannot open the database {}", path.display()))?;
        sqlx::migrate!()
            .run(&pool)
            .await
            .context("cannot bring the database up to date")?;
        Ok(Self { pool })
    }

    /// A database in memory, for tests.
    #[cfg(test)]
    pub(crate) async fn memory() -> Self {
        use std::str::FromStr;
        let options = SqliteConnectOptions::from_str("sqlite::memory:")
            .expect("valid")
            .foreign_keys(true);
        // Each connection to :memory: is a database of its own: keep one.
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(options)
            .await
            .expect("an in-memory database");
        sqlx::migrate!().run(&pool).await.expect("migrations");
        Self { pool }
    }

    /// Copy in the files the app kept before the database, each once:
    /// `settings.json`, `profiles.json` and `restrictions.json`. They are
    /// left where they are, untouched, and not read again. A file that does
    /// not read stops the api, rather than starting without what it holds.
    pub(crate) async fn import_files(&self, data_dir: &Path) -> anyhow::Result<()> {
        let file = "settings.json";
        if !self.was_imported(file).await?
            && let Some(saved) = Saved::read_file(&data_dir.join(file))?
        {
            self.save_settings(&saved).await?;
            for (letter, name) in &saved.program_names {
                // A name another program has already stays where it is.
                sqlx::query(
                    "UPDATE OR IGNORE programs SET name = ?
                     WHERE id = (SELECT program_id FROM slots WHERE slot = ?)",
                )
                .bind(name)
                .bind(letter.to_string())
                .execute(&self.pool)
                .await?;
            }
            self.mark_imported(file).await?;
            tracing::info!(file, "copied the settings into the database");
        }
        let file = "profiles.json";
        let path = data_dir.join(file);
        if !self.was_imported(file).await? && path.exists() {
            let raw = std::fs::read_to_string(&path)
                .with_context(|| format!("cannot read the profiles in {}", path.display()))?;
            let saved: profiles::File = serde_json::from_str(&raw)
                .with_context(|| format!("{} is not a profiles file", path.display()))?;
            for profile in &saved.profiles {
                self.put_old_profile(profile).await?;
            }
            self.mark_imported(file).await?;
            tracing::info!(
                file,
                profiles = saved.profiles.len(),
                "copied the profiles into the database"
            );
        }
        let file = "restrictions.json";
        let path = data_dir.join(file);
        if !self.was_imported(file).await? && path.exists() {
            let raw = std::fs::read_to_string(&path)
                .with_context(|| format!("cannot read {}", path.display()))?;
            let applied: Applied = serde_json::from_str(&raw)
                .with_context(|| format!("{} is not the restrictions' state", path.display()))?;
            self.set_applied(&applied).await?;
            self.mark_imported(file).await?;
            tracing::info!(file, profile = %applied.profile, "copied the restrictions' state into the database");
        }
        Ok(())
    }

    async fn was_imported(&self, file: &str) -> Result<bool> {
        Ok(sqlx::query("SELECT 1 FROM imported WHERE file = ?")
            .bind(file)
            .fetch_optional(&self.pool)
            .await?
            .is_some())
    }

    async fn mark_imported(&self, file: &str) -> Result<()> {
        sqlx::query("INSERT OR REPLACE INTO imported (file, at) VALUES (?, ?)")
            .bind(file)
            .bind(now())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // Settings.

    pub(crate) async fn settings(&self) -> Result<Saved> {
        let row = sqlx::query(
            "SELECT host, pin, scheme, restrictions, time_zone FROM settings WHERE id = 1",
        )
        .fetch_one(&self.pool)
        .await?;
        let scheme: Option<String> = row.try_get("scheme")?;
        let restrictions: Option<String> = row.try_get("restrictions")?;
        let zone_names = sqlx::query("SELECT zone, name FROM zone_names ORDER BY zone")
            .fetch_all(&self.pool)
            .await?
            .iter()
            .map(|r| Ok((r.try_get::<i64, _>("zone")? as u16, r.try_get("name")?)))
            .collect::<Result<BTreeMap<u16, String>>>()?;
        Ok(Saved {
            host: row.try_get("host")?,
            pin: row.try_get("pin")?,
            scheme: scheme.as_deref().and_then(Scheme::parse),
            zone_names,
            program_names: BTreeMap::new(),
            restrictions: restrictions.as_deref().and_then(Source::parse),
            time_zone: row.try_get("time_zone")?,
        })
    }

    /// Keep the settings whole: the connection, the zone names, the utility.
    pub(crate) async fn save_settings(&self, saved: &Saved) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "UPDATE settings SET host = ?, pin = ?, scheme = ?, restrictions = ?, time_zone = ? \
             WHERE id = 1",
        )
        .bind(&saved.host)
        .bind(&saved.pin)
        .bind(saved.scheme.map(Scheme::as_str))
        .bind(saved.restrictions.map(Source::id))
        .bind(&saved.time_zone)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM zone_names")
            .execute(&mut *tx)
            .await?;
        for (zone, name) in &saved.zone_names {
            sqlx::query("INSERT INTO zone_names (zone, name) VALUES (?, ?)")
                .bind(i64::from(*zone))
                .bind(name)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await
    }

    // What the controller should hold.

    pub(crate) async fn desired(&self) -> Result<Desired> {
        let mut tx = self.pool.begin().await?;
        let revision: i64 = sqlx::query("SELECT revision FROM sync WHERE id = 1")
            .fetch_one(&mut *tx)
            .await?
            .try_get("revision")?;
        let slots = sqlx::query(
            "SELECT s.slot, s.revision AS slot_revision, p.change, p.revision
             FROM slots s LEFT JOIN programs p ON p.id = s.program_id ORDER BY s.slot",
        )
        .fetch_all(&mut *tx)
        .await?
        .iter()
        .enumerate()
        .map(|(index, r)| {
            let change: Option<String> = r.try_get("change")?;
            let program_revision: Option<i64> = r.try_get("revision")?;
            Ok(Slot {
                index,
                change: match change {
                    Some(json) => Some(decode(&json)?),
                    // An empty slot holds nothing: the program is idle.
                    None if program_revision.is_none() => Some(ProgramChange::default()),
                    None => None,
                },
                revision: r
                    .try_get::<i64, _>("slot_revision")?
                    .max(program_revision.unwrap_or(0)),
            })
        })
        .collect::<Result<Vec<Slot>>>()?;
        let row =
            sqlx::query("SELECT rain_sensor, rain_sensor_revision FROM settings WHERE id = 1")
                .fetch_one(&mut *tx)
                .await?;
        tx.commit().await?;
        Ok(Desired {
            revision,
            slots,
            rain_sensor: row
                .try_get::<Option<i64>, _>("rain_sensor")?
                .map(|v| v == 1),
            rain_sensor_revision: row.try_get("rain_sensor_revision")?,
        })
    }

    /// Replace programs, by slot index, as one change for the controller.
    /// Answers the revision it took.
    pub(crate) async fn set_programs(&self, programs: &[(usize, ProgramChange)]) -> Result<i64> {
        let at = now();
        let mut tx = self.pool.begin().await?;
        // A write first, so the transaction holds the write lock from here.
        let revision = next_revision(&mut tx, at).await?;
        for (index, change) in programs {
            let letter = LETTERS[*index];
            let json = encode(change);
            let updated = sqlx::query(
                "UPDATE programs SET change = ?, revision = ?, updated_at = ?
                 WHERE id = (SELECT program_id FROM slots WHERE slot = ?)",
            )
            .bind(&json)
            .bind(revision)
            .bind(at)
            .bind(letter)
            .execute(&mut *tx)
            .await?;
            if updated.rows_affected() == 0 {
                let schedule: Option<i64> =
                    sqlx::query_scalar("SELECT profile_id FROM in_use WHERE id = 1")
                        .fetch_one(&mut *tx)
                        .await?;
                let name = unique_name(&mut tx, schedule, &format!("Program {letter}")).await?;
                let id: i64 = sqlx::query(
                    "INSERT INTO programs (name, change, revision, profile_id, updated_at, created_at)
                     VALUES (?, ?, ?, ?, ?, ?) RETURNING id",
                )
                .bind(name)
                .bind(&json)
                .bind(revision)
                .bind(schedule)
                .bind(at)
                .bind(at)
                .fetch_one(&mut *tx)
                .await?
                .try_get("id")?;
                sqlx::query("UPDATE slots SET program_id = ?, revision = ? WHERE slot = ?")
                    .bind(id)
                    .bind(revision)
                    .bind(letter)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        tx.commit().await?;
        Ok(revision)
    }

    /// A program read from the controller the first time: what the app
    /// starts from. Not a change to send, so it takes no revision.
    pub(crate) async fn import_program(&self, index: usize, change: &ProgramChange) -> Result<()> {
        sqlx::query(
            "UPDATE programs SET change = ?, updated_at = ?
             WHERE id = (SELECT program_id FROM slots WHERE slot = ?) AND change IS NULL",
        )
        .bind(encode(change))
        .bind(now())
        .bind(LETTERS[index])
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    // The program library.

    pub(crate) async fn programs(&self) -> Result<Vec<Stored>> {
        sqlx::query(
            "SELECT p.id, p.name, p.change, p.enabled, p.profile_id, s.slot
             FROM programs p LEFT JOIN slots s ON s.program_id = p.id ORDER BY p.id",
        )
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(stored)
        .collect()
    }

    /// A program by number, or by name whatever its case. Two schedules can
    /// each have a run of the same name: the one in use wins.
    pub(crate) async fn find_program(&self, id: Option<i64>, name: &str) -> Result<Option<Stored>> {
        sqlx::query(
            "SELECT p.id, p.name, p.change, p.enabled, p.profile_id, s.slot
             FROM programs p LEFT JOIN slots s ON s.program_id = p.id
             WHERE p.id = ? OR p.name = ? COLLATE NOCASE
             ORDER BY p.id = ? DESC, p.enabled DESC, p.id LIMIT 1",
        )
        .bind(id)
        .bind(name.trim())
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .as_ref()
        .map(stored)
        .transpose()
    }

    /// Whether another program in the schedule has this name.
    pub(crate) async fn name_taken(
        &self,
        schedule: i64,
        name: &str,
        other_than: Option<i64>,
    ) -> Result<bool> {
        Ok(sqlx::query(
            "SELECT 1 FROM programs
             WHERE profile_id = ? AND name = ? COLLATE NOCASE AND id IS NOT ?",
        )
        .bind(schedule)
        .bind(name.trim())
        .bind(other_than)
        .fetch_optional(&self.pool)
        .await?
        .is_some())
    }

    /// A new program in a schedule. It waters if that schedule is in use,
    /// and goes to the controller when the planner loads it.
    pub(crate) async fn create_program(
        &self,
        schedule: i64,
        name: &str,
        change: &ProgramChange,
    ) -> Result<i64> {
        let at = now();
        sqlx::query(
            "INSERT INTO programs (name, change, enabled, profile_id, updated_at, created_at)
             VALUES (?, ?, coalesce((SELECT profile_id = ? FROM in_use WHERE id = 1), 0), ?, ?, ?)
             RETURNING id",
        )
        .bind(name.trim())
        .bind(encode(change))
        .bind(schedule)
        .bind(schedule)
        .bind(at)
        .bind(at)
        .fetch_one(&self.pool)
        .await?
        .try_get("id")
    }

    /// Replace a program, and rename it if `name` is given. A program a slot
    /// holds takes the next revision, for the controller to get.
    pub(crate) async fn update_program(
        &self,
        id: i64,
        name: Option<&str>,
        change: &ProgramChange,
    ) -> Result<()> {
        let at = now();
        let mut tx = self.pool.begin().await?;
        let held = sqlx::query("SELECT 1 FROM slots WHERE program_id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .is_some();
        let revision = if held {
            Some(next_revision(&mut tx, at).await?)
        } else {
            None
        };
        sqlx::query(
            "UPDATE programs SET name = COALESCE(?, name), change = ?,
                 revision = COALESCE(?, revision), updated_at = ?
             WHERE id = ?",
        )
        .bind(name.map(str::trim))
        .bind(encode(change))
        .bind(revision)
        .bind(at)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await
    }

    /// Delete a program. Its slot empties, which the controller gets.
    pub(crate) async fn delete_program(&self, id: i64) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        remove_program(&mut tx, id, now()).await?;
        tx.commit().await
    }

    /// The program each slot holds, A to C.
    pub(crate) async fn held(&self) -> Result<[Option<i64>; planner::SLOTS]> {
        let mut held = [None; planner::SLOTS];
        for r in sqlx::query("SELECT slot, program_id FROM slots")
            .fetch_all(&self.pool)
            .await?
        {
            let slot: String = r.try_get("slot")?;
            if let Some(index) = schedule::program_index(&slot) {
                held[index] = r.try_get("program_id")?;
            }
        }
        Ok(held)
    }

    /// Load programs into slots, as the planner wants them. Answers the
    /// revision it took, if anything changed.
    pub(crate) async fn load(&self, slots: [Option<i64>; planner::SLOTS]) -> Result<Option<i64>> {
        let at = now();
        let mut tx = self.pool.begin().await?;
        let mut revision = None;
        for (index, program) in slots.iter().enumerate() {
            let letter = LETTERS[index];
            let now_held: Option<i64> =
                sqlx::query_scalar("SELECT program_id FROM slots WHERE slot = ?")
                    .bind(letter)
                    .fetch_one(&mut *tx)
                    .await?;
            if now_held == *program {
                continue;
            }
            let r = match revision {
                Some(r) => r,
                None => next_revision(&mut tx, at).await?,
            };
            revision = Some(r);
            sqlx::query("UPDATE slots SET program_id = ?, revision = ? WHERE slot = ?")
                .bind(program)
                .bind(r)
                .bind(letter)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(revision)
    }

    /// Profiles from before the library held programs by slot letter. Each
    /// becomes a set: a program it held that the library has already (the
    /// same days, starts and run times) is that one; any other is added,
    /// out of the schedule, named after the profile and the slot's program.
    /// Waits until the programs have been read from the controller, so the
    /// ones it holds are matched, not copied.
    pub(crate) async fn upgrade_profiles(&self) -> Result<()> {
        if !self.desired().await?.imported() {
            return Ok(());
        }
        let old = sqlx::query("SELECT id, name, programs FROM profiles WHERE programs != '{}'")
            .fetch_all(&self.pool)
            .await?;
        if old.is_empty() {
            return Ok(());
        }
        let any_zone: Vec<u16> = (1..=schedule::ZONES as u16).collect();
        let at = now();
        let mut tx = self.pool.begin().await?;
        for r in &old {
            let profile_id: i64 = r.try_get("id")?;
            let profile_name: String = r.try_get("name")?;
            let programs: BTreeMap<String, ProgramChange> =
                decode(&r.try_get::<String, _>("programs")?)?;
            for (letter, change) in programs {
                if planner::idle(&change) {
                    continue;
                }
                let library = sqlx::query(
                    "SELECT id, change FROM programs WHERE change IS NOT NULL ORDER BY id",
                )
                .fetch_all(&mut *tx)
                .await?;
                let mut found = None;
                for row in &library {
                    let theirs: ProgramChange = decode(&row.try_get::<String, _>("change")?)?;
                    if schedule::same(&theirs, &change, &any_zone) {
                        found = Some(row.try_get::<i64, _>("id")?);
                        break;
                    }
                }
                let id = match found {
                    Some(id) => id,
                    None => {
                        let slot_name: Option<String> = sqlx::query_scalar(
                            "SELECT p.name FROM slots s JOIN programs p ON p.id = s.program_id
                             WHERE s.slot = ?",
                        )
                        .bind(&letter)
                        .fetch_optional(&mut *tx)
                        .await?
                        .flatten();
                        let base = format!(
                            "{profile_name} {}",
                            slot_name.unwrap_or_else(|| format!("Program {letter}"))
                        );
                        let name = unique_name(&mut tx, None, &base).await?;
                        sqlx::query_scalar(
                            "INSERT INTO programs (name, change, enabled, updated_at, created_at)
                             VALUES (?, ?, 0, ?, ?) RETURNING id",
                        )
                        .bind(name)
                        .bind(encode(&change))
                        .bind(at)
                        .bind(at)
                        .fetch_one(&mut *tx)
                        .await?
                    }
                };
                sqlx::query(
                    "INSERT OR IGNORE INTO profile_programs (profile_id, program_id) VALUES (?, ?)",
                )
                .bind(profile_id)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            }
            sqlx::query("UPDATE profiles SET programs = '{}' WHERE id = ?")
                .bind(profile_id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        tracing::info!(
            profiles = old.len(),
            "turned the saved schedules into sets of programs"
        );
        Ok(())
    }

    // The controller's clock.

    /// The controller's clock as seconds ahead of UTC, and when it was read.
    pub(crate) async fn clock(&self) -> Result<Option<(i64, u64)>> {
        let r = sqlx::query("SELECT clock_offset, clock_at FROM controller WHERE id = 1")
            .fetch_one(&self.pool)
            .await?;
        let offset: Option<i64> = r.try_get("clock_offset")?;
        Ok(offset.zip(time(&r, "clock_at")?))
    }

    pub(crate) async fn set_clock(&self, offset: i64) -> Result<()> {
        sqlx::query("UPDATE controller SET clock_offset = ?, clock_at = ? WHERE id = 1")
            .bind(offset)
            .bind(now())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Obey the rain sensor, or bypass it. Answers the revision it took.
    pub(crate) async fn set_rain_sensor(&self, obeyed: bool) -> Result<i64> {
        let at = now();
        let mut tx = self.pool.begin().await?;
        let revision = next_revision(&mut tx, at).await?;
        sqlx::query("UPDATE settings SET rain_sensor = ?, rain_sensor_revision = ? WHERE id = 1")
            .bind(i64::from(obeyed))
            .bind(revision)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(revision)
    }

    // How far the controller has caught up.

    pub(crate) async fn sync(&self) -> Result<Sync> {
        let r = sqlx::query(
            "SELECT revision, synced_revision, pending_since, synced_at, attempted_at, error
             FROM sync WHERE id = 1",
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(Sync {
            revision: r.try_get("revision")?,
            synced_revision: r.try_get("synced_revision")?,
            pending_since: time(&r, "pending_since")?,
            synced_at: time(&r, "synced_at")?,
            attempted_at: time(&r, "attempted_at")?,
            error: r.try_get("error")?,
        })
    }

    /// The controller holds `revision` and these pages now. `drift` is what
    /// someone had changed at the controller, which these pages replaced;
    /// `wrote` how many pages were written.
    pub(crate) async fn synced(
        &self,
        revision: i64,
        pages: &Pages,
        wrote: usize,
        drift: &BTreeMap<String, ProgramChange>,
        held: &BTreeMap<String, i64>,
    ) -> Result<()> {
        let at = now();
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "UPDATE sync SET synced_revision = MAX(synced_revision, ?1), synced_at = ?2,
                 attempted_at = ?2, error = NULL,
                 pending_since = CASE WHEN revision <= ?1 THEN NULL ELSE pending_since END
             WHERE id = 1",
        )
        .bind(revision)
        .bind(at)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE controller SET pages = ?, pages_at = ? WHERE id = 1")
            .bind(pages.to_hex())
            .bind(at)
            .execute(&mut *tx)
            .await?;
        if wrote > 0 {
            add_event(
                &mut tx,
                at,
                "synced",
                &serde_json::json!({ "revision": revision, "pages": wrote }),
            )
            .await?;
        }
        if !drift.is_empty() {
            add_event(
                &mut tx,
                at,
                "drift",
                &serde_json::json!({ "programs": drift, "held": held }),
            )
            .await?;
        }
        tx.commit().await
    }

    pub(crate) async fn sync_failed(&self, error: &str) -> Result<()> {
        sqlx::query("UPDATE sync SET attempted_at = ?, error = ? WHERE id = 1")
            .bind(now())
            .bind(error)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // The controller as last read.

    pub(crate) async fn observed(&self) -> Result<Observed> {
        let r = sqlx::query("SELECT * FROM controller WHERE id = 1")
            .fetch_one(&self.pool)
            .await?;
        let zones = |column: &str| -> Result<Option<Vec<u16>>> {
            r.try_get::<Option<String>, _>(column)?
                .map(|json| decode(&json))
                .transpose()
        };
        let pages: Option<String> = r.try_get("pages")?;
        Ok(Observed {
            model_id: r.try_get("model_id")?,
            protocol: r.try_get("protocol")?,
            wired: zones("wired")?,
            running: zones("running")?.unwrap_or_default(),
            rain_sensor_active: flag(&r, "rain_sensor_active")?,
            rain_sensor_enabled: flag(&r, "rain_sensor_enabled")?,
            rain_delay_days: r
                .try_get::<Option<i64>, _>("rain_delay_days")?
                .map(|d| d as u16),
            read_at: time(&r, "read_at")?,
            // Pages that no longer read are as good as none: the next sync
            // reads them again.
            pages: pages.and_then(|hex| Pages::from_hex(&hex).ok()),
            pages_at: time(&r, "pages_at")?,
        })
    }

    /// The model and the wiring, read once per controller.
    pub(crate) async fn set_fixed(
        &self,
        model_id: &str,
        protocol: &str,
        wired: &[u16],
    ) -> Result<()> {
        sqlx::query("UPDATE controller SET model_id = ?, protocol = ?, wired = ? WHERE id = 1")
            .bind(model_id)
            .bind(protocol)
            .bind(encode(&wired))
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// A reading of what the controller is doing.
    pub(crate) async fn set_reading(
        &self,
        running: &[u16],
        rain_sensor_active: bool,
        rain_sensor_enabled: Option<bool>,
        rain_delay_days: u16,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE controller SET running = ?, rain_sensor_active = ?, rain_sensor_enabled = ?,
                 rain_delay_days = ?, read_at = ?
             WHERE id = 1",
        )
        .bind(encode(&running))
        .bind(rain_sensor_active)
        .bind(rain_sensor_enabled)
        .bind(i64::from(rain_delay_days))
        .bind(now())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Another controller: nothing read from the last one holds.
    pub(crate) async fn forget_controller(&self) -> Result<()> {
        sqlx::query("DELETE FROM controller")
            .execute(&self.pool)
            .await?;
        sqlx::query("INSERT INTO controller (id) VALUES (1)")
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // Schedules.

    /// Every schedule, oldest first, each with its programs.
    pub(crate) async fn profiles(&self) -> Result<Vec<ProfileSet>> {
        let rows = sqlx::query("SELECT id, name, saved_at, rule FROM profiles ORDER BY id")
            .fetch_all(&self.pool)
            .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in &rows {
            out.push(self.profile_set(r).await?);
        }
        Ok(out)
    }

    /// A schedule by number, or by name whatever its case.
    pub(crate) async fn profile(&self, id: Option<i64>, name: &str) -> Result<Option<ProfileSet>> {
        match sqlx::query(
            "SELECT id, name, saved_at, rule FROM profiles
             WHERE id = ? OR name = ? ORDER BY id = ? DESC LIMIT 1",
        )
        .bind(id)
        .bind(name.trim())
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        {
            Some(r) => Ok(Some(self.profile_set(&r).await?)),
            None => Ok(None),
        }
    }

    /// The schedule set for a water restriction rule.
    pub(crate) async fn profile_for_rule(&self, rule: &str) -> Result<Option<ProfileSet>> {
        match sqlx::query("SELECT id, name, saved_at, rule FROM profiles WHERE rule = ?")
            .bind(rule)
            .fetch_optional(&self.pool)
            .await?
        {
            Some(r) => Ok(Some(self.profile_set(&r).await?)),
            None => Ok(None),
        }
    }

    async fn profile_set(&self, r: &SqliteRow) -> Result<ProfileSet> {
        let id: i64 = r.try_get("id")?;
        let programs =
            sqlx::query_scalar("SELECT id FROM programs WHERE profile_id = ? ORDER BY id")
                .bind(id)
                .fetch_all(&self.pool)
                .await?;
        Ok(ProfileSet {
            id,
            name: r.try_get("name")?,
            rule: r.try_get("rule")?,
            saved_at: time(r, "saved_at")?.unwrap_or(0),
            programs,
        })
    }

    /// The schedule in use: its programs water.
    pub(crate) async fn in_use(&self) -> Result<Option<i64>> {
        sqlx::query_scalar("SELECT profile_id FROM in_use WHERE id = 1")
            .fetch_one(&self.pool)
            .await
    }

    /// Put a schedule in use: its programs water, every other one does not.
    /// The planner loads and unloads them.
    pub(crate) async fn use_profile(&self, id: i64) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("UPDATE in_use SET profile_id = ? WHERE id = 1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE programs SET enabled = (profile_id IS ?), updated_at = ?")
            .bind(id)
            .bind(now())
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }

    /// Whether another schedule has this name.
    pub(crate) async fn profile_name_taken(
        &self,
        name: &str,
        other_than: Option<i64>,
    ) -> Result<bool> {
        Ok(
            sqlx::query("SELECT 1 FROM profiles WHERE name = ? AND id IS NOT ?")
                .bind(name.trim())
                .bind(other_than)
                .fetch_optional(&self.pool)
                .await?
                .is_some(),
        )
    }

    /// A new schedule, empty, or holding a copy of every program `copy_of`
    /// has. It is not in use.
    pub(crate) async fn create_profile(&self, name: &str, copy_of: Option<i64>) -> Result<i64> {
        let at = now();
        let mut tx = self.pool.begin().await?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO profiles (name, saved_at, programs) VALUES (?, ?, '{}') RETURNING id",
        )
        .bind(name.trim())
        .bind(at)
        .fetch_one(&mut *tx)
        .await?;
        if let Some(from) = copy_of {
            sqlx::query(
                "INSERT INTO programs (name, change, enabled, profile_id, updated_at, created_at)
                 SELECT name, change, 0, ?, ?, ? FROM programs WHERE profile_id = ? ORDER BY id",
            )
            .bind(id)
            .bind(at)
            .bind(at)
            .bind(from)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(id)
    }

    pub(crate) async fn rename_profile(&self, id: i64, name: &str) -> Result<()> {
        sqlx::query("UPDATE profiles SET name = ?, saved_at = ? WHERE id = ?")
            .bind(name.trim())
            .bind(now())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Set the water restriction rule a schedule is for, or clear it. A
    /// schedule that had the rule before loses it: one schedule per rule.
    pub(crate) async fn set_rule(&self, id: i64, rule: Option<&str>) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        if let Some(rule) = rule {
            sqlx::query("UPDATE profiles SET rule = NULL WHERE rule = ? AND id != ?")
                .bind(rule)
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("UPDATE profiles SET rule = ? WHERE id = ?")
            .bind(rule)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }

    /// Delete a schedule and every program in it. Slots that held them
    /// empty, which the controller gets.
    pub(crate) async fn delete_profile(&self, id: i64) -> Result<()> {
        let at = now();
        let mut tx = self.pool.begin().await?;
        let programs: Vec<i64> = sqlx::query_scalar("SELECT id FROM programs WHERE profile_id = ?")
            .bind(id)
            .fetch_all(&mut *tx)
            .await?;
        for program in programs {
            remove_program(&mut tx, program, at).await?;
        }
        sqlx::query("DELETE FROM profiles WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }

    /// Give every program a schedule of its own, once the programs have
    /// been read from the controller. Until migration 0003 a program could
    /// sit in several saved schedules, or in none:
    ///
    /// - The schedule in use is the one whose watering programs are the ones
    ///   watering now (the one last applied for the restrictions if several
    ///   are), or a new "My schedule" when none is.
    /// - A program that waters now belongs to the schedule in use. Any other
    ///   belongs to the first schedule that had it.
    /// - Every other schedule that had it gets a copy, so editing one no
    ///   longer changes the others.
    /// - A program in no schedule that does nothing is deleted; one that
    ///   waters but is out of the schedule goes in a new "Kept runs".
    /// - A name that starts with its schedule's ("Stage 2 Morning" in
    ///   Stage 2) loses that part.
    pub(crate) async fn own_programs(&self) -> Result<()> {
        if !self.desired().await?.imported() {
            return Ok(());
        }
        let in_use = self.in_use().await?;
        let orphans: i64 =
            sqlx::query_scalar("SELECT count(*) FROM programs WHERE profile_id IS NULL")
                .fetch_one(&self.pool)
                .await?;
        let any_profile = !self.profiles().await?.is_empty();
        if orphans == 0 && (in_use.is_some() || !any_profile) {
            return Ok(());
        }
        let library = self.programs().await?;
        let waters = |p: &Stored| p.change.as_ref().is_some_and(|c| !planner::idle(c));
        let at = now();
        let mut tx = self.pool.begin().await?;
        let profiles: Vec<(i64, String)> =
            sqlx::query_as("SELECT id, name FROM profiles ORDER BY id")
                .fetch_all(&mut *tx)
                .await?;
        let members: Vec<(i64, i64)> =
            sqlx::query_as("SELECT profile_id, program_id FROM profile_programs")
                .fetch_all(&mut *tx)
                .await?;
        let owners = |program: i64| -> Vec<i64> {
            let mut o: Vec<i64> = members
                .iter()
                .filter(|(_, p)| *p == program)
                .map(|(profile, _)| *profile)
                .collect();
            o.sort_unstable();
            o
        };
        let name_of = |id: i64| {
            profiles
                .iter()
                .find(|(p, _)| *p == id)
                .map_or(String::new(), |(_, n)| n.clone())
        };

        let mut active = in_use;
        if active.is_none() {
            let watering: BTreeSet<i64> = library
                .iter()
                .filter(|p| p.enabled && waters(p))
                .map(|p| p.id)
                .collect();
            let matching: Vec<i64> = profiles
                .iter()
                .map(|(id, _)| *id)
                .filter(|id| {
                    members
                        .iter()
                        .filter(|(profile, program)| {
                            profile == id && library.iter().any(|p| p.id == *program && waters(p))
                        })
                        .map(|(_, program)| *program)
                        .collect::<BTreeSet<_>>()
                        == watering
                })
                .collect();
            let applied: Option<String> =
                sqlx::query_scalar("SELECT profile FROM restriction_applied WHERE id = 1")
                    .fetch_optional(&mut *tx)
                    .await?;
            active = matching
                .iter()
                .copied()
                .find(|id| {
                    applied
                        .as_deref()
                        .is_some_and(|a| profiles::same(a, &name_of(*id)))
                })
                .or_else(|| matching.first().copied());
        }
        let mut made: Vec<String> = Vec::new();
        let active = match active {
            Some(id) => id,
            None => new_profile(&mut tx, "My schedule", at, &mut made).await?,
        };
        let mut kept: Option<i64> = None;
        for p in library.iter().filter(|p| p.schedule.is_none()) {
            let had = owners(p.id);
            let primary = if had.is_empty() {
                if !waters(p) {
                    remove_program(&mut tx, p.id, at).await?;
                    continue;
                }
                if p.enabled {
                    active
                } else {
                    match kept {
                        Some(id) => id,
                        None => {
                            let id = new_profile(&mut tx, "Kept runs", at, &mut made).await?;
                            kept = Some(id);
                            id
                        }
                    }
                }
            } else if p.enabled && (waters(p) || had.contains(&active)) {
                active
            } else {
                had[0]
            };
            let base = strip_prefix(&p.name, &name_of(primary));
            let name = unique_name(&mut tx, Some(primary), &base).await?;
            sqlx::query("UPDATE programs SET profile_id = ?, name = ? WHERE id = ?")
                .bind(primary)
                .bind(&name)
                .bind(p.id)
                .execute(&mut *tx)
                .await?;
            let Some(change) = &p.change else { continue };
            for other in had.iter().copied().filter(|o| *o != primary) {
                let base = strip_prefix(&base, &name_of(other));
                let name = unique_name(&mut tx, Some(other), &base).await?;
                sqlx::query(
                    "INSERT INTO programs (name, change, enabled, profile_id, updated_at, created_at)
                     VALUES (?, ?, 0, ?, ?, ?)",
                )
                .bind(&name)
                .bind(encode(change))
                .bind(other)
                .bind(at)
                .bind(at)
                .execute(&mut *tx)
                .await?;
            }
        }
        sqlx::query("DELETE FROM profile_programs")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE in_use SET profile_id = ? WHERE id = 1")
            .bind(active)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE programs SET enabled = (profile_id IS ?)")
            .bind(active)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        tracing::info!(
            in_use = active,
            made = ?made,
            "gave every program a schedule of its own"
        );
        Ok(())
    }

    /// A profile from `profiles.json`, by slot letter, for
    /// `upgrade_profiles` to turn into a set.
    async fn put_old_profile(&self, p: &Profile) -> Result<()> {
        sqlx::query(
            "INSERT INTO profiles (name, saved_at, programs) VALUES (?, ?, ?)
             ON CONFLICT (name) DO UPDATE SET
                 name = excluded.name, saved_at = excluded.saved_at, programs = excluded.programs",
        )
        .bind(p.name.trim())
        .bind(p.saved_at as i64)
        .bind(encode(&p.programs))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    // The water restrictions.

    pub(crate) async fn last_check(&self) -> Result<Option<Check>> {
        let Some(r) = sqlx::query("SELECT * FROM restriction_checks ORDER BY id DESC LIMIT 1")
            .fetch_optional(&self.pool)
            .await?
        else {
            return Ok(None);
        };
        let upcoming_stage: Option<i64> = r.try_get("upcoming_stage")?;
        let upcoming_from: Option<String> = r.try_get("upcoming_from")?;
        Ok(Some(Check {
            checked_at: time(&r, "checked_at")?.unwrap_or(0),
            stage: r.try_get::<Option<i64>, _>("stage")?.map(|s| s as u8),
            since: r.try_get("since")?,
            upcoming: upcoming_stage.zip(upcoming_from).map(|(s, f)| (s as u8, f)),
            profile: r.try_get("profile")?,
            problem: r.try_get("problem")?,
        }))
    }

    pub(crate) async fn record_check(&self, c: &Check) -> Result<()> {
        sqlx::query(
            "INSERT INTO restriction_checks
                 (checked_at, stage, since, upcoming_stage, upcoming_from, profile, problem)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(c.checked_at as i64)
        .bind(c.stage.map(i64::from))
        .bind(&c.since)
        .bind(c.upcoming.as_ref().map(|(s, _)| i64::from(*s)))
        .bind(c.upcoming.as_ref().map(|(_, f)| f.as_str()))
        .bind(&c.profile)
        .bind(&c.problem)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn applied(&self) -> Result<Option<Applied>> {
        sqlx::query("SELECT profile, rule, stage, at FROM restriction_applied WHERE id = 1")
            .fetch_optional(&self.pool)
            .await?
            .map(|r| {
                Ok(Applied {
                    profile: r.try_get("profile")?,
                    rule: r.try_get("rule")?,
                    stage: r.try_get::<i64, _>("stage")? as u8,
                    at: time(&r, "at")?.unwrap_or(0),
                })
            })
            .transpose()
    }

    pub(crate) async fn set_applied(&self, a: &Applied) -> Result<()> {
        sqlx::query("INSERT OR REPLACE INTO restriction_applied (id, profile, rule, stage, at) VALUES (1, ?, ?, ?, ?)")
            .bind(&a.profile)
            .bind(&a.rule)
            .bind(i64::from(a.stage))
            .bind(a.at as i64)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // What happened.

    pub(crate) async fn event(&self, kind: &str, detail: &Value) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        add_event(&mut tx, now(), kind, detail).await?;
        tx.commit().await
    }

    /// The latest change found made at the controller that nobody has
    /// answered yet.
    pub(crate) async fn open_drift(&self) -> Result<Option<Drift>> {
        let Some(r) = sqlx::query(
            "SELECT at, detail FROM events WHERE kind = 'drift' AND resolved_at IS NULL
             ORDER BY id DESC LIMIT 1",
        )
        .fetch_optional(&self.pool)
        .await?
        else {
            return Ok(None);
        };
        let detail: Value = decode(&r.try_get::<String, _>("detail")?)?;
        Ok(Some(Drift {
            at: time(&r, "at")?.unwrap_or(0),
            programs: serde_json::from_value(detail["programs"].clone())
                .map_err(|e| sqlx::Error::Decode(Box::new(e)))?,
            held: serde_json::from_value(detail["held"].clone()).unwrap_or_default(),
        }))
    }

    /// Answer every change found made at the controller.
    pub(crate) async fn resolve_drift(&self) -> Result<()> {
        sqlx::query(
            "UPDATE events SET resolved_at = ? WHERE kind = 'drift' AND resolved_at IS NULL",
        )
        .bind(now())
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

/// Take the next revision for a change the controller should get.
async fn next_revision(tx: &mut sqlx::SqliteConnection, at: i64) -> Result<i64> {
    sqlx::query(
        "UPDATE sync SET revision = revision + 1, pending_since = COALESCE(pending_since, ?)
         WHERE id = 1 RETURNING revision",
    )
    .bind(at)
    .fetch_one(tx)
    .await?
    .try_get("revision")
}

async fn add_event(
    tx: &mut sqlx::SqliteConnection,
    at: i64,
    kind: &str,
    detail: &Value,
) -> Result<()> {
    sqlx::query("INSERT INTO events (at, kind, detail) VALUES (?, ?, ?)")
        .bind(at)
        .bind(kind)
        .bind(detail.to_string())
        .execute(tx)
        .await?;
    Ok(())
}

fn stored(r: &SqliteRow) -> Result<Stored> {
    let change: Option<String> = r.try_get("change")?;
    let slot: Option<String> = r.try_get("slot")?;
    Ok(Stored {
        id: r.try_get("id")?,
        name: r.try_get("name")?,
        change: change.as_deref().map(decode).transpose()?,
        enabled: r.try_get::<i64, _>("enabled")? != 0,
        slot: slot.as_deref().and_then(schedule::program_index),
        schedule: r.try_get("profile_id")?,
    })
}

/// Delete a program inside a transaction. A slot that holds it empties and
/// takes the next revision, for the controller to get.
async fn remove_program(tx: &mut sqlx::SqliteConnection, id: i64, at: i64) -> Result<()> {
    let held = sqlx::query("SELECT 1 FROM slots WHERE program_id = ?")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .is_some();
    if held {
        let revision = next_revision(&mut *tx, at).await?;
        sqlx::query("UPDATE slots SET program_id = NULL, revision = ? WHERE program_id = ?")
            .bind(revision)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("DELETE FROM profile_programs WHERE program_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM programs WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    Ok(())
}

/// `base`, or `base 2`, `base 3` and so on: the first no program in the
/// schedule has.
async fn unique_name(
    tx: &mut sqlx::SqliteConnection,
    schedule: Option<i64>,
    base: &str,
) -> Result<String> {
    let base: String = base.trim().chars().take(profiles::MAX_NAME - 3).collect();
    let mut name = base.clone();
    let mut n = 1;
    while sqlx::query("SELECT 1 FROM programs WHERE profile_id IS ? AND name = ? COLLATE NOCASE")
        .bind(schedule)
        .bind(&name)
        .fetch_optional(&mut *tx)
        .await?
        .is_some()
    {
        n += 1;
        name = format!("{base} {n}");
    }
    Ok(name)
}

/// A new schedule named `base`, or `base 2` and so on if that is taken.
async fn new_profile(
    tx: &mut sqlx::SqliteConnection,
    base: &str,
    at: i64,
    made: &mut Vec<String>,
) -> Result<i64> {
    let mut name = base.to_string();
    let mut n = 1;
    while sqlx::query("SELECT 1 FROM profiles WHERE name = ?")
        .bind(&name)
        .fetch_optional(&mut *tx)
        .await?
        .is_some()
    {
        n += 1;
        name = format!("{base} {n}");
    }
    let id = sqlx::query_scalar(
        "INSERT INTO profiles (name, saved_at, programs) VALUES (?, ?, '{}') RETURNING id",
    )
    .bind(&name)
    .bind(at)
    .fetch_one(&mut *tx)
    .await?;
    made.push(name);
    Ok(id)
}

/// "Stage 2 Morning" in the schedule "Stage 2" is "Morning" there.
fn strip_prefix(name: &str, schedule: &str) -> String {
    let lower = name.to_lowercase();
    let prefix = format!("{} ", schedule.trim().to_lowercase());
    if !schedule.trim().is_empty() && lower.starts_with(&prefix) && name.len() > prefix.len() {
        name[prefix.len()..].trim().to_string()
    } else {
        name.to_string()
    }
}

fn time(r: &SqliteRow, column: &str) -> Result<Option<u64>> {
    Ok(r.try_get::<Option<i64>, _>(column)?
        .map(|t| t.max(0) as u64))
}

fn flag(r: &SqliteRow, column: &str) -> Result<Option<bool>> {
    Ok(r.try_get::<Option<i64>, _>(column)?.map(|v| v != 0))
}

fn encode<T: serde::Serialize + ?Sized>(value: &T) -> String {
    serde_json::to_string(value).expect("plain data serializes")
}

fn decode<T: serde::de::DeserializeOwned>(json: &str) -> Result<T> {
    serde_json::from_str(json).map_err(|e| sqlx::Error::Decode(Box::new(e)))
}

/// Make the file readable by its owner only, before SQLite opens it.
fn owner_only(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        if !path.exists() {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)?;
        }
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn now() -> i64 {
    crate::sprinklers::now() as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::ZoneMinutes;

    fn program(starts: &[&str]) -> ProgramChange {
        ProgramChange {
            weekdays: vec!["wed".into()],
            starts: starts.iter().map(|s| s.to_string()).collect(),
            run_times: vec![ZoneMinutes {
                zone: 1,
                minutes: 5,
            }],
            ..ProgramChange::default()
        }
    }

    #[tokio::test]
    async fn settings_round_trip() {
        let db = Db::memory().await;
        assert_eq!(db.settings().await.unwrap(), Saved::default());
        let saved = Saved {
            host: Some("10.0.0.5".into()),
            pin: Some("1234".into()),
            scheme: Some(Scheme::Http),
            zone_names: BTreeMap::from([(1, "Front".into())]),
            program_names: BTreeMap::new(),
            restrictions: Some(Source::Wtcpua),
            time_zone: Some("America/Chicago".into()),
        };
        db.save_settings(&saved).await.unwrap();
        assert_eq!(db.settings().await.unwrap(), saved);
        // Every program has a name from the start.
        let names: Vec<String> = db
            .programs()
            .await
            .unwrap()
            .into_iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(names, ["Program A", "Program B", "Program C"]);
    }

    #[tokio::test]
    async fn programs_wait_to_be_read_then_changes_take_revisions() {
        let db = Db::memory().await;
        let desired = db.desired().await.unwrap();
        assert!(!desired.imported());
        for p in 0..3 {
            db.import_program(p, &program(&["06:00"])).await.unwrap();
        }
        let desired = db.desired().await.unwrap();
        assert!(desired.imported());
        assert_eq!(desired.revision, 0);
        // A second import does not overwrite.
        db.import_program(0, &program(&["07:00"])).await.unwrap();
        assert_eq!(
            db.desired().await.unwrap().slots[0]
                .change
                .as_ref()
                .unwrap()
                .starts,
            ["06:00"]
        );

        let r = db.set_programs(&[(1, program(&["19:00"]))]).await.unwrap();
        assert_eq!(r, 1);
        let sync = db.sync().await.unwrap();
        assert_eq!((sync.revision, sync.synced_revision), (1, 0));
        assert!(sync.pending_since.is_some());
        let desired = db.desired().await.unwrap();
        assert_eq!(desired.slots[1].revision, 1);
        assert_eq!(desired.slots[0].revision, 0);

        db.sync_failed("busy").await.unwrap();
        assert_eq!(db.sync().await.unwrap().error.as_deref(), Some("busy"));
        let pages = schedule::blank();
        db.synced(1, &pages, 2, &BTreeMap::new(), &BTreeMap::new())
            .await
            .unwrap();
        let sync = db.sync().await.unwrap();
        assert_eq!(sync.synced_revision, 1);
        assert!(sync.error.is_none() && sync.pending_since.is_none());
        assert_eq!(db.observed().await.unwrap().pages, Some(pages));
    }

    #[tokio::test]
    async fn a_change_made_during_a_sync_stays_pending() {
        let db = Db::memory().await;
        db.set_rain_sensor(true).await.unwrap();
        db.set_rain_sensor(false).await.unwrap();
        db.synced(1, &schedule::blank(), 1, &BTreeMap::new(), &BTreeMap::new())
            .await
            .unwrap();
        let sync = db.sync().await.unwrap();
        assert_eq!((sync.revision, sync.synced_revision), (2, 1));
        assert!(sync.pending_since.is_some());
        let desired = db.desired().await.unwrap();
        assert_eq!(desired.rain_sensor, Some(false));
        assert_eq!(desired.rain_sensor_revision, 2);
    }

    #[tokio::test]
    async fn drift_is_kept_until_answered() {
        let db = Db::memory().await;
        assert!(db.open_drift().await.unwrap().is_none());
        let drift = BTreeMap::from([("B".to_string(), program(&["20:00"]))]);
        let held = BTreeMap::from([("B".to_string(), 2)]);
        db.synced(0, &schedule::blank(), 1, &drift, &held)
            .await
            .unwrap();
        let open = db.open_drift().await.unwrap().unwrap();
        assert_eq!(open.programs["B"].starts, ["20:00"]);
        assert_eq!(open.held["B"], 2);
        db.resolve_drift().await.unwrap();
        assert!(db.open_drift().await.unwrap().is_none());
    }

    impl Db {
        /// The programs an old saved schedule listed, before `own_programs`.
        async fn members(&self, profile: &str) -> Vec<i64> {
            sqlx::query_scalar(
                "SELECT program_id FROM profile_programs JOIN profiles ON profiles.id = profile_id
                 WHERE profiles.name = ? ORDER BY program_id",
            )
            .bind(profile)
            .fetch_all(&self.pool)
            .await
            .unwrap()
        }
    }

    #[tokio::test]
    async fn schedules_own_their_runs() {
        let db = Db::memory().await;
        for p in 0..3 {
            db.import_program(p, &program(&["06:00"])).await.unwrap();
        }
        db.own_programs().await.unwrap();
        // No schedules before: the programs watering now make "My schedule".
        let all = db.profiles().await.unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].name, "My schedule");
        assert_eq!(all[0].programs, [1, 2, 3]);
        assert_eq!(db.in_use().await.unwrap(), Some(all[0].id));

        let summer = db.create_profile("Summer", Some(all[0].id)).await.unwrap();
        let copied = db.profile(Some(summer), "").await.unwrap().unwrap();
        assert_eq!(copied.programs.len(), 3);
        // A copy is a run of its own, with the same name, out of use.
        let runs = db.programs().await.unwrap();
        let copy = runs.iter().find(|p| p.id == copied.programs[0]).unwrap();
        assert_eq!(copy.name, "Program A");
        assert!(!copy.enabled);
        assert!(db.name_taken(summer, "program a", None).await.unwrap());
        assert!(
            !db.name_taken(summer, "Program A", Some(copy.id))
                .await
                .unwrap()
        );
        // By name, the run in the schedule in use wins.
        assert_eq!(
            db.find_program(None, "Program A")
                .await
                .unwrap()
                .unwrap()
                .id,
            1
        );

        db.use_profile(summer).await.unwrap();
        let on: Vec<i64> = db
            .programs()
            .await
            .unwrap()
            .iter()
            .filter(|p| p.enabled)
            .map(|p| p.id)
            .collect();
        assert_eq!(on, copied.programs);
        assert_eq!(
            db.find_program(None, "Program A")
                .await
                .unwrap()
                .unwrap()
                .id,
            copy.id
        );

        db.set_rule(summer, Some("stage-1")).await.unwrap();
        db.set_rule(all[0].id, Some("stage-1")).await.unwrap();
        // One schedule per rule: it moved.
        assert!(db.profile_for_rule("stage-1").await.unwrap().unwrap().id == all[0].id);
        assert!(
            db.profile(Some(summer), "")
                .await
                .unwrap()
                .unwrap()
                .rule
                .is_none()
        );

        db.rename_profile(summer, "Winter").await.unwrap();
        assert!(db.profile_name_taken("winter", None).await.unwrap());
        // Deleting a schedule deletes its runs; a slot that held one empties.
        db.load([Some(copy.id), Some(2), Some(3)]).await.unwrap();
        db.delete_profile(summer).await.unwrap();
        assert_eq!(db.programs().await.unwrap().len(), 3);
        assert_eq!(db.held().await.unwrap(), [None, Some(2), Some(3)]);
    }

    #[tokio::test]
    async fn shared_programs_are_copied_and_idle_strays_go() {
        // The household's library before schedules owned their runs.
        let db = Db::memory().await;
        db.import_program(0, &program(&["06:00"])).await.unwrap();
        db.import_program(1, &program(&["19:00"])).await.unwrap();
        db.import_program(2, &ProgramChange::default())
            .await
            .unwrap();
        db.update_program(1, Some("Morning"), &program(&["06:00"]))
            .await
            .unwrap();
        db.update_program(2, Some("Evening"), &program(&["19:00"]))
            .await
            .unwrap();
        let tmp = db.create_profile("tmp", None).await.unwrap();
        let morning2 = db
            .create_program(tmp, "Stage 2 Morning", &program(&["06:00", "08:00"]))
            .await
            .unwrap();
        let evening2 = db
            .create_program(tmp, "Stage 2 Evening", &program(&["19:00"]))
            .await
            .unwrap();
        sqlx::query("UPDATE programs SET profile_id = NULL, enabled = (id <= 3)")
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM profiles")
            .execute(&db.pool)
            .await
            .unwrap();
        for (name, programs) in [
            ("Stage 1", vec![1, 2]),
            ("Stage 2", vec![morning2, evening2]),
            ("Stage 3", vec![morning2]),
            ("Stage 4", vec![]),
        ] {
            let id = db.create_profile(name, None).await.unwrap();
            for p in programs {
                sqlx::query("INSERT INTO profile_programs (profile_id, program_id) VALUES (?, ?)")
                    .bind(id)
                    .bind(p)
                    .execute(&db.pool)
                    .await
                    .unwrap();
            }
        }
        db.own_programs().await.unwrap();

        let all = db.profiles().await.unwrap();
        let named = |n: &str| all.iter().find(|p| p.name == n).unwrap().clone();
        // Stage 1 waters now, so it is in use.
        assert_eq!(db.in_use().await.unwrap(), Some(named("Stage 1").id));
        assert_eq!(named("Stage 1").programs, [1, 2]);
        // Program C did nothing and belonged nowhere: gone, its slot empty.
        assert!(db.find_program(Some(3), "").await.unwrap().is_none());
        assert_eq!(db.held().await.unwrap()[2], None);
        // Stage 2 keeps its own, without the prefix; Stage 3 has a copy.
        let runs = db.programs().await.unwrap();
        let names = |id: i64| -> Vec<String> {
            runs.iter()
                .filter(|p| p.schedule == Some(id))
                .map(|p| p.name.clone())
                .collect()
        };
        assert_eq!(names(named("Stage 2").id), ["Morning", "Evening"]);
        assert_eq!(names(named("Stage 3").id), ["Morning"]);
        assert!(names(named("Stage 4").id).is_empty());
        assert_eq!(runs.iter().filter(|p| p.enabled).count(), 2);
        // Once only.
        db.own_programs().await.unwrap();
        assert_eq!(db.programs().await.unwrap().len(), runs.len());
        assert_eq!(db.profiles().await.unwrap().len(), 4);
    }

    #[tokio::test]
    async fn the_library_grows_and_the_slots_change_by_revision() {
        let db = Db::memory().await;
        for p in 0..3 {
            db.import_program(p, &program(&["06:00"])).await.unwrap();
        }
        db.own_programs().await.unwrap();
        let mine = db.in_use().await.unwrap().unwrap();
        let id = db
            .create_program(mine, "Front beds", &program(&["07:00"]))
            .await
            .unwrap();
        assert_eq!(id, 4);
        assert!(db.programs().await.unwrap()[3].enabled);
        assert!(db.name_taken(mine, "FRONT BEDS", None).await.unwrap());
        assert!(!db.name_taken(mine, "Front beds", Some(id)).await.unwrap());
        assert_eq!(
            db.find_program(None, "front beds")
                .await
                .unwrap()
                .unwrap()
                .id,
            id
        );
        // Not in a slot: a change takes no revision.
        db.update_program(id, None, &program(&["08:00"]))
            .await
            .unwrap();
        assert_eq!(db.sync().await.unwrap().revision, 0);
        // In a slot: it does.
        db.update_program(1, Some("Morning"), &program(&["05:00"]))
            .await
            .unwrap();
        assert_eq!(db.sync().await.unwrap().revision, 1);
        assert_eq!(db.programs().await.unwrap()[0].name, "Morning");

        assert_eq!(db.held().await.unwrap(), [Some(1), Some(2), Some(3)]);
        let r = db.load([Some(1), Some(id), None]).await.unwrap();
        assert_eq!(r, Some(2));
        assert_eq!(db.load([Some(1), Some(id), None]).await.unwrap(), None);
        let desired = db.desired().await.unwrap();
        assert_eq!(desired.slots[1].change.as_ref().unwrap().starts, ["08:00"]);
        assert_eq!(desired.slots[2].change, Some(ProgramChange::default()));
        assert_eq!(desired.slots[0].revision, 1);
        assert_eq!(desired.slots[1].revision, 2);

        let other = db.create_profile("Other", None).await.unwrap();
        db.use_profile(other).await.unwrap();
        assert!(db.programs().await.unwrap().iter().all(|p| !p.enabled));
        // Deleting a program a slot holds empties the slot, for the controller.
        db.delete_program(id).await.unwrap();
        assert_eq!(db.held().await.unwrap(), [Some(1), None, None]);
        assert_eq!(db.sync().await.unwrap().revision, 3);

        db.set_clock(-6 * 3600).await.unwrap();
        assert_eq!(db.clock().await.unwrap().unwrap().0, -6 * 3600);
    }

    #[tokio::test]
    async fn old_profiles_become_sets_of_programs() {
        let db = Db::memory().await;
        db.put_old_profile(&Profile {
            name: "Stage 2".into(),
            saved_at: 1,
            programs: BTreeMap::from([
                ("A".to_string(), program(&["06:00"])),
                ("B".to_string(), program(&["19:00"])),
                ("C".to_string(), ProgramChange::default()),
            ]),
        })
        .await
        .unwrap();
        // Waits for the programs to be read from the controller.
        db.upgrade_profiles().await.unwrap();
        assert!(db.members("Stage 2").await.is_empty());
        db.import_program(0, &program(&["06:00"])).await.unwrap();
        db.import_program(1, &program(&["20:00"])).await.unwrap();
        db.import_program(2, &ProgramChange::default())
            .await
            .unwrap();
        db.update_program(2, Some("Evening"), &program(&["20:00"]))
            .await
            .unwrap();
        db.upgrade_profiles().await.unwrap();
        // A matches program 1; B is new, out of the schedule; C was idle.
        assert_eq!(db.members("Stage 2").await, [1, 4]);
        let added = db.find_program(Some(4), "").await.unwrap().unwrap();
        assert_eq!(added.name, "Stage 2 Evening");
        assert!(!added.enabled);
        // Once only.
        db.upgrade_profiles().await.unwrap();
        assert_eq!(db.programs().await.unwrap().len(), 4);
    }

    #[tokio::test]
    async fn the_controller_reading_and_the_restrictions_round_trip() {
        let db = Db::memory().await;
        db.set_fixed("010A", "2.10", &[1, 2, 3]).await.unwrap();
        db.set_reading(&[2], true, Some(false), 3).await.unwrap();
        let seen = db.observed().await.unwrap();
        assert_eq!(seen.wired, Some(vec![1, 2, 3]));
        assert_eq!(seen.running, [2]);
        assert_eq!(seen.rain_sensor_enabled, Some(false));
        assert_eq!(seen.rain_delay_days, Some(3));
        db.forget_controller().await.unwrap();
        assert!(db.observed().await.unwrap().wired.is_none());

        let check = Check {
            checked_at: 9,
            stage: Some(1),
            since: Some("2026-11-20".into()),
            upcoming: Some((2, "2026-12-15".into())),
            profile: Some("Stage 1".into()),
            problem: None,
        };
        db.record_check(&check).await.unwrap();
        assert_eq!(db.last_check().await.unwrap(), Some(check));
        let applied = Applied {
            profile: "Stage 1".into(),
            rule: Some("stage-1".into()),
            stage: 1,
            at: 7,
        };
        db.set_applied(&applied).await.unwrap();
        assert_eq!(db.applied().await.unwrap(), Some(applied));
    }

    #[tokio::test]
    async fn the_old_files_are_copied_in_once() {
        let dir = std::env::temp_dir().join(format!("rainbird-db-import-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("settings.json"),
            r#"{"zone_names":{"4":"Lawn"},"program_names":{"B":"Evening"},"restrictions":"wtcpua"}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("profiles.json"),
            r#"{"profiles":[{"name":"Stage 1","saved_at":5,"programs":{"A":{"starts":[],"run_times":[]},"B":{"starts":[],"run_times":[]},"C":{"starts":[],"run_times":[]}}}]}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("restrictions.json"),
            r#"{"profile":"Stage 1","stage":1,"at":5}"#,
        )
        .unwrap();
        let db = Db::memory().await;
        db.import_files(&dir).await.unwrap();
        let saved = db.settings().await.unwrap();
        assert_eq!(saved.zone_names[&4], "Lawn");
        assert_eq!(db.programs().await.unwrap()[1].name, "Evening");
        assert_eq!(db.profiles().await.unwrap().len(), 1);
        assert_eq!(db.applied().await.unwrap().unwrap().stage, 1);

        // Changed in the app since: a second start does not copy the file over it.
        db.save_settings(&Saved::default()).await.unwrap();
        db.import_files(&dir).await.unwrap();
        assert!(db.settings().await.unwrap().zone_names.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
