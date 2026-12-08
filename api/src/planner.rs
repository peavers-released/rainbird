//! Which programs the controller's three slots hold, and when that changes.
//!
//! The app keeps any number of programs; the controller holds three and
//! keeps their time itself. A program in the schedule needs a slot from a
//! while before each of its starts (`LEAD`) until a while after its watering
//! should end (`MARGIN`), with starts that come while another waters queued
//! behind it, as the controller does. At any moment the planner holds the
//! programs needed now, then the ones needed soonest, and leaves a program
//! in the slot it is in when it can, so nothing is written for nothing.
//!
//! A loaded program holds its own days and starts. A swap that comes late
//! can cost a start, never add one.
//!
//! A program that waters every few days keeps its slot: only the controller
//! counts which day comes next.
//!
//! Times are minutes since 1970-01-01 00:00 on the controller's clock, which
//! keeps local time.

use std::collections::{BTreeMap, BTreeSet};

use crate::schedule::{self, Frequency, ProgramChange};

pub(crate) const SLOTS: usize = schedule::PROGRAMS;
/// A program goes into its slot at least this long before it starts.
const LEAD: i64 = 30;
/// And keeps it this long after its watering should have ended.
const MARGIN: i64 = 15;
/// How far ahead the planner looks, in days.
const AHEAD_DAYS: i64 = 8;
/// How far ahead a change is checked for more programs than slots: a month
/// covers odd and even days as well as every weekday.
const CHECK_DAYS: i64 = 35;
const DAY: i64 = 24 * 60;
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// A program in the schedule.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub(crate) id: i64,
    pub(crate) name: String,
    pub(crate) change: ProgramChange,
    /// How long one start takes, seasonal adjust included.
    pub(crate) minutes: i64,
}

/// What the slots should hold now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Outcome {
    pub(crate) slots: [Option<i64>; SLOTS],
    /// More programs need the controller now than it holds.
    pub(crate) clash: Option<Clash>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Clash {
    /// When, on the controller's clock.
    pub(crate) at: i64,
    pub(crate) programs: Vec<String>,
}

impl Clash {
    pub(crate) fn message(&self) -> String {
        format!(
            "{} would all water around {}, and the controller holds {SLOTS} programs at once. \
             Move a start or a day, or take one out of the schedule.",
            and_list(&self.programs),
            describe(self.at),
        )
    }
}

/// Whether a program ever waters: days, a start and a zone.
pub(crate) fn idle(change: &ProgramChange) -> bool {
    change.starts.is_empty()
        || change.run_times.iter().all(|r| r.minutes == 0)
        || (change.frequency == Frequency::Weekdays && change.weekdays.is_empty())
}

/// Counted by the controller alone, so it keeps its slot.
fn pinned(change: &ProgramChange) -> bool {
    change.frequency == Frequency::EveryNDays && change.every_days.unwrap_or(1) > 1
}

fn waters_on(change: &ProgramChange, day: i64) -> bool {
    match change.frequency {
        Frequency::Weekdays => {
            let today = WEEKDAYS[weekday(day)];
            change
                .weekdays
                .iter()
                .any(|d| d.trim().to_ascii_lowercase().starts_with(today))
        }
        Frequency::OddDays => {
            let (_, _, d) = civil(day);
            d % 2 == 1 && d != 31
        }
        Frequency::EvenDays => civil(day).2 % 2 == 0,
        // Pinned past one day, so every day is the safe guess.
        Frequency::EveryNDays => true,
    }
}

/// When a program needs a slot: from before a start until after it ends.
#[derive(Clone, Copy, Debug)]
struct Window {
    id: i64,
    start: i64,
    from: i64,
    to: i64,
}

fn windows(entries: &[Entry], first_day: i64, last_day: i64) -> Vec<Window> {
    let mut runs: Vec<(i64, i64, i64)> = Vec::new();
    for e in entries.iter().filter(|e| !idle(&e.change)) {
        let starts: Vec<i64> = e
            .change
            .starts
            .iter()
            .filter_map(|s| schedule::parse_clock(s))
            .map(i64::from)
            .collect();
        for day in first_day..=last_day {
            if waters_on(&e.change, day) {
                runs.extend(starts.iter().map(|s| (day * DAY + s, e.id, e.minutes)));
            }
        }
    }
    runs.sort_unstable();
    // One zone waters at a time: a start that comes while another waters
    // waits for it.
    let mut free_at = i64::MIN;
    runs.into_iter()
        .map(|(start, id, minutes)| {
            let end = start.max(free_at) + minutes.max(0);
            free_at = end;
            Window {
                id,
                start,
                from: start - LEAD,
                to: end + MARGIN,
            }
        })
        .collect()
}

