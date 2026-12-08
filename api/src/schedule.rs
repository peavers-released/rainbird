//! The watering schedule of an ESP-TM2: three programs, A to C, each with the
//! days it waters, up to four start times, and minutes for every zone. At each
//! start the controller runs the program's zones one after another, in zone
//! order.
//!
//! The controller keeps the schedule in pages, read with `20 00 PP` and
//! written back with `21 00 PP` in the same layout (pyrainbird's
//! `docs/PROTOCOL_ESP_ME_TM2.md`):
//!
//! - `10`+p, program info: days of the week (bit 0 Sunday), cycle days, days
//!   left in the cycle, permanent days off, seasonal adjust %, frequency.
//! - `60`+p, start times: four slots of minutes from midnight, `FFFF` unused.
//! - `80`+n, run times of zones 2n+1 and 2n+2: for each zone, minutes for
//!   programs A, B and C.
//!
//! Nothing here talks to the controller: sprinklers.rs reads and writes the
//! pages, this decodes them and works out what a change writes.

use serde::{Deserialize, Serialize};

use crate::controller::ControllerError;

pub(crate) const PROGRAMS: usize = 3;
pub(crate) const STARTS: usize = 4;
/// Two zones to a page, six pages: the ESP-TM2's twelve zones.
pub(crate) const ZONES: usize = 12;
pub(crate) const PAIRS: usize = ZONES / 2;
/// The longest run time the ESP-TM2 takes, six hours.
pub(crate) const MAX_RUN_MINUTES: u16 = 360;
/// The model IDs of the ESP-TM2 family, all with this layout.
const TM2: [&str; 4] = ["0005", "000A", "010A", "0014"];

const UNUSED: u16 = 0xFFFF;
const DAY: u16 = 24 * 60;
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
const LETTERS: [char; PROGRAMS] = ['A', 'B', 'C'];

/// The frequency codes of program info: 0 custom days, 1 cyclic, 2 odd,
/// 3 even, 4 off, 5 odd (skipping the 31st). pyrainbird's PR 673 writes the
/// first five.
const CUSTOM: u8 = 0;
const CYCLIC: u8 = 1;
const ODD: u8 = 2;
const EVEN: u8 = 3;
/// The longest cycle the ESP-TM2 offers, every 14 days.
pub(crate) const MAX_CYCLE_DAYS: u8 = 14;

pub(crate) fn supported(model_id: &str) -> bool {
    TM2.contains(&model_id.to_ascii_uppercase().as_str())
}

pub(crate) fn info_page(program: usize) -> u8 {
    0x10 | program as u8
}

pub(crate) fn starts_page(program: usize) -> u8 {
    0x60 | program as u8
}

pub(crate) fn run_page(pair: usize) -> u8 {
    0x80 | pair as u8
}

/// A program letter, "A" to "C" in either case, as its index.
pub(crate) fn program_index(letter: &str) -> Option<usize> {
    let mut chars = letter.trim().chars();
    let c = chars.next()?.to_ascii_uppercase();
    if chars.next().is_some() {
        return None;
    }
    LETTERS.iter().position(|&l| l == c)
}

/// Page `10`+p.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Info {
    days: u8,
    cycle_days: u8,
    days_left: u8,
    days_off: u8,
    seasonal_adjust: u8,
    frequency: u8,
}

impl Info {
    pub(crate) fn decode(page: &[u8]) -> Result<Self, ControllerError> {
        let &[
            days,
            cycle_days,
            days_left,
            days_off,
            seasonal_adjust,
            frequency,
            ..,
        ] = page
        else {
            return Err(short("program info", page));
        };
        Ok(Self {
            days,
            cycle_days,
            days_left,
            days_off,
            seasonal_adjust,
            frequency,
        })
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        vec![
            self.days,
            self.cycle_days,
            self.days_left,
            self.days_off,
            self.seasonal_adjust,
            self.frequency,
        ]
    }
}

/// Page `00`, the controller's own settings: the delay between zones in
/// seconds, the rain delay in days, and whether it obeys the rain sensor
/// (`00`) or bypasses it (`01`), per pyrainbird's protocol notes.
pub(crate) const GLOBAL_PAGE: u8 = 0x00;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Global {
    station_delay: u16,
    rain_delay: u8,
    sensor: u8,
}

