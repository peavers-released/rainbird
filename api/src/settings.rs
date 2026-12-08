//! The app's own settings: the controller to talk to, the zone names it does
//! not keep, and which water restrictions to follow. Programs keep their own
//! names (db.rs). The Settings pages change
//! them and the database keeps them (db.rs); `settings.json` did before it. A
//! value set in the environment wins over the database and cannot be changed
//! from the app, so a deployment can pin what it must (a PIN kept in a secrets
//! store, say).
//!
//! Nothing here touches the database: a change is worked out here, written
//! by the caller, and only then kept (`Store::keep`).

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};

pub(crate) const MAX_NAME: usize = 40;
/// The most zones any Rain Bird residential controller wires.
pub(crate) const MAX_ZONE: u16 = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Scheme {
    /// Newer LNK firmware answers only on HTTPS.
    #[default]
    Https,
    /// Older modules answer only on HTTP.
    Http,
}

impl Scheme {
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "https" => Some(Self::Https),
            "http" => Some(Self::Http),
            _ => None,
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Https => "https",
            Self::Http => "http",
        }
    }
}

/// Where the water restrictions are read. One utility for now; each is a
/// reader in restrictions.rs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Source {
    Wtcpua,
}

impl Source {
    pub(crate) const ALL: [Source; 1] = [Source::Wtcpua];

    pub(crate) fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.id() == raw.trim())
    }

    /// As settings and the database spell it.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Wtcpua => "wtcpua",
        }
    }

    pub(crate) fn info(self) -> SourceInfo {
        match self {
            Self::Wtcpua => SourceInfo {
                id: self,
                name: "West Travis County PUA",
                area: "West Travis County, Texas",
                url: "https://www.wtcpua.org/resources/water-guidelines-resources/",
            },
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct SourceInfo {
    pub(crate) id: Source,
    pub(crate) name: &'static str,
    pub(crate) area: &'static str,
    pub(crate) url: &'static str,
}

/// How to reach the controller.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Connection {
    pub(crate) host: String,
    pub(crate) pin: String,
    #[serde(default)]
    pub(crate) scheme: Scheme,
}

impl Connection {
    /// `https://<controller>/stick`.
    pub(crate) fn url(&self) -> String {
        format!("{}://{}/stick", self.scheme.as_str(), self.host)
    }
}

/// The settings the app keeps. Every part is optional: a new install has
/// none. `settings.json` held them in this form.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Saved {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) pin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) scheme: Option<Scheme>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) zone_names: BTreeMap<u16, String>,
    /// Names by slot letter, from `settings.json` only: copied onto the
    /// programs in those slots once, and not kept here.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) program_names: BTreeMap<char, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) restrictions: Option<Source>,
    /// The household's IANA time zone: set, the api keeps the controller's
    /// clock (clock.rs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) time_zone: Option<String>,
}

impl Saved {
    /// `settings.json` from before the database; none if it is not there. A
    /// file that does not read stops the api, rather than starting without
    /// the settings it holds.
    pub(crate) fn read_file(path: &Path) -> anyhow::Result<Option<Self>> {
        if !path.exists() {
            return Ok(None);
        }
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("cannot read the settings in {}", path.display()))?;
        let saved = serde_json::from_str(&raw)
            .with_context(|| format!("{} is not a settings file", path.display()))?;
        Ok(Some(saved))
    }
}

/// What the environment pins. `None` leaves a setting to the file.
#[derive(Clone, Debug, Default)]
pub(crate) struct Env {
    host: Option<String>,
    pin: Option<String>,
    scheme: Option<Scheme>,
    zone_names: Option<BTreeMap<u16, String>>,
    /// `Some(None)`: the environment turns following off.
    restrictions: Option<Option<Source>>,
    /// `Some(None)`: the environment leaves the controller's clock alone.
    time_zone: Option<Option<String>>,
}

impl Env {
    pub(crate) fn read() -> anyhow::Result<Self> {
        Self::from(|name| std::env::var(name).ok())
    }

