//! Following the water utility's watering restrictions. West Travis County
//! PUA (wtcpua.org) sets a drought stage and announces it on its website;
//! watering outside the stage's days and hours draws a fine. Every few hours
//! the api reads the stage and, when it calls for a different profile than
//! the one it last applied, applies the profile named for it ("Stage 1",
//! "Stage 2", …). The profiles hold the days for this address; this module
//! only reads the stage.
//!
//! The site says it in two places, both read: the homepage ("We are currently
//! under Stage1 watering guidelines") and the watering schedule page ("The
//! PUA is moving back to Stage 1 watering restrictions, effective November
//! 20, 2026"). A notice that takes effect later waits for its date; two
//! places that disagree change nothing and say so.
//!
//! Nothing here talks to the controller or the database: sprinklers.rs
//! applies the profile and records what it applied.

use std::fmt;
use std::sync::LazyLock;
use std::time::Duration;

use regex_lite::Regex;
use serde::{Deserialize, Serialize};

pub(crate) const HOME: &str = "https://www.wtcpua.org/";
pub(crate) const NOTICE: &str = "https://www.wtcpua.org/resources/watering-schedule/";

/// A day as the controller counts it (its clock is local time).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Date {
    pub(crate) year: u16,
    pub(crate) month: u8,
    pub(crate) day: u8,
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// "November 20, 2026", "Nov. 20 2026".
fn parse_date(month: &str, day: &str, year: &str) -> Option<Date> {
    let m = month.to_ascii_lowercase();
    let month = MONTHS.iter().position(|p| m.starts_with(p))? as u8 + 1;
    let day: u8 = day.parse().ok()?;
    let year: u16 = year.parse().ok()?;
    (1..=31).contains(&day).then_some(Date { year, month, day })
}

static TAGS: LazyLock<[Regex; 3]> = LazyLock::new(|| {
    [
        Regex::new(r"(?is)<script\b.*?</script\s*>").expect("valid"),
        Regex::new(r"(?is)<style\b.*?</style\s*>").expect("valid"),
        Regex::new(r"(?s)<[^>]*>").expect("valid"),
    ]
});
static SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").expect("valid"));
static CURRENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)currently\s+under\s+stage\s*(\d)").expect("valid"));
static EFFECTIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)stage\s*(\d)\s+(?:watering\s+)?(?:restrictions?|guidelines),?\s+effective\s+([a-z]+)\.?\s+(\d{1,2}),?\s+(\d{4})",
    )
    .expect("valid")
});

/// A page's words: no markup, scripts or styles, spaces collapsed.
pub(crate) fn text(html: &str) -> String {
    let mut out = html.to_string();
    for tag in TAGS.iter() {
        out = tag.replace_all(&out, " ").into_owned();
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&#160;", " ")
        .replace("&amp;", "&");
    SPACE.replace_all(&out, " ").trim().to_string()
}

/// The homepage's "currently under Stage N".
pub(crate) fn current_stage(text: &str) -> Option<u8> {
    let caps = CURRENT.captures(text)?;
    caps[1].parse().ok()
}

/// A notice's "Stage N … restrictions, effective <date>".
pub(crate) fn notice(text: &str) -> Option<(u8, Date)> {
    let caps = EFFECTIVE.captures(text)?;
    let stage = caps[1].parse().ok()?;
    Some((stage, parse_date(&caps[2], &caps[3], &caps[4])?))
}

/// What the site says about today.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Reading {
    /// The stage in force today.
    pub(crate) stage: Option<u8>,
    /// Since when, if the site says.
    pub(crate) since: Option<Date>,
    /// A stage announced for a later day.
    pub(crate) upcoming: Option<(u8, Date)>,
    /// Why the stage could not be told.
    pub(crate) problem: Option<String>,
}

pub(crate) fn decide(home: Option<u8>, notice: Option<(u8, Date)>, today: Date) -> Reading {
    let mut reading = Reading {
        stage: None,
        since: None,
        upcoming: None,
        problem: None,
    };
    match (home, notice) {
        (None, None) => {
            reading.problem = Some("wtcpua.org no longer says which stage is in force".into());
        }
        (Some(home), None) => reading.stage = Some(home),
        (home, Some((stage, from))) if from <= today => {
            if home.is_some_and(|h| h != stage) {
                reading.problem = Some(format!(
                    "wtcpua.org disagrees with itself: its homepage says Stage {}, its watering schedule Stage {stage} from {from}",
                    home.unwrap_or_default()
                ));
            } else {
                reading.stage = Some(stage);
                reading.since = Some(from);
            }
        }
        (home, Some((stage, from))) => {
            reading.upcoming = Some((stage, from));
            // Until then the homepage tells today's stage, unless it already
            // names the coming one: then today's is unknown, and nothing
            // changes before the date.
            reading.stage = home.filter(|&h| h != stage);
        }
    }
    reading
}

/// The rules a schedule can be for, and how a page names each. A stage
/// calls for one of them (`rule_for`); the schedule set for it goes in use.
pub(crate) const RULES: [(&str, &str); 5] = [
    ("stage-1", "Stage 1"),
    ("stage-2", "Stage 2"),
    ("stage-3", "Stage 3, March to October"),
    ("stage-3-winter", "Stage 3, November to February"),
    ("stage-4", "Stage 4"),
];

/// The rule a stage calls for. Stage 3 allows no in-ground irrigation from
/// November through February, so it has a winter rule of its own.
pub(crate) fn rule_for(stage: u8, today: Date) -> String {
    if stage == 3 && matches!(today.month, 11 | 12 | 1 | 2) {
        "stage-3-winter".into()
    } else {
        format!("stage-{stage}")
    }
}