const SENSOR_OBEYED: u8 = 0;
const SENSOR_BYPASSED: u8 = 1;

impl Global {
    pub(crate) fn decode(page: &[u8]) -> Result<Self, ControllerError> {
        let &[d1, d2, rain_delay, sensor, ..] = page else {
            return Err(short("controller settings", page));
        };
        Ok(Self {
            station_delay: u16::from_be_bytes([d1, d2]),
            rain_delay,
            sensor,
        })
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let [d1, d2] = self.station_delay.to_be_bytes();
        vec![d1, d2, self.rain_delay, self.sensor]
    }

    /// Whether the controller holds back watering while the sensor reports
    /// rain.
    pub(crate) fn sensor_obeyed(&self) -> bool {
        self.sensor == SENSOR_OBEYED
    }

    /// These settings with the sensor obeyed or bypassed, the rest as read.
    pub(crate) fn with_sensor(self, obeyed: bool) -> Self {
        Self {
            sensor: if obeyed {
                SENSOR_OBEYED
            } else {
                SENSOR_BYPASSED
            },
            ..self
        }
    }
}

/// Page `60`+p.
pub(crate) fn decode_starts(page: &[u8]) -> Result<[u16; STARTS], ControllerError> {
    if page.len() < STARTS * 2 {
        return Err(short("start times", page));
    }
    Ok(std::array::from_fn(|i| {
        u16::from_be_bytes([page[i * 2], page[i * 2 + 1]])
    }))
}

pub(crate) fn encode_starts(starts: &[u16; STARTS]) -> Vec<u8> {
    starts.iter().flat_map(|s| s.to_be_bytes()).collect()
}

/// Page `80`+n: the two zones' minutes, each for programs A to C.
pub(crate) fn decode_runs(page: &[u8]) -> Result<[[u16; PROGRAMS]; 2], ControllerError> {
    if page.len() < 2 * PROGRAMS * 2 {
        return Err(short("run times", page));
    }
    let at = |i: usize| u16::from_be_bytes([page[i * 2], page[i * 2 + 1]]);
    Ok([
        std::array::from_fn(&at),
        std::array::from_fn(|p| at(PROGRAMS + p)),
    ])
}

fn short(what: &str, page: &[u8]) -> ControllerError {
    ControllerError::Protocol(format!("{what} page of {} bytes", page.len()))
}

/// The whole schedule, as the controller keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pages {
    pub(crate) info: [Info; PROGRAMS],
    pub(crate) starts: [[u16; STARTS]; PROGRAMS],
    /// Minutes per start by zone (zone 1 first), then by program.
    pub(crate) runs: [[u16; PROGRAMS]; ZONES],
}

impl Pages {
    pub(crate) fn runs_page(&self, pair: usize) -> Vec<u8> {
        self.runs[pair * 2]
            .iter()
            .chain(&self.runs[pair * 2 + 1])
            .flat_map(|m| m.to_be_bytes())
            .collect()
    }

    /// These pages with one program replaced by a change. What the change
    /// does not say is kept: the weekdays of a program that waters on odd or
    /// even days, cycle days (the controller refuses 0), days left, permanent
    /// days off and seasonal adjust. Start times that are the same in another
    /// order stay as they are, so they are not written.
    pub(crate) fn with(&self, program: usize, plan: &Plan) -> Pages {
        let mut next = self.clone();
        let info = &mut next.info[program];
        info.frequency = plan.frequency;
        match plan.frequency {
            CUSTOM => info.days = plan.days,
            CYCLIC => {
                info.cycle_days = plan.cycle_days;
                // Days left counts down to the next watering day.
                info.days_left = info.days_left.min(plan.cycle_days - 1);
            }
            _ => {}
        }
        info.cycle_days = info.cycle_days.max(1);
        if times(&self.starts[program]) != times(&plan.starts) {
            next.starts[program] = plan.starts;
        }
        for (zone, minutes) in plan.runs.iter().enumerate() {
            next.runs[zone][program] = *minutes;
        }
        next
    }