    fn from(var: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let set = |name: &str| var(name).filter(|v| !v.trim().is_empty());
        let scheme = match set("RAINBIRD_SCHEME") {
            Some(raw) => Some(
                Scheme::parse(&raw)
                    .with_context(|| format!("RAINBIRD_SCHEME must be https or http, not {raw}"))?,
            ),
            None => None,
        };
        let zone_names = match set("ZONE_NAMES") {
            Some(raw) => Some(zone_names(&parse_names(&raw, "ZONE_NAMES")?)?),
            None => None,
        };
        let restrictions = match set("FOLLOW_RESTRICTIONS") {
            None => None,
            Some(raw) if raw.trim() == "off" => Some(None),
            Some(raw) => Some(Some(Source::parse(&raw).with_context(|| {
                format!("FOLLOW_RESTRICTIONS knows wtcpua and off, not {raw}")
            })?)),
        };
        let time_zone = match set("TIME_ZONE") {
            None => None,
            Some(raw) if raw.trim() == "off" => Some(None),
            Some(raw) => {
                crate::clock::zone(&raw).map_err(|e| anyhow::anyhow!("TIME_ZONE: {e}"))?;
                Some(Some(raw.trim().to_string()))
            }
        };
        Ok(Self {
            host: set("RAINBIRD_HOST").map(|h| h.trim().to_string()),
            pin: var("RAINBIRD_PASSWORD").filter(|p| !p.is_empty()),
            scheme,
            zone_names,
            restrictions,
            time_zone,
        })
    }
}

/// The settings in force: the environment's, then the database's.
pub(crate) struct Store {
    saved: Saved,
    env: Env,
}

impl Store {
    pub(crate) fn new(saved: Saved, env: Env) -> Self {
        Self { saved, env }
    }

    pub(crate) fn connection(&self) -> Option<Connection> {
        let host = self.env.host.clone().or_else(|| self.saved.host.clone())?;
        let pin = self.env.pin.clone().or_else(|| self.saved.pin.clone())?;
        let scheme = self.env.scheme.or(self.saved.scheme).unwrap_or_default();
        Some(Connection { host, pin, scheme })
    }

    pub(crate) fn zone_names(&self) -> BTreeMap<u16, String> {
        self.env
            .zone_names
            .clone()
            .unwrap_or_else(|| self.saved.zone_names.clone())
    }

    pub(crate) fn restrictions(&self) -> Option<Source> {
        self.env.restrictions.unwrap_or(self.saved.restrictions)
    }

    /// The time zone the controller's clock is kept in; none leaves it alone.
    pub(crate) fn time_zone(&self) -> Option<String> {
        self.env
            .time_zone
            .clone()
            .unwrap_or_else(|| self.saved.time_zone.clone())
    }

