//! A controller for tests: an ESP-TM2 with four zones, which answers the
//! sealed local API on a port of its own and remembers what it was told.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::routing::post;

use super::*;
use crate::schedule::{self, ProgramChange, ZoneMinutes};

const PIN: &str = "123456";
/// The zones wired to it.
pub(crate) const WIRED: [u16; 4] = [1, 2, 3, 4];

/// What the controller holds.
pub(crate) struct Held {
    pub(crate) running: Option<u16>,
    /// The minutes the running zone was started for.
    pub(crate) minutes: u8,
    pub(crate) rain_delay: u16,
    /// Schedule pages by number, the settings page among them.
    pub(crate) pages: BTreeMap<u8, Vec<u8>>,
}

#[derive(Clone)]
pub(crate) struct Fake {
    held: Arc<Mutex<Held>>,
    /// "127.0.0.1:40123".
    pub(crate) host: String,
}

impl Fake {
    /// Starts answering. Program A waters zone 1 on Mondays at 06:00 for ten
    /// minutes; B and C are empty.
    pub(crate) async fn start() -> Self {
        let blank = schedule::blank();
        let monday = ProgramChange {
            weekdays: vec!["mon".into()],
            starts: vec!["06:00".into()],
            run_times: vec![ZoneMinutes {
                zone: 1,
                minutes: 10,
            }],
            ..ProgramChange::default()
        };
        let plan = schedule::plan(&monday, &WIRED).expect("a run it can hold");
        let set = blank.with(0, &plan);

        // Delay between zones, rain delay, and the rain sensor obeyed.
        let mut pages = BTreeMap::from([(schedule::GLOBAL_PAGE, vec![0, 0, 0, 0])]);
        for p in 0..schedule::PROGRAMS {
            pages.insert(schedule::info_page(p), set.info[p].encode());
            pages.insert(
                schedule::starts_page(p),
                schedule::encode_starts(&set.starts[p]),
            );
        }
        for pair in 0..schedule::PAIRS {
            pages.insert(schedule::run_page(pair), set.runs_page(pair));
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a free port");
        let fake = Self {
            held: Arc::new(Mutex::new(Held {
                running: None,
                minutes: 0,
                rain_delay: 0,
                pages,
            })),
            host: listener.local_addr().expect("bound").to_string(),
        };
        let app = Router::new()
            .route("/stick", post(stick))
            .with_state(fake.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        fake
    }

    pub(crate) fn connection(&self) -> crate::settings::Connection {
        crate::settings::Connection {
            host: self.host.clone(),
            pin: PIN.into(),
            scheme: crate::settings::Scheme::Http,
        }
    }

    pub(crate) fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().expect("no test panicked holding it")
    }

    /// The reply to one frame, both as hex.
    fn answer(&self, frame: &str) -> String {
        let byte = |at: usize| u8::from_str_radix(&frame[at..at + 2], 16).expect("hex");
        let mut held = self.held();
        match &frame[..2] {
            "02" => "82010A020A".into(),
            // 06:00:00 on 1 June 2026, a Monday.
            "10" => "90060000".into(),
            "12" => "920167EA".into(),
            "03" => format!("8300{}", mask(&WIRED)),
            "3F" => format!("BF00{}", mask(held.running.as_slice())),
            "3E" => "BE00".into(),
            "36" => format!("B6{:04X}", held.rain_delay),
            "37" => {
                held.rain_delay = u16::from_be_bytes([byte(2), byte(4)]);
                "0137".into()
            }
            "39" => {
                held.running = Some(u16::from_be_bytes([byte(2), byte(4)]));
                held.minutes = byte(6);
                "0139".into()
            }
            "40" => {
                held.running = None;
                "0140".into()
            }
            "20" => {
                let page: String = held.pages[&byte(4)]
                    .iter()
                    .map(|b| format!("{b:02X}"))
                    .collect();
                format!("A000{}{page}", &frame[4..6])
            }
            "21" => {
                let body = (6..frame.len()).step_by(2).map(byte).collect();
                held.pages.insert(byte(4), body);
                "0121".into()
            }
            // Refused: an unknown command.
            command => format!("00{command}01"),
        }
    }
}

/// Zones as the controller's 32-zone mask, lowest bit first in each byte.
fn mask(zones: &[u16]) -> String {
    let bits = zones.iter().fold(0u32, |bits, z| bits | 1 << (z - 1));
    bits.to_le_bytes()
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect()
}

async fn stick(State(fake): State<Fake>, body: Bytes) -> Vec<u8> {
    let key: [u8; 32] = Sha256::digest(PIN.as_bytes()).into();
    let plain = open(&body, &key).expect("sealed under the PIN");
    let text = String::from_utf8(plain).expect("UTF-8");
    let request: Value = serde_json::from_str(text.trim_end_matches('\0')).expect("JSON");
    let frame = request["params"]["data"].as_str().expect("a frame");
    let reply = json!({
        "jsonrpc": "2.0",
        "id": request["id"],
        "result": { "data": fake.answer(frame) },
    });
    seal(reply.to_string().as_bytes(), &key)
}