    /// The pages that differ from `other`, with what to write to each.
    pub(crate) fn changed(&self, other: &Pages) -> Vec<(u8, Vec<u8>)> {
        let mut out = Vec::new();
        for p in 0..PROGRAMS {
            if self.info[p] != other.info[p] {
                out.push((info_page(p), self.info[p].encode()));
            }
            if self.starts[p] != other.starts[p] {
                out.push((starts_page(p), encode_starts(&self.starts[p])));
            }
        }
        for pair in 0..PAIRS {
            if self.runs_page(pair) != other.runs_page(pair) {
                out.push((run_page(pair), self.runs_page(pair)));
            }
        }
        out
    }

    /// The pages as one hex string, for the database: program info, start
    /// times, then run times, in page order.
    pub(crate) fn to_hex(&self) -> String {
        let mut bytes = Vec::new();
        for info in &self.info {
            bytes.extend(info.encode());
        }
        for starts in &self.starts {
            bytes.extend(encode_starts(starts));
        }
        for pair in 0..PAIRS {
            bytes.extend(self.runs_page(pair));
        }
        bytes.iter().map(|b| format!("{b:02X}")).collect()
    }

    /// Pages as `to_hex` wrote them.
    pub(crate) fn from_hex(hex: &str) -> Result<Pages, ControllerError> {
        let bytes = (0..hex.len())
            .step_by(2)
            .map(|i| {
                hex.get(i..i + 2)
                    .and_then(|b| u8::from_str_radix(b, 16).ok())
            })
            .collect::<Option<Vec<u8>>>()
            .ok_or_else(|| ControllerError::Protocol("stored schedule is not hex".into()))?;
        const INFO: usize = 6;
        const STARTS_BYTES: usize = STARTS * 2;
        const RUNS: usize = 2 * PROGRAMS * 2;
        if bytes.len() != PROGRAMS * (INFO + STARTS_BYTES) + PAIRS * RUNS {
            return Err(short("stored schedule", &bytes));
        }
        let (info, rest) = bytes.split_at(PROGRAMS * INFO);
        let (starts, runs) = rest.split_at(PROGRAMS * STARTS_BYTES);
        let mut all = [[0; PROGRAMS]; ZONES];
        for (pair, page) in runs.chunks(RUNS).enumerate() {
            let [a, b] = decode_runs(page)?;
            all[pair * 2] = a;
            all[pair * 2 + 1] = b;
        }
        Ok(Pages {
            info: [0, 1, 2].map(|p| Info::decode(&info[p * INFO..]).expect("sized above")),
            starts: [0, 1, 2]
                .map(|p| decode_starts(&starts[p * STARTS_BYTES..]).expect("sized above")),
            runs: all,
        })
    }

    /// One program as a change that sets it as it is: what a profile saves.
    /// A program set to off saves as one with no weekdays, which waters as
    /// little.
    pub(crate) fn change(&self, program: usize, wired: &[u16]) -> ProgramChange {
        let info = self.info[program];
        let frequency = match info.frequency {
            CYCLIC => Frequency::EveryNDays,
            ODD | 5 => Frequency::OddDays,
            EVEN => Frequency::EvenDays,
            _ => Frequency::Weekdays,
        };
        let weekdays = (0..7)
            .filter(|d| info.frequency == CUSTOM && info.days & (1 << d) != 0)
            .map(|d| WEEKDAYS[d].to_string())
            .collect();
        ProgramChange {
            frequency,
            weekdays,
            every_days: (info.frequency == CYCLIC).then_some(info.cycle_days),
            starts: times(&self.starts[program])
                .into_iter()
                .map(clock)
                .collect(),
            run_times: wired
                .iter()
                .filter_map(|&zone| {
                    let minutes = *self
                        .runs
                        .get(usize::from(zone).checked_sub(1)?)?
                        .get(program)?;
                    (minutes > 0).then_some(ZoneMinutes { zone, minutes })
                })
                .collect(),
        }
    }
}