    /// The settings as the Settings pages show them: never the PIN, and
    /// which values the environment pins.
    pub(crate) fn view(&self, data_dir: &Path) -> View {
        let connection = self.connection();
        let mut pinned = Vec::new();
        if self.env.host.is_some() {
            pinned.push("RAINBIRD_HOST");
        }
        if self.env.pin.is_some() {
            pinned.push("RAINBIRD_PASSWORD");
        }
        if self.env.scheme.is_some() {
            pinned.push("RAINBIRD_SCHEME");
        }
        View {
            controller: ControllerView {
                host: self.env.host.clone().or_else(|| self.saved.host.clone()),
                scheme: self.env.scheme.or(self.saved.scheme).unwrap_or_default(),
                pin_set: self.env.pin.is_some() || self.saved.pin.is_some(),
                set_up: connection.is_some(),
                env: pinned,
            },
            zones: NamesView {
                names: self
                    .zone_names()
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v))
                    .collect(),
                env: self.env.zone_names.as_ref().map(|_| "ZONE_NAMES"),
            },
            restrictions: RestrictionsView {
                source: self.restrictions(),
                env: self.env.restrictions.map(|_| "FOLLOW_RESTRICTIONS"),
                sources: Source::ALL.iter().map(|s| s.info()).collect(),
            },
            clock: ClockView {
                time_zone: self.time_zone(),
                env: self.env.time_zone.as_ref().map(|_| "TIME_ZONE"),
            },
            data_dir: data_dir.display().to_string(),
            version: env!("CARGO_PKG_VERSION"),
        }
    }

    /// The connection with `change` made, without saving it: to try before
    /// it is kept. A part the environment pins cannot change.
    pub(crate) fn with_connection(&self, change: &ConnectionChange) -> Result<Connection, String> {
        let current = self.connection();
        let host = match change.host.as_deref().map(str::trim) {
            Some(host) => {
                if self.env.host.as_deref().is_some_and(|h| h != host) {
                    return Err(pinned("the controller's address", "RAINBIRD_HOST"));
                }
                self::host(host)?
            }
            None => current
                .as_ref()
                .map(|c| c.host.clone())
                .ok_or("the controller's address is needed")?,
        };
        let pin = match change.pin.as_deref() {
            Some(pin) => {
                if self.env.pin.as_deref().is_some_and(|p| p != pin) {
                    return Err(pinned("the PIN", "RAINBIRD_PASSWORD"));
                }
                if pin.is_empty() || pin.len() > 64 {
                    return Err("the PIN is 1 to 64 characters".into());
                }
                pin.to_string()
            }
            None => current
                .as_ref()
                .map(|c| c.pin.clone())
                .ok_or("the controller's PIN is needed")?,
        };
        let scheme = match change.scheme {
            Some(scheme) => {
                if self.env.scheme.is_some_and(|s| s != scheme) {
                    return Err(pinned("how to reach the controller", "RAINBIRD_SCHEME"));
                }
                scheme
            }
            None => current.map(|c| c.scheme).unwrap_or_default(),
        };
        Ok(Connection { host, pin, scheme })
    }

    /// The settings with a connection kept, tried already. Parts the
    /// environment pins are not kept: the environment keeps them.
    pub(crate) fn with_kept_connection(&self, connection: Connection) -> Saved {
        let mut next = self.saved.clone();
        if self.env.host.is_none() {
            next.host = Some(connection.host);
        }
        if self.env.pin.is_none() {
            next.pin = Some(connection.pin);
        }
        if self.env.scheme.is_none() {
            next.scheme = Some(connection.scheme);
        }
        next
    }

    /// The settings with zones renamed. A name left empty goes back to the
    /// controller's ("Zone 4").
    pub(crate) fn with_zone_names(
        &self,
        zones: &BTreeMap<String, String>,
    ) -> Result<Saved, String> {
        if self.env.zone_names.is_some() {
            return Err(pinned("zone names", "ZONE_NAMES"));
        }
        let mut next = self.saved.clone();
        next.zone_names = zone_names(zones).map_err(|e| e.to_string())?;
        Ok(next)
    }

    pub(crate) fn with_restrictions(&self, source: Option<Source>) -> Result<Saved, String> {
        if self.env.restrictions.is_some() {
            return Err(pinned(
                "which water restrictions to follow",
                "FOLLOW_RESTRICTIONS",
            ));
        }
        let mut next = self.saved.clone();
        next.restrictions = source;
        Ok(next)
    }

    pub(crate) fn with_time_zone(&self, time_zone: Option<&str>) -> Result<Saved, String> {
        if self.env.time_zone.is_some() {
            return Err(pinned("the time zone", "TIME_ZONE"));
        }
        let time_zone = match time_zone.map(str::trim).filter(|z| !z.is_empty()) {
            Some(name) => {
                crate::clock::zone(name)?;
                Some(name.to_string())
            }
            None => None,
        };
        let mut next = self.saved.clone();
        next.time_zone = time_zone;
        Ok(next)
    }

    /// Keep settings the database now holds.
    pub(crate) fn keep(&mut self, next: Saved) {
        self.saved = next;
    }
}

