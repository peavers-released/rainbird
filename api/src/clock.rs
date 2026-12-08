//! Keeping the controller's clock. The controller waters by its own clock,
//! which Rain Bird's cloud normally sets. A controller kept off the internet
//! drifts a few seconds a day and never changes for daylight saving, so with a
//! time zone set the api sets the clock itself, from this server's clock
//! (which NTP keeps), whenever it reads it more than `TOLERANCE` off.

use jiff::ZonedDateTime;
use jiff::tz::TimeZone;

use crate::planner;

/// How far off the controller's clock may be before it is set. Reading it
/// takes two requests of about a second each, so a closer bound would chase
/// the time the reading took.
pub(crate) const TOLERANCE_SECS: i64 = 15;

/// Seconds either side of midnight in which the clock is left alone: the date
/// and the time are set by two commands, and one must not land on the wrong
/// side of the other.
const MIDNIGHT_SECS: i64 = 120;

/// A time zone by its IANA name, as the settings keep it.
pub(crate) fn zone(name: &str) -> Result<TimeZone, String> {
    TimeZone::get(name.trim()).map_err(|_| {
        format!(
            "{} is not a time zone: give its IANA name, such as America/Chicago",
            name.trim()
        )
    })
}

/// Local time as seconds since 1970, counted the way the controller counts
/// its own (planner.rs): wall-clock time, with no zone.
pub(crate) fn local_seconds(now: &ZonedDateTime) -> i64 {
    let minute = planner::minute(
        now.year() as u16,
        now.month() as u8,
        now.day() as u8,
        now.hour() as u8,
        now.minute() as u8,
    );
    minute * 60 + i64::from(now.second())
}

/// What to do about the controller's clock.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Within the tolerance.
    Right,
    /// Off by this many seconds (the controller ahead when positive): set it.
    Set { off_by: i64 },
    /// Off, but not to be set now; why.
    Later { off_by: i64, why: &'static str },
}

/// The controller's clock, read as `controller` local seconds, against `now`.
/// Never while a zone waters: a jump could cut a zone short or water it again.
pub(crate) fn verdict(controller: i64, now: &ZonedDateTime, watering: bool) -> Verdict {
    let off_by = controller - local_seconds(now);
    if off_by.abs() <= TOLERANCE_SECS {
        return Verdict::Right;
    }
    let of_day = local_seconds(now).rem_euclid(86_400);
    if !(MIDNIGHT_SECS..=86_400 - MIDNIGHT_SECS).contains(&of_day) {
        return Verdict::Later {
            off_by,
            why: "too close to midnight",
        };
    }
    if watering {
        return Verdict::Later {
            off_by,
            why: "a zone is watering",
        };
    }
    Verdict::Set { off_by }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(civil: &str) -> ZonedDateTime {
        format!("{civil}[America/Chicago]").parse().unwrap()
    }

    #[test]
    fn a_clock_within_the_tolerance_is_left_alone() {
        let now = at("2026-12-05T18:59:52");
        let right = local_seconds(&now);
        assert_eq!(verdict(right - 15, &now, false), Verdict::Right);
        assert_eq!(verdict(right + 15, &now, false), Verdict::Right);
        assert_eq!(
            verdict(right - 25, &now, false),
            Verdict::Set { off_by: -25 }
        );
    }

    #[test]
    fn daylight_saving_is_an_hour_to_set() {
        // March 14, 2027: 03:30 CDT, while a controller with no cloud still reads 02:30.
        let now = at("2027-03-14T03:30:00");
        assert_eq!(
            verdict(local_seconds(&now) - 3600, &now, false),
            Verdict::Set { off_by: -3600 }
        );
    }

    #[test]
    fn never_near_midnight_or_while_watering() {
        let late = at("2026-12-05T23:59:00");
        assert!(matches!(
            verdict(local_seconds(&late) + 60, &late, false),
            Verdict::Later { .. }
        ));
        let early = at("2026-12-06T00:01:00");
        assert!(matches!(
            verdict(local_seconds(&early) - 60, &early, false),
            Verdict::Later { .. }
        ));
        let noon = at("2026-12-05T12:00:00");
        assert_eq!(
            verdict(local_seconds(&noon) + 60, &noon, true),
            Verdict::Later {
                off_by: 60,
                why: "a zone is watering"
            }
        );
    }

    #[test]
    fn zones_are_known_by_their_iana_names() {
        assert!(zone("America/Chicago").is_ok());
        assert!(zone(" Europe/London ").is_ok());
        assert!(zone("Central").is_err());
    }
}