/// A schedule with nothing set: every program idle on custom days, seasonal
/// adjust 100%. A profile is shown as these pages with its programs set.
pub(crate) fn blank() -> Pages {
    let info = Info {
        days: 0,
        cycle_days: 1,
        days_left: 0,
        days_off: 0,
        seasonal_adjust: 100,
        frequency: CUSTOM,
    };
    Pages {
        info: [info; PROGRAMS],
        starts: [[UNUSED; STARTS]; PROGRAMS],
        runs: [[0; PROGRAMS]; ZONES],
    }
}

/// The start times that are times of day, earliest first.
fn times(slots: &[u16; STARTS]) -> Vec<u16> {
    let mut out: Vec<u16> = slots.iter().copied().filter(|&s| s < DAY).collect();
    out.sort_unstable();
    out
}

/// How a program reads, for a page or an agent.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Program {
    /// Its number in the library.
    pub(crate) id: i64,
    pub(crate) name: String,
    /// The controller's slot that holds it now: "A", "B" or "C".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) slot: Option<&'static str>,
    /// The schedule it belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) schedule: Option<i64>,
    /// Its schedule is in use: it waters, loaded into a slot ahead of its
    /// starts.
    pub(crate) enabled: bool,
    /// "weekdays", "every_n_days", "odd_days", "even_days" or "off".
    pub(crate) frequency: &'static str,
    /// The days it waters on when the frequency is "weekdays": "sun" to "sat".
    pub(crate) weekdays: Vec<&'static str>,
    /// The interval when the frequency is "every_n_days".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) every_days: Option<u8>,
    /// Start times, "HH:MM", earliest first.
    pub(crate) starts: Vec<String>,
    /// The zones it waters at each start, in the order it waters them.
    pub(crate) run_times: Vec<RunTime>,
    /// The percentage the controller scales every run time by.
    pub(crate) seasonal_adjust: u8,
    /// How long one start takes, seasonal adjust included.
    pub(crate) minutes_per_start: u32,
    /// Whether it ever waters: it has days, a start and a zone.
    pub(crate) active: bool,
    /// Changed in the app, and not on the controller yet.
    pub(crate) pending: bool,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct RunTime {
    pub(crate) zone: u16,
    pub(crate) name: String,
    /// Minutes per start, before seasonal adjust.
    pub(crate) minutes: u16,
}

/// What each slot holds, A to C, as programs: numbered 0 and named for the
/// slot until the caller knows better.
pub(crate) fn view(
    pages: &Pages,
    wired: &[u16],
    zone_name: impl Fn(u16) -> String,
) -> Vec<Program> {
    (0..PROGRAMS)
        .map(|p| {
            let info = pages.info[p];
            let frequency = match info.frequency {
                0 => "weekdays",
                1 => "every_n_days",
                2 | 5 => "odd_days",
                3 => "even_days",
                _ => "off",
            };
            let weekdays: Vec<&'static str> = (0..7)
                .filter(|d| info.frequency == CUSTOM && info.days & (1 << d) != 0)
                .map(|d| WEEKDAYS[d])
                .collect();
            let run_times: Vec<RunTime> = wired
                .iter()
                .filter_map(|&zone| {
                    let minutes = *pages.runs.get(usize::from(zone).checked_sub(1)?)?.get(p)?;
                    (minutes > 0).then(|| RunTime {
                        zone,
                        name: zone_name(zone),
                        minutes,
                    })
                })
                .collect();
            let starts = times(&pages.starts[p]);
            let total: u32 = run_times.iter().map(|r| u32::from(r.minutes)).sum();
            let active = frequency != "off"
                && !starts.is_empty()
                && !run_times.is_empty()
                && (frequency != "weekdays" || !weekdays.is_empty());
            Program {
                id: 0,
                name: format!("Program {}", SLOT_NAMES[p]),
                slot: Some(SLOT_NAMES[p]),
                enabled: true,
                frequency,
                weekdays,
                every_days: (info.frequency == 1).then_some(info.cycle_days),
                starts: starts.iter().map(|&m| clock(m)).collect(),
                run_times,
                seasonal_adjust: info.seasonal_adjust,
                minutes_per_start: (total * u32::from(info.seasonal_adjust) + 50) / 100,
                active,
                pending: false,
                schedule: None,
            }
        })
        .collect()
}