/// A change to the connection: only what is given changes.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConnectionChange {
    pub(crate) host: Option<String>,
    pub(crate) pin: Option<String>,
    pub(crate) scheme: Option<Scheme>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct View {
    pub(crate) controller: ControllerView,
    pub(crate) zones: NamesView,
    pub(crate) restrictions: RestrictionsView,
    pub(crate) clock: ClockView,
    /// Where the database lives.
    pub(crate) data_dir: String,
    pub(crate) version: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct ControllerView {
    pub(crate) host: Option<String>,
    pub(crate) scheme: Scheme,
    pub(crate) pin_set: bool,
    /// An address and a PIN are both known.
    pub(crate) set_up: bool,
    /// The environment variables that pin parts of it.
    pub(crate) env: Vec<&'static str>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct NamesView {
    pub(crate) names: BTreeMap<String, String>,
    /// The environment variable that pins them, if one does.
    pub(crate) env: Option<&'static str>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct RestrictionsView {
    /// The utility followed; none when following is off.
    pub(crate) source: Option<Source>,
    pub(crate) env: Option<&'static str>,
    /// Every utility the api can read.
    pub(crate) sources: Vec<SourceInfo>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct ClockView {
    /// The zone the controller's clock is kept in; none when it is left alone.
    pub(crate) time_zone: Option<String>,
    pub(crate) env: Option<&'static str>,
}

fn pinned(what: &str, var: &str) -> String {
    format!("{what} is set by {var} in the environment, so it cannot be changed here")
}

/// A controller's address: a host name or IP, and a port if it needs one.
fn host(raw: &str) -> Result<String, String> {
    let ok = !raw.is_empty()
        && raw.len() <= 253
        && raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'));
    if ok {
        Ok(raw.to_string())
    } else {
        Err("the controller's address is a host name or IP address, such as 192.168.1.20".into())
    }
}

fn parse_names(raw: &str, var: &str) -> anyhow::Result<BTreeMap<String, String>> {
    serde_json::from_str(raw).with_context(|| format!("{var} is not a JSON object of names"))
}

fn name(raw: &str) -> anyhow::Result<Option<String>> {
    let name = raw.trim();
    if name.is_empty() {
        return Ok(None);
    }
    if name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        bail!("a name is 1 to {MAX_NAME} characters, with no control characters");
    }
    Ok(Some(name.to_string()))
}

fn zone_names(given: &BTreeMap<String, String>) -> anyhow::Result<BTreeMap<u16, String>> {
    let mut out = BTreeMap::new();
    for (key, raw) in given {
        let zone: u16 = key
            .trim()
            .parse()
            .ok()
            .filter(|z| (1..=MAX_ZONE).contains(z))
            .with_context(|| format!("{key} is not a zone: zones are 1 to {MAX_ZONE}"))?;
        if let Some(name) = name(raw)? {
            out.insert(zone, name);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(vars: &[(&str, &str)]) -> Env {
        let vars: BTreeMap<String, String> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Env::from(|name| vars.get(name).cloned()).unwrap()
    }

    #[test]
    fn the_time_zone_is_checked_and_the_environment_wins() {
        let mut store = Store::new(Saved::default(), Env::default());
        assert_eq!(store.time_zone(), None);
        assert!(store.with_time_zone(Some("Central")).is_err());
        let next = store.with_time_zone(Some("America/Chicago")).unwrap();
        store.keep(next);
        assert_eq!(store.time_zone().as_deref(), Some("America/Chicago"));
        assert_eq!(store.with_time_zone(None).unwrap().time_zone, None);

        let pinned = Store::new(store.saved.clone(), env(&[("TIME_ZONE", "off")]));
        assert_eq!(pinned.time_zone(), None);
        assert!(pinned.with_time_zone(Some("America/Chicago")).is_err());
        assert_eq!(pinned.view(Path::new("/data")).clock.env, Some("TIME_ZONE"));
    }

    fn change(host: Option<&str>, pin: Option<&str>) -> ConnectionChange {
        ConnectionChange {
            host: host.map(Into::into),
            pin: pin.map(Into::into),
            scheme: None,
        }
    }

    #[test]
    fn a_new_install_has_no_controller_until_one_is_kept() {
        let mut store = Store::new(Saved::default(), Env::default());
        assert!(store.connection().is_none());
        assert!(!store.view(Path::new("/data")).controller.set_up);
        assert!(
            store
                .with_connection(&change(Some("10.0.0.5"), None))
                .is_err()
        );

        let c = store
            .with_connection(&change(Some(" 10.0.0.5 "), Some("1234")))
            .unwrap();
        assert_eq!(c.url(), "https://10.0.0.5/stick");
        let next = store.with_kept_connection(c);
        store.keep(next);
        assert_eq!(store.connection().unwrap().host, "10.0.0.5");
        // A new address keeps the PIN already kept.
        let moved = store
            .with_connection(&change(Some("10.0.0.6"), None))
            .unwrap();
        assert_eq!(moved.pin, "1234");
    }

    #[test]
    fn the_environment_wins_and_cannot_be_changed_here() {
        let mut store = Store::new(
            Saved::default(),
            env(&[
                ("RAINBIRD_HOST", "192.168.1.20"),
                ("RAINBIRD_PASSWORD", "secret"),
                ("ZONE_NAMES", r#"{"1":"Front lawn"}"#),
                ("FOLLOW_RESTRICTIONS", "wtcpua"),
            ]),
        );
        let view = store.view(Path::new("/data"));
        assert!(view.controller.set_up);
        assert_eq!(view.controller.env, ["RAINBIRD_HOST", "RAINBIRD_PASSWORD"]);
        assert_eq!(view.zones.env, Some("ZONE_NAMES"));
        assert_eq!(view.restrictions.source, Some(Source::Wtcpua));
        let json = serde_json::to_string(&view).unwrap();
        assert!(!json.contains("secret"), "the PIN is never shown");

        assert!(
            store
                .with_connection(&change(Some("10.0.0.9"), None))
                .is_err()
        );
        assert!(store.with_connection(&change(None, Some("other"))).is_err());
        assert!(store.with_zone_names(&BTreeMap::new()).is_err());
        assert!(store.with_restrictions(None).is_err());
        // Pinned parts of a connection are not kept: the environment has them.
        let kept = store.with_kept_connection(Connection {
            host: "192.168.1.20".into(),
            pin: "secret".into(),
            scheme: Scheme::Https,
        });
        assert!(kept.host.is_none() && kept.pin.is_none());
        // Following is pinned off by none of it: the source stays.
        store.keep(kept);
        assert_eq!(store.restrictions(), Some(Source::Wtcpua));
    }

    #[test]
    fn names_are_checked_and_empty_ones_dropped() {
        let store = Store::new(Saved::default(), Env::default());
        let zones = BTreeMap::from([
            ("1".to_string(), " Front lawn ".to_string()),
            ("2".to_string(), "  ".to_string()),
        ]);
        let next = store.with_zone_names(&zones).unwrap();
        assert_eq!(
            next.zone_names,
            BTreeMap::from([(1, "Front lawn".to_string())])
        );
        let bad = BTreeMap::from([("99".to_string(), "Far".to_string())]);
        assert!(store.with_zone_names(&bad).is_err());
        assert!(host("rain bird").is_err());
        assert!(host("controller.lan:8443").is_ok());
    }

    #[test]
    fn the_environment_reads_its_variables() {
        assert!(Env::from(|n| (n == "RAINBIRD_SCHEME").then(|| "ftp".into())).is_err());
        assert!(Env::from(|n| (n == "FOLLOW_RESTRICTIONS").then(|| "acme".into())).is_err());
        assert!(Env::from(|n| (n == "TIME_ZONE").then(|| "Central".into())).is_err());
        let off = Env::from(|n| (n == "FOLLOW_RESTRICTIONS").then(|| "off".into())).unwrap();
        assert_eq!(off.restrictions, Some(None));
        let blank = Env::from(|n| (n == "ZONE_NAMES").then(|| " ".into())).unwrap();
        assert!(blank.zone_names.is_none());
    }

    #[test]
    fn the_old_file_reads_and_a_broken_one_stops_the_api() {
        let dir = std::env::temp_dir().join(format!("rainbird-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let _ = std::fs::remove_file(&path);
        assert!(Saved::read_file(&path).unwrap().is_none());
        std::fs::write(
            &path,
            r#"{"zone_names":{"1":"Front"},"program_names":{"A":"Morning"},"restrictions":"wtcpua"}"#,
        )
        .unwrap();
        let saved = Saved::read_file(&path).unwrap().unwrap();
        assert_eq!(saved.zone_names[&1], "Front");
        assert_eq!(saved.program_names[&'A'], "Morning");
        assert_eq!(saved.restrictions, Some(Source::Wtcpua));
        std::fs::write(&path, "{ nope").unwrap();
        assert!(Saved::read_file(&path).is_err());
    }
}