/// What the slots should hold at `now`, given what they hold. `entries` are
/// the programs in the schedule; anything else held is taken out.
pub(crate) fn plan(entries: &[Entry], held: [Option<i64>; SLOTS], now: i64) -> Outcome {
    let today = now.div_euclid(DAY);
    let is_held = |id: i64| held.contains(&Some(id));
    // When each program next needs a slot: now, if it does now.
    let mut next: BTreeMap<i64, i64> = BTreeMap::new();
    for w in windows(entries, today - 1, today + AHEAD_DAYS)
        .iter()
        .filter(|w| w.to > now)
    {
        let at = w.from.max(now);
        next.entry(w.id)
            .and_modify(|m| *m = (*m).min(at))
            .or_insert(at);
    }
    for e in entries
        .iter()
        .filter(|e| pinned(&e.change) && !idle(&e.change))
    {
        next.insert(e.id, i64::MIN);
    }
    let mut wanted: Vec<(i64, i64)> = next.into_iter().collect();
    wanted.sort_by_key(|&(id, at)| (at, !is_held(id), id));

    let names: BTreeMap<i64, &str> = entries.iter().map(|e| (e.id, e.name.as_str())).collect();
    let now_needed: Vec<i64> = wanted
        .iter()
        .filter(|&&(_, at)| at <= now)
        .map(|&(id, _)| id)
        .collect();
    let clash = (now_needed.len() > SLOTS).then(|| Clash {
        at: now,
        programs: now_needed
            .iter()
            .filter_map(|id| names.get(id).map(|n| n.to_string()))
            .collect(),
    });

    let mut keep: Vec<i64> = wanted.iter().take(SLOTS).map(|&(id, _)| id).collect();
    // A program held and still in the schedule stays in a spare slot.
    for id in held.iter().flatten() {
        if keep.len() < SLOTS && names.contains_key(id) && !keep.contains(id) {
            keep.push(*id);
        }
    }
    let mut slots = [None; SLOTS];
    for (slot, h) in slots.iter_mut().zip(held) {
        if let Some(id) = h
            && keep.contains(&id)
        {
            *slot = Some(id);
        }
    }
    for id in keep {
        if slots.contains(&Some(id)) {
            continue;
        }
        if let Some(slot) = slots.iter_mut().find(|s| s.is_none()) {
            *slot = Some(id);
        }
    }
    Outcome { slots, clash }
}

/// The first time, from `now` on, that more programs need the controller
/// than it holds.
pub(crate) fn clash(entries: &[Entry], now: i64) -> Option<Clash> {
    let today = now.div_euclid(DAY);
    let windows = windows(entries, today - 1, today + CHECK_DAYS);
    let pinned: BTreeSet<i64> = entries
        .iter()
        .filter(|e| pinned(&e.change) && !idle(&e.change))
        .map(|e| e.id)
        .collect();
    let names: BTreeMap<i64, &str> = entries.iter().map(|e| (e.id, e.name.as_str())).collect();
    for w in windows.iter().filter(|w| w.to > now) {
        let at = w.from.max(now);
        let mut ids = pinned.clone();
        ids.extend(
            windows
                .iter()
                .filter(|x| x.from <= at && x.to > at)
                .map(|x| x.id),
        );
        if ids.len() > SLOTS {
            return Some(Clash {
                at: w.start.max(now),
                programs: ids
                    .iter()
                    .filter_map(|id| names.get(id).map(|n| n.to_string()))
                    .collect(),
            });
        }
    }
    None
}

/// Minutes since 1970 on the controller's clock.
pub(crate) fn minute(year: u16, month: u8, day: u8, hour: u8, minute: u8) -> i64 {
    days_from_civil(i64::from(year), i64::from(month), i64::from(day)) * DAY
        + i64::from(hour) * 60
        + i64::from(minute)
}