const SLOT_NAMES: [&str; PROGRAMS] = ["A", "B", "C"];

/// One program, as a slot would hold it at `seasonal_adjust`.
pub(crate) fn view_plan(
    plan: &Plan,
    wired: &[u16],
    zone_name: impl Fn(u16) -> String,
    seasonal_adjust: u8,
) -> Program {
    let mut pages = blank();
    pages.info[0].seasonal_adjust = seasonal_adjust;
    let mut program = view(&pages.with(0, plan), wired, zone_name).remove(0);
    program.slot = None;
    program
}

/// The seasonal adjust of a slot, as last read.
pub(crate) fn seasonal_adjust(pages: &Pages, slot: usize) -> u8 {
    pages.info[slot].seasonal_adjust
}

fn clock(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// A program as an agent or a page sets it: the whole of it, so sending the
/// same change twice does the same thing. Profiles store their programs in
/// this form too.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProgramChange {
    /// Which days it waters on; weekdays unless said.
    #[serde(default)]
    pub(crate) frequency: Frequency,
    /// "sun" to "sat", or the days' full names: the days of a "weekdays"
    /// program, and nothing for the others.
    #[serde(default)]
    pub(crate) weekdays: Vec<String>,
    /// The interval of an "every_n_days" program, 1 to 14.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) every_days: Option<u8>,
    /// "HH:MM", at most four. None leaves the program idle.
    pub(crate) starts: Vec<String>,
    /// Minutes per start for each zone it waters. Zones left out, or at 0,
    /// are taken out of the program.
    pub(crate) run_times: Vec<ZoneMinutes>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Frequency {
    /// The weekdays listed.
    #[default]
    Weekdays,
    /// Every `every_days` days.
    EveryNDays,
    /// The odd days of the month.
    OddDays,
    /// The even days of the month.
    EvenDays,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ZoneMinutes {
    pub(crate) zone: u16,
    pub(crate) minutes: u16,
}

/// A change, checked and in the controller's terms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    frequency: u8,
    days: u8,
    cycle_days: u8,
    starts: [u16; STARTS],
    runs: [u16; ZONES],
}

pub(crate) fn plan(change: &ProgramChange, wired: &[u16]) -> Result<Plan, String> {
    let frequency = match change.frequency {
        Frequency::Weekdays => CUSTOM,
        Frequency::EveryNDays => CYCLIC,
        Frequency::OddDays => ODD,
        Frequency::EvenDays => EVEN,
    };
    if frequency != CUSTOM && !change.weekdays.is_empty() {
        return Err("weekdays are only for a program that waters on weekdays".into());
    }
    let cycle_days = match (frequency, change.every_days) {
        (CYCLIC, Some(n)) if (1..=MAX_CYCLE_DAYS).contains(&n) => n,
        (CYCLIC, _) => {
            return Err(format!(
                "every_n_days needs every_days, 1 to {MAX_CYCLE_DAYS}"
            ));
        }
        (_, Some(_)) => return Err("every_days is only for every_n_days".into()),
        (_, None) => 1,
    };
    let mut days = 0u8;
    for day in &change.weekdays {
        let d = day.trim().to_ascii_lowercase();
        let i = WEEKDAYS
            .iter()
            .position(|w| {
                d.get(..3).is_some_and(|d3| w.starts_with(d3)) && full_name(w).starts_with(&d)
            })
            .ok_or_else(|| format!("{day} is not a day of the week (sun to sat)"))?;
        days |= 1 << i;
    }

    if change.starts.len() > STARTS {
        return Err(format!("a program has at most {STARTS} start times"));
    }
    let mut starts = Vec::with_capacity(STARTS);
    for s in &change.starts {
        let m = parse_clock(s).ok_or_else(|| format!("{s} is not a time of day (HH:MM)"))?;
        if starts.contains(&m) {
            return Err(format!("{s} is listed twice"));
        }
        starts.push(m);
    }
    starts.sort_unstable();
    let mut slots = [UNUSED; STARTS];
    slots[..starts.len()].copy_from_slice(&starts);

    let mut runs = [0u16; ZONES];
    for r in &change.run_times {
        if !wired.contains(&r.zone) || usize::from(r.zone) > ZONES || r.zone == 0 {
            return Err(format!(
                "zone {} is not wired to this controller (zones: {wired:?})",
                r.zone
            ));
        }
        if r.minutes > MAX_RUN_MINUTES {
            return Err(format!("run times are 0 to {MAX_RUN_MINUTES} minutes"));
        }
        let slot = &mut runs[usize::from(r.zone) - 1];
        if *slot != 0 {
            return Err(format!("zone {} is listed twice", r.zone));
        }
        *slot = r.minutes;
    }
    Ok(Plan {
        frequency,
        days,
        cycle_days,
        starts: slots,
        runs,
    })
}

/// Whether two changes set a program the same way: the same days, starts
/// and run times however they are written. A change that does not plan
/// matches only itself.
pub(crate) fn same(a: &ProgramChange, b: &ProgramChange, wired: &[u16]) -> bool {
    match (plan(a, wired), plan(b, wired)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn full_name(short: &str) -> &'static str {
    match short {
        "sun" => "sunday",
        "mon" => "monday",
        "tue" => "tuesday",
        "wed" => "wednesday",
        "thu" => "thursday",
        "fri" => "friday",
        _ => "saturday",
    }
}

/// "6:00" or "06:00", 00:00 to 23:59, as minutes from midnight.
pub(crate) fn parse_clock(s: &str) -> Option<u16> {
    let (h, m) = s.trim().split_once(':')?;
    if h.is_empty() || h.len() > 2 || m.len() != 2 {
        return None;
    }
    let (h, m): (u16, u16) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// This controller's schedule as read on 2026-12-04.
    fn home() -> Pages {
        let info = ["200201006400", "200201006400", "000201006400"];
        let starts = ["01E00168FFFFFFFF", "0474FFFFFFFFFFFF", "FFFFFFFFFFFFFFFF"];
        let runs = [
            "000500070000000500070000",
            "0005000700000011001A0000",
            "0011001A00000011001A0000",
            "0011001A00000011001A0000",
            "0011001A0000000000000000",
            "000000000000000000000000",
        ];
        let mut all = [[0; PROGRAMS]; ZONES];
        for (pair, page) in runs.iter().enumerate() {
            let [a, b] = decode_runs(&hex(page)).unwrap();
            all[pair * 2] = a;
            all[pair * 2 + 1] = b;
        }
        Pages {
            info: info.map(|p| Info::decode(&hex(p)).unwrap()),
            starts: starts.map(|p| decode_starts(&hex(p)).unwrap()),
            runs: all,
        }
    }

    fn wired() -> Vec<u16> {
        (1..=12).collect()
    }

    fn friday(starts: &[&str], beds: u16, lawns: u16) -> ProgramChange {
        ProgramChange {
            weekdays: vec!["fri".into()],
            starts: starts.iter().map(|s| s.to_string()).collect(),
            run_times: (1..=9)
                .map(|zone| ZoneMinutes {
                    zone,
                    minutes: if zone <= 3 { beds } else { lawns },
                })
                .collect(),
            ..ProgramChange::default()
        }
    }

    #[test]
    fn the_home_schedule_reads_as_set_up() {
        let programs = view(&home(), &wired(), |z| format!("Zone {z}"));
        let a = &programs[0];
        assert_eq!(a.frequency, "weekdays");
        assert_eq!(a.weekdays, vec!["fri"]);
        assert_eq!(a.starts, vec!["06:00", "08:00"]);
        assert_eq!(a.run_times.len(), 9);
        assert_eq!(a.run_times[0].minutes, 5);
        assert_eq!(a.run_times[3].minutes, 17);
        assert_eq!(a.minutes_per_start, 3 * 5 + 6 * 17);
        assert!(a.active);
        assert_eq!(programs[1].starts, vec!["19:00"]);
        assert_eq!(programs[1].run_times[8].minutes, 26);
        assert!(!programs[2].active);
        assert_eq!(programs[2].name, "Program C");
    }

    #[test]
    fn setting_what_is_there_writes_nothing() {
        let pages = home();
        // Stored as 08:00 then 06:00: the same times in another order.
        let next = pages.with(
            0,
            &plan(&friday(&["06:00", "8:00"], 5, 17), &wired()).unwrap(),
        );
        assert!(next.changed(&pages).is_empty());
    }

    #[test]
    fn a_change_writes_only_its_pages() {
        let pages = home();
        let mut change = friday(&["06:00", "08:00"], 5, 17);
        change.run_times[4].minutes = 20; // zone 5
        let next = pages.with(0, &plan(&change, &wired()).unwrap());
        let writes = next.changed(&pages);
        assert_eq!(writes.len(), 1);
        let (page, body) = &writes[0];
        assert_eq!(*page, 0x82);
        // Zone 5: A 20, B 26, C 0. Zone 6 unchanged.
        assert_eq!(body, &hex("0014001A00000011001A0000"));
    }

    #[test]
    fn a_new_program_writes_days_starts_and_runs() {
        let pages = home();
        let change = ProgramChange {
            weekdays: vec!["Monday".into(), "thu".into()],
            starts: vec!["21:30".into()],
            run_times: vec![ZoneMinutes {
                zone: 1,
                minutes: 3,
            }],
            ..ProgramChange::default()
        };
        let next = pages.with(2, &plan(&change, &wired()).unwrap());
        let writes = next.changed(&pages);
        assert_eq!(
            writes,
            vec![
                (0x12, hex("120201006400")),
                (0x62, hex("050AFFFFFFFFFFFF")),
                (0x80, hex("000500070003000500070000")),
            ]
        );
    }

    #[test]
    fn cycle_days_are_never_written_as_zero() {
        let mut pages = home();
        pages.info[2].cycle_days = 0;
        let next = pages.with(2, &plan(&friday(&[], 0, 0), &wired()).unwrap());
        assert_eq!(next.info[2].cycle_days, 1);
    }

    #[test]
    fn bad_changes_are_refused() {
        let w = wired();
        let mut c = friday(&["06:00", "07:00", "08:00", "09:00", "10:00"], 5, 17);
        assert!(plan(&c, &w).unwrap_err().contains("at most 4"));
        c.starts = vec!["24:00".into()];
        assert!(plan(&c, &w).unwrap_err().contains("time of day"));
        c.starts = vec!["6".into()];
        assert!(plan(&c, &w).is_err());
        c.starts = vec!["06:00".into(), "6:00".into()];
        assert!(plan(&c, &w).unwrap_err().contains("twice"));
        c.starts = vec![];
        c.weekdays = vec!["funday".into()];
        assert!(plan(&c, &w).unwrap_err().contains("day of the week"));
        c.weekdays = vec!["fr".into()];
        assert!(plan(&c, &w).is_err());
        c.weekdays = vec![];
        c.run_times = vec![ZoneMinutes {
            zone: 13,
            minutes: 5,
        }];
        assert!(plan(&c, &w).unwrap_err().contains("not wired"));
        c.run_times = vec![ZoneMinutes {
            zone: 1,
            minutes: 361,
        }];
        assert!(plan(&c, &w).unwrap_err().contains("0 to 360"));
    }

    #[test]
    fn other_frequencies_write_their_code_and_keep_the_weekdays() {
        let pages = home();
        let mut change = friday(&["05:00"], 4, 0);
        change.weekdays = vec![];
        change.frequency = Frequency::EvenDays;
        let next = pages.with(2, &plan(&change, &wired()).unwrap());
        // Program C: days, cycle, days left, days off, adjust as they were.
        assert_eq!(next.changed(&pages)[0], (0x12, hex("000201006403")));

        change.frequency = Frequency::OddDays;
        let next = pages.with(2, &plan(&change, &wired()).unwrap());
        assert_eq!(next.info[2].encode(), hex("000201006402"));

        change.frequency = Frequency::EveryNDays;
        change.every_days = Some(3);
        let next = pages.with(0, &plan(&change, &wired()).unwrap());
        // Program A had a two-day cycle with one day left: it keeps that day.
        assert_eq!(next.info[0].encode(), hex("200301006401"));
        change.every_days = Some(1);
        let next = pages.with(0, &plan(&change, &wired()).unwrap());
        assert_eq!(next.info[0].encode(), hex("200100006401"));
    }

    #[test]
    fn frequencies_take_only_their_own_settings() {
        let w = wired();
        let mut c = friday(&[], 0, 0);
        c.frequency = Frequency::OddDays;
        assert!(plan(&c, &w).unwrap_err().contains("weekdays are only"));
        c.weekdays = vec![];
        c.every_days = Some(2);
        assert!(plan(&c, &w).unwrap_err().contains("only for every_n_days"));
        c.frequency = Frequency::EveryNDays;
        c.every_days = None;
        assert!(plan(&c, &w).unwrap_err().contains("needs every_days"));
        c.every_days = Some(15);
        assert!(plan(&c, &w).is_err());
        c.every_days = Some(14);
        assert!(plan(&c, &w).is_ok());
    }

    #[test]
    fn a_saved_program_sets_what_is_there() {
        let pages = home();
        for p in 0..PROGRAMS {
            let saved = pages.change(p, &wired());
            let next = pages.with(p, &plan(&saved, &wired()).unwrap());
            assert!(next.changed(&pages).is_empty(), "program {p}: {saved:?}");
        }
        let a = pages.change(0, &wired());
        assert_eq!(a.weekdays, vec!["fri"]);
        assert_eq!(a.starts, vec!["06:00", "08:00"]);
        assert_eq!(a.run_times.len(), 9);
        let json = serde_json::to_value(&a).unwrap();
        assert_eq!(json["frequency"], "weekdays");
        assert!(json.get("every_days").is_none());
    }

    #[test]
    fn a_change_reads_without_its_optional_parts() {
        let c: ProgramChange =
            serde_json::from_str(r#"{"weekdays":["fri"],"starts":["06:00"],"run_times":[]}"#)
                .unwrap();
        assert_eq!(c.frequency, Frequency::Weekdays);
        let c: ProgramChange = serde_json::from_str(
            r#"{"frequency":"every_n_days","every_days":3,"starts":[],"run_times":[]}"#,
        )
        .unwrap();
        assert_eq!(c.every_days, Some(3));
        assert!(
            serde_json::from_str::<ProgramChange>(
                r#"{"frequency":"daily","starts":[],"run_times":[]}"#
            )
            .is_err()
        );
    }

    #[test]
    fn the_sensor_setting_keeps_the_rest_of_its_page() {
        // This controller on 2026-12-05: no delays, the sensor bypassed.
        let read = Global::decode(&hex("00000001")).unwrap();
        assert!(!read.sensor_obeyed());
        let obeyed = read.with_sensor(true);
        assert_eq!(obeyed.encode(), hex("00000000"));
        let busy = Global::decode(&hex("001E0300")).unwrap();
        assert!(busy.sensor_obeyed());
        assert_eq!(busy.with_sensor(false).encode(), hex("001E0301"));
        assert!(Global::decode(&hex("0000")).is_err());
    }

    #[test]
    fn pages_survive_the_database() {
        let pages = home();
        let hex = pages.to_hex();
        assert_eq!(hex.len(), 228);
        assert_eq!(Pages::from_hex(&hex).unwrap(), pages);
        assert!(Pages::from_hex("00").is_err());
        assert!(Pages::from_hex(&"ZZ".repeat(114)).is_err());
    }

    #[test]
    fn the_same_program_written_two_ways_is_the_same() {
        let w = wired();
        let a = friday(&["08:00", "06:00"], 5, 17);
        let mut b = friday(&["6:00", "08:00"], 5, 17);
        b.weekdays = vec!["Friday".into()];
        assert!(same(&a, &b, &w));
        b.run_times[0].minutes = 6;
        assert!(!same(&a, &b, &w));
    }

    #[test]
    fn programs_are_letters() {
        assert_eq!(program_index("a"), Some(0));
        assert_eq!(program_index("C"), Some(2));
        assert_eq!(program_index("D"), None);
        assert_eq!(program_index("AB"), None);
        assert!(supported("010a"));
        assert!(!supported("0009"));
    }
}
