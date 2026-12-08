//! Saved schedules to switch between, such as one for each level of a water
//! restriction. A profile is a set of programs: applying it puts those in
//! the schedule and takes the rest out. The controller has no room for them:
//! the database keeps them (db.rs). Before the program library a profile was
//! all three programs by slot letter, as `profiles.json` holds them; the
//! database turns those into sets once.
//!
//! Nothing here talks to the controller or the database: this checks names,
//! and reads the old file once.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::schedule::{self, ProgramChange};

/// Enough for every restriction level and a few seasons.
pub(crate) const MAX_PROFILES: usize = 20;
pub(crate) const MAX_NAME: usize = 40;
/// Far more than a garden needs, and few enough to list on one page.
pub(crate) const MAX_PROGRAMS: usize = 50;

/// A profile from before the program library.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Profile {
    pub(crate) name: String,
    /// When it was saved, in Unix seconds.
    pub(crate) saved_at: u64,
    /// Programs "A" to "C".
    pub(crate) programs: BTreeMap<String, ProgramChange>,
}

/// What `profiles.json` held.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct File {
    pub(crate) profiles: Vec<Profile>,
}

/// Names match whatever their case and surrounding spaces.
pub(crate) fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// A profile's name, checked: it appears in URLs and on buttons.
pub(crate) fn name(raw: &str) -> Result<String, String> {
    checked(raw, "a profile name")
}

/// A program's name, checked the same way: it is how agents name it too.
pub(crate) fn program_name(raw: &str) -> Result<String, String> {
    let name = checked(raw, "a program name")?;
    if name.parse::<i64>().is_ok() || schedule::program_index(&name).is_some() {
        return Err(format!(
            "{name} reads as a program number or slot: give the program a name with a word in it"
        ));
    }
    Ok(name)
}

fn checked(raw: &str, what: &str) -> Result<String, String> {
    let name = raw.trim();
    let length = name.chars().count();
    if length == 0 || length > MAX_NAME {
        return Err(format!("{what} is 1 to {MAX_NAME} characters"));
    }
    if name.chars().any(|c| c.is_control() || c == '/') {
        return Err(format!("{what} has no slashes or control characters"));
    }
    Ok(name.to_string())
}

pub(crate) fn letter(index: usize) -> String {
    char::from(b'A' + index as u8).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked() {
        assert_eq!(name("  Level 1 ").unwrap(), "Level 1");
        assert!(name("").is_err());
        assert!(name("a/b").is_err());
        assert!(name(&"x".repeat(MAX_NAME + 1)).is_err());
        assert!(same(" LEVEL 2 ", "level 2"));
    }

    #[test]
    fn program_names_are_not_numbers_or_slots() {
        assert_eq!(program_name(" Front beds ").unwrap(), "Front beds");
        assert!(program_name("12").is_err());
        assert!(program_name("b").is_err());
        assert!(program_name("").is_err());
    }

    #[test]
    fn the_old_file_reads() {
        let file: File = serde_json::from_str(
            r#"{"profiles":[{"name":"Stage 1","saved_at":7,"programs":{"A":{"frequency":"weekdays","weekdays":["wed"],"starts":["06:00"],"run_times":[{"zone":1,"minutes":5}]}}}]}"#,
        )
        .unwrap();
        assert_eq!(file.profiles[0].programs["A"].starts, ["06:00"]);
        assert!(serde_json::from_str::<File>("{ nope").is_err());
    }
}