/// How a page names a rule: "Stage 3, November to February".
pub(crate) fn rule_label(rule: &str) -> String {
    RULES
        .iter()
        .find(|(key, _)| *key == rule)
        .map_or_else(|| rule.replace('-', " "), |(_, label)| label.to_string())
}

/// Reads the two pages.
pub(crate) struct Site {
    http: reqwest::Client,
}

impl Site {
    pub(crate) fn new() -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!(
                "sprinklers/",
                env!("CARGO_PKG_VERSION"),
                " (irrigation controller)"
            ))
            .timeout(Duration::from_secs(30))
            .build()?;
        Ok(Self { http })
    }

    /// The homepage's stage and the schedule page's notice.
    pub(crate) async fn read(&self) -> Result<(Option<u8>, Option<(u8, Date)>), String> {
        let home = text(&self.page(HOME).await?);
        let schedule = text(&self.page(NOTICE).await?);
        Ok((current_stage(&home), notice(&schedule)))
    }

    async fn page(&self, url: &str) -> Result<String, String> {
        let res = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| format!("could not reach {url}: {e}"))?;
        if !res.status().is_success() {
            return Err(format!("{url} answered {}", res.status()));
        }
        res.text()
            .await
            .map_err(|e| format!("could not read {url}: {e}"))
    }
}

/// The profile last applied for the restrictions, kept across restarts so a
/// restart does not undo a change made by hand since. The database keeps it;
/// `restrictions.json` held it before.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct Applied {
    /// The schedule's name then.
    pub(crate) profile: String,
    /// The rule it was applied for; absent in what older builds recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) rule: Option<String>,
    pub(crate) stage: u8,
    /// Unix seconds.
    pub(crate) at: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(month: u8, day: u8) -> Date {
        Date {
            year: 2026,
            month,
            day,
        }
    }

    /// wtcpua.org on 2026-12-05, cut down.
    const HOME_PAGE: &str = r#"<html><head><style>.x{color:red}</style><script>var stage="Stage 4";</script></head>
        <body><h2>Water Guidelines &amp; Resources</h2><p>We are currently under
        <strong>Stage1</strong> watering guidelines, allowing irrigation twice per week,
        between the hours of 6am-10am and 7pm-10pm</p></body></html>"#;
    const SCHEDULE_PAGE: &str = r#"<div class="entry"><p><strong>The PUA is moving back to Stage&nbsp;1
        watering restrictions, effective November 20, 2026.</strong></p><p>Irrigation remains
        limited to <strong>twice per week</strong></p><p>Can I water by hand? Yes, under Stage 2
        restrictions.</p></div>"#;

    #[test]
    fn the_site_reads_as_stage_1_since_november_20() {
        let home = text(HOME_PAGE);
        assert!(!home.contains("color"), "{home}");
        assert_eq!(current_stage(&home), Some(1));
        assert_eq!(notice(&text(SCHEDULE_PAGE)), Some((1, day(11, 20))));
        let reading = decide(Some(1), Some((1, day(11, 20))), day(12, 5));
        assert_eq!(reading.stage, Some(1));
        assert_eq!(reading.since, Some(day(11, 20)));
        assert_eq!(reading.problem, None);
    }

    #[test]
    fn a_later_stage_waits_for_its_date() {
        let ahead = decide(Some(1), Some((2, day(12, 15))), day(12, 14));
        assert_eq!(ahead.stage, Some(1));
        assert_eq!(ahead.upcoming, Some((2, day(12, 15))));
        let on_the_day = decide(Some(1), Some((2, day(12, 15))), day(12, 15));
        assert_eq!(on_the_day.stage, None);
        assert!(on_the_day.problem.unwrap().contains("disagrees"));
        let updated = decide(Some(2), Some((2, day(12, 15))), day(12, 15));
        assert_eq!(updated.stage, Some(2));
        // The homepage already names the coming stage: today's is unknown.
        let early = decide(Some(2), Some((2, day(12, 15))), day(12, 10));
        assert_eq!(early.stage, None);
        assert_eq!(early.problem, None);
    }

    #[test]
    fn one_place_is_enough_and_none_is_a_problem() {
        assert_eq!(decide(Some(3), None, day(6, 1)).stage, Some(3));
        assert_eq!(decide(None, Some((2, day(1, 2))), day(6, 1)).stage, Some(2));
        assert!(decide(None, None, day(6, 1)).problem.is_some());
    }

    #[test]
    fn wordings_vary() {
        assert_eq!(
            notice("Stage 2 watering restrictions, effective October 15, 2026"),
            Some((2, day(10, 15)))
        );
        assert_eq!(
            notice("moving to Stage 3 restrictions effective Sept. 3 2026"),
            Some((3, day(9, 3)))
        );
        assert_eq!(notice("Stage 2 restrictions."), None);
        assert_eq!(current_stage("We are CURRENTLY UNDER stage 2"), Some(2));
    }

    #[test]
    fn stage_3_dries_out_in_winter() {
        assert_eq!(rule_for(1, day(12, 5)), "stage-1");
        assert_eq!(rule_for(3, day(12, 5)), "stage-3-winter");
        assert_eq!(rule_for(3, day(3, 1)), "stage-3");
        assert_eq!(rule_for(4, day(1, 1)), "stage-4");
        assert_eq!(
            rule_label("stage-3-winter"),
            "Stage 3, November to February"
        );
    }
}