/// "Wed Dec 9, 06:00".
pub(crate) fn describe(at: i64) -> String {
    let day = at.div_euclid(DAY);
    let (_, month, d) = civil(day);
    let m = at.rem_euclid(DAY);
    let mut name = WEEKDAYS[weekday(day)].to_string();
    name[..1].make_ascii_uppercase();
    format!(
        "{name} {} {d}, {:02}:{:02}",
        MONTHS[(month - 1) as usize],
        m / 60,
        m % 60
    )
}

fn and_list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// 0 is Sunday. 1970-01-01 was a Thursday.
fn weekday(day: i64) -> usize {
    (day + 4).rem_euclid(7) as usize
}

/// Days since 1970-01-01 from a calendar date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The calendar date of a day since 1970-01-01: year, month 1 to 12, day.
pub(crate) fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::ZoneMinutes;

    fn entry(id: i64, days: &[&str], starts: &[&str], minutes: u16) -> Entry {
        Entry {
            id,
            name: format!("P{id}"),
            change: ProgramChange {
                frequency: Frequency::Weekdays,
                weekdays: days.iter().map(|d| d.to_string()).collect(),
                every_days: None,
                starts: starts.iter().map(|s| s.to_string()).collect(),
                run_times: vec![ZoneMinutes { zone: 1, minutes }],
            },
            minutes: i64::from(minutes),
        }
    }

    // Saturday 2026-12-05.
    fn at(day: u8, hh: u8, mm: u8) -> i64 {
        minute(2026, 12, day, hh, mm)
    }

    #[test]
    fn the_calendar_round_trips() {
        for day in [-1, 0, 59, 365, 10_957, 20_792, 30_000] {
            let (y, m, d) = civil(day);
            assert_eq!(days_from_civil(y, m, d), day);
        }
        assert_eq!(civil(at(5, 0, 0) / DAY), (2026, 12, 5));
        assert_eq!(WEEKDAYS[weekday(at(5, 0, 0) / DAY)], "sat");
        assert_eq!(describe(at(9, 6, 0)), "Wed Dec 9, 06:00");
    }

    #[test]
    fn three_programs_or_fewer_stay_where_they_are() {
        let entries = [
            entry(1, &["wed", "sat"], &["06:00"], 117),
            entry(2, &["wed", "sat"], &["19:00"], 90),
        ];
        let held = [Some(1), Some(2), Some(3)];
        let out = plan(&entries, held, at(5, 12, 0));
        // 3 is out of the schedule, so its slot empties.
        assert_eq!(out.slots, [Some(1), Some(2), None]);
        assert_eq!(out.clash, None);
    }

    #[test]
    fn a_fourth_program_waits_for_a_slot_and_takes_the_one_needed_last() {
        let entries = [
            entry(1, &["sat"], &["06:00"], 60),
            entry(2, &["sun"], &["06:00"], 60),
            entry(3, &["mon"], &["06:00"], 60),
            entry(4, &["sat"], &["20:00"], 60),
        ];
        let held = [Some(1), Some(2), Some(3)];
        // Saturday 06:30: 1 is watering, 4 waters tonight, 3 not till Monday.
        let out = plan(&entries, held, at(5, 6, 30));
        assert_eq!(out.slots, [Some(1), Some(2), Some(4)]);
        // Saturday 08:00: 1 is done until next week; 3 comes back for Monday.
        let out = plan(&entries, out.slots, at(5, 8, 0));
        assert_eq!(out.slots, [Some(3), Some(2), Some(4)]);
    }

    #[test]
    fn a_program_is_not_taken_out_while_it_waters() {
        let entries = [
            entry(1, &["sat"], &["06:00"], 120),
            entry(2, &["sat"], &["09:00"], 30),
            entry(3, &["sat"], &["10:00"], 30),
            entry(4, &["sat"], &["11:00"], 30),
        ];
        let held = [Some(1), Some(2), Some(3)];
        let out = plan(&entries, held, at(5, 7, 0));
        assert_eq!(out.slots, [Some(1), Some(2), Some(3)]);
        // 1 ends at 08:00, and is held for the margin after it.
        let out = plan(&entries, held, at(5, 8, 10));
        assert_eq!(out.slots, [Some(1), Some(2), Some(3)]);
        let out = plan(&entries, held, at(5, 8, 20));
        assert_eq!(out.slots, [Some(4), Some(2), Some(3)]);
    }

    #[test]
    fn starts_that_queue_hold_their_slots_until_the_queue_ends() {
        // 2 starts while 1 waters, so it ends late: 07:00 to 08:00, and 3
        // waits behind it until 08:10.
        let entries = [
            entry(1, &["sat"], &["06:00"], 60),
            entry(2, &["sat"], &["06:30"], 60),
            entry(3, &["sat"], &["06:45"], 10),
            entry(4, &["sat"], &["08:30"], 10),
        ];
        assert!(clash(&entries, at(5, 0, 0)).is_none());
        let held = [Some(1), Some(2), Some(3)];
        // 1 ends at 07:00 and keeps its slot for the margin.
        let out = plan(&entries, held, at(5, 7, 10));
        assert_eq!(out.slots, [Some(1), Some(2), Some(3)]);
        // Then 4 takes it, well before 08:30.
        let out = plan(&entries, held, at(5, 7, 20));
        assert_eq!(out.slots, [Some(4), Some(2), Some(3)]);
    }

    #[test]
    fn four_programs_at_once_clash() {
        // They queue: 1 06:00-06:30, 2 to 07:00, 4 to 07:30, 3 to 08:00.
        let entries = [
            entry(1, &["wed"], &["06:00"], 30),
            entry(2, &["wed"], &["06:30"], 30),
            entry(3, &["wed"], &["07:00"], 30),
            entry(4, &["wed"], &["06:40"], 30),
        ];
        let found = clash(&entries, at(5, 12, 0)).expect("a clash");
        assert_eq!(found.at, at(9, 7, 0));
        assert_eq!(found.programs, ["P1", "P2", "P3", "P4"]);
        assert!(
            found
                .message()
                .starts_with("P1, P2, P3 and P4 would all water around Wed Dec 9, 07:00")
        );
        // A different day each, and there is room.
        let apart = [
            entry(1, &["wed"], &["06:00"], 30),
            entry(2, &["thu"], &["06:00"], 30),
            entry(3, &["fri"], &["06:00"], 30),
            entry(4, &["sat"], &["06:00"], 30),
            entry(5, &["sun"], &["06:00"], 30),
        ];
        assert!(clash(&apart, at(5, 12, 0)).is_none());
    }

    #[test]
    fn every_few_days_keeps_its_slot() {
        let mut cyclic = entry(9, &[], &["05:00"], 20);
        cyclic.change.frequency = Frequency::EveryNDays;
        cyclic.change.every_days = Some(3);
        let entries = [
            cyclic,
            entry(1, &["sat"], &["06:00"], 30),
            entry(2, &["sun"], &["06:00"], 30),
            entry(3, &["mon"], &["06:00"], 30),
        ];
        let out = plan(&entries, [None, None, None], at(5, 12, 0));
        assert!(out.slots.contains(&Some(9)));
        assert!(out.slots.contains(&Some(2)) && out.slots.contains(&Some(3)));
    }

    #[test]
    fn idle_programs_need_no_slot() {
        let entries = [entry(1, &[], &["06:00"], 30), entry(2, &["sat"], &[], 30)];
        let out = plan(&entries, [None, None, None], at(5, 12, 0));
        assert_eq!(out.slots, [None, None, None]);
        // Held already and still in the schedule: left alone.
        let out = plan(&entries, [Some(1), None, None], at(5, 12, 0));
        assert_eq!(out.slots, [Some(1), None, None]);
    }

    #[test]
    fn odd_days_skip_the_thirty_first() {
        let mut odd = entry(1, &[], &["06:00"], 30);
        odd.change.frequency = Frequency::OddDays;
        assert!(waters_on(&odd.change, minute(2026, 12, 29, 0, 0) / DAY));
        assert!(!waters_on(&odd.change, minute(2026, 12, 30, 0, 0) / DAY));
        assert!(!waters_on(&odd.change, minute(2026, 12, 31, 0, 0) / DAY));
    }
}
