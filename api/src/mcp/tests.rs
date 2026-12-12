use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::controller::fake::Fake;
use crate::db::{Check, Db};
use crate::restrictions::Site;
use crate::settings::{Env, Saved, Store};
use crate::sprinklers::Sprinklers;

#[test]
fn initialize_offers_a_version_it_speaks() {
    assert_eq!(
        initialize(&json!({ "protocolVersion": "2025-06-18" }))["protocolVersion"],
        "2025-06-18"
    );
    assert_eq!(
        initialize(&json!({ "protocolVersion": "1999-01-01" }))["protocolVersion"],
        SESSIONED[0]
    );
}

#[test]
fn stateless_requests_must_agree_with_their_header() {
    let meta = json!({ "_meta": { VERSION_META: STATELESS } });
    let mut h = HeaderMap::new();
    assert_eq!(
        revision(&h, "tools/list", &meta).unwrap_err().0,
        HEADER_MISMATCH
    );
    h.insert("mcp-protocol-version", HeaderValue::from_static(STATELESS));
    assert!(revision(&h, "tools/list", &meta).unwrap());
    assert!(!revision(&HeaderMap::new(), "initialize", &json!({})).unwrap());
}

#[test]
fn every_tool_has_a_schema_and_all_four_hints() {
    for tool in tools().as_array().unwrap() {
        let name = &tool["name"];
        assert!(tool["inputSchema"]["type"] == "object", "{name}");
        let hints = &tool["annotations"];
        for hint in [
            "readOnlyHint",
            "destructiveHint",
            "idempotentHint",
            "openWorldHint",
        ] {
            assert!(hints[hint].is_boolean(), "{name} does not say {hint}");
        }
        if hints["readOnlyHint"] == true {
            assert_eq!(hints["destructiveHint"], false, "{name}");
            assert_eq!(hints["idempotentHint"], true, "{name}");
        }
    }
}

/// The server as an agent meets it, with a controller behind it.
struct Agent {
    state: AppState,
    db: Db,
    controller: Fake,
}

impl Agent {
    async fn new() -> Self {
        let controller = Fake::start().await;
        let connection = controller.connection();
        let saved = Saved {
            host: Some(connection.host),
            pin: Some(connection.pin),
            scheme: Some(connection.scheme),
            ..Saved::default()
        };
        let db = Db::memory().await;
        let state = Sprinklers::new(
            db.clone(),
            Store::new(saved, Env::default()),
            PathBuf::new(),
            Site::new().unwrap(),
        )
        .unwrap();
        Self {
            state: Arc::new(state),
            db,
            controller,
        }
    }

    /// The whole answer to a `tools/call`, through the JSON-RPC handler.
    async fn send(&self, tool: &str, arguments: Value) -> Value {
        let body = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": tool, "arguments": arguments },
        });
        let response = rpc(
            State(self.state.clone()),
            HeaderMap::new(),
            Bytes::from(body.to_string()),
        )
        .await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    /// What a tool that worked answers.
    async fn call(&self, tool: &str, arguments: Value) -> Value {
        let mut reply = self.send(tool, arguments).await;
        assert_eq!(reply["result"]["isError"], false, "{tool}: {reply}");
        reply["result"]["structuredContent"].take()
    }

    /// Why a tool refused.
    async fn refused(&self, tool: &str, arguments: Value) -> String {
        let reply = self.send(tool, arguments).await;
        assert_eq!(reply["result"]["isError"], true, "{tool}: {reply}");
        reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string()
    }

    /// Wait for the controller to have every change.
    async fn synced(&self) {
        for _ in 0..500 {
            if self.call("schedules", json!({})).await["sync"]["state"] == "synced" {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the controller never caught up");
    }
}

/// The schedule of that name, as `schedules` answers it.
fn schedule<'a>(answer: &'a Value, name: &str) -> &'a Value {
    answer["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == name)
        .unwrap_or_else(|| panic!("no schedule {name} in {answer}"))
}

fn run_names(schedule: &Value) -> Vec<&str> {
    schedule["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn every_tool_listed_is_answered() {
    // With no controller set up, each still has to be one `call` knows.
    let state = Sprinklers::new(
        Db::memory().await,
        Store::new(Saved::default(), Env::default()),
        PathBuf::new(),
        Site::new().unwrap(),
    )
    .unwrap();
    let state: AppState = Arc::new(state);
    let tools = tools();
    let names: BTreeSet<&str> = tools
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 16);
    for name in names {
        if let Err((_, why)) = call(&state, &json!({ "name": name })).await {
            assert!(!why.contains("there is no tool"), "{why}");
        }
    }
    let (code, _) = call(&state, &json!({ "name": "mow_lawn" }))
        .await
        .unwrap_err();
    assert_eq!(code, INVALID_PARAMS);
}

#[tokio::test]
async fn status_reads_the_controller() {
    let agent = Agent::new().await;
    let status = agent.call("status", json!({})).await;
    assert_eq!(status["model"], "ESP-TM2");
    assert_eq!(status["zones"].as_array().unwrap().len(), 4);
    assert_eq!(status["running"], json!([]));
    assert_eq!(status["rain_sensor_enabled"], true);
    assert_eq!(status["rain_delay_days"], 0);
}

#[tokio::test]
async fn start_zone_waters_and_stop_watering_stops() {
    let agent = Agent::new().await;
    let status = agent
        .call("start_zone", json!({ "zone": 3, "minutes": 7 }))
        .await;
    assert_eq!(status["running"], json!([3]));
    assert_eq!(agent.controller.held().running, Some(3));
    assert_eq!(agent.controller.held().minutes, 7);

    let status = agent.call("stop_watering", json!({})).await;
    assert_eq!(status["running"], json!([]));
    assert_eq!(agent.controller.held().running, None);
}

#[tokio::test]
async fn start_zone_refuses_what_the_page_would() {
    let agent = Agent::new().await;
    let why = agent
        .refused("start_zone", json!({ "zone": 9, "minutes": 5 }))
        .await;
    assert!(why.contains("zone 9 is not wired"), "{why}");
    // 256 minutes must not wrap round to none.
    for minutes in [0, 181, 256, 261] {
        let why = agent
            .refused("start_zone", json!({ "zone": 1, "minutes": minutes }))
            .await;
        assert!(why.contains("minutes must be"), "{why}");
    }
    let reply = agent.send("start_zone", json!({ "zone": 1 })).await;
    assert_eq!(reply["error"]["code"], INVALID_PARAMS);
    assert_eq!(agent.controller.held().running, None);
}

#[tokio::test]
async fn set_rain_delay_pauses_and_resumes() {
    let agent = Agent::new().await;
    let status = agent.call("set_rain_delay", json!({ "days": 3 })).await;
    assert_eq!(status["rain_delay_days"], 3);
    assert_eq!(agent.controller.held().rain_delay, 3);
    agent.refused("set_rain_delay", json!({ "days": 15 })).await;
    assert_eq!(agent.controller.held().rain_delay, 3);
    let status = agent.call("set_rain_delay", json!({ "days": 0 })).await;
    assert_eq!(status["rain_delay_days"], 0);
}

#[tokio::test]
async fn set_rain_sensor_reaches_the_controller() {
    let agent = Agent::new().await;
    agent.synced().await;
    let sensor = || agent.controller.held().pages[&schedule::GLOBAL_PAGE][3];
    assert_eq!(sensor(), 0);
    let status = agent
        .call("set_rain_sensor", json!({ "enabled": false }))
        .await;
    assert_eq!(status["rain_sensor_enabled"], false);
    agent.synced().await;
    assert_eq!(sensor(), 1);
}

#[tokio::test]
async fn rename_zone_names_it_and_an_empty_name_undoes_it() {
    let agent = Agent::new().await;
    let status = agent
        .call("rename_zone", json!({ "zone": 2, "name": "Roses" }))
        .await;
    assert_eq!(status["zones"][1]["name"], "Roses");
    let status = agent
        .call("rename_zone", json!({ "zone": 2, "name": "" }))
        .await;
    assert_eq!(status["zones"][1]["name"], "Zone 2");
    agent
        .refused("rename_zone", json!({ "zone": 9, "name": "Pond" }))
        .await;
}

#[tokio::test]
async fn schedules_are_added_changed_used_and_deleted() {
    let agent = Agent::new().await;
    // What the controller held is the schedule in use from the start.
    let all = agent.call("schedules", json!({})).await;
    let first = &all["schedules"][0];
    assert_eq!(first["in_use"], true);
    assert_eq!(first["runs"][0]["starts"], json!(["06:00"]));
    let first_name = first["name"].as_str().unwrap().to_string();

    let all = agent
        .call(
            "add_schedule",
            json!({ "name": "Dry spell", "copy_of": first["id"] }),
        )
        .await;
    let copy = schedule(&all, "Dry spell");
    assert_eq!(copy["in_use"], false);
    assert_eq!(run_names(copy), run_names(first));

    let all = agent
        .call(
            "change_schedule",
            json!({ "schedule": "Dry spell", "name": "Drought", "rule": "stage-2" }),
        )
        .await;
    assert_eq!(schedule(&all, "Drought")["rule"], "stage-2");
    let all = agent
        .call(
            "change_schedule",
            json!({ "schedule": "Drought", "rule": null }),
        )
        .await;
    assert!(schedule(&all, "Drought").get("rule").is_none());

    let all = agent
        .call("use_schedule", json!({ "schedule": "Drought" }))
        .await;
    assert_eq!(schedule(&all, "Drought")["in_use"], true);
    assert_eq!(schedule(&all, &first_name)["in_use"], false);

    let why = agent
        .refused("delete_schedule", json!({ "schedule": "Drought" }))
        .await;
    assert!(why.contains("is in use"), "{why}");
    let all = agent
        .call("delete_schedule", json!({ "schedule": first_name }))
        .await;
    assert_eq!(all["schedules"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn runs_are_added_set_and_deleted() {
    let agent = Agent::new().await;
    let all = agent
        .call(
            "add_run",
            json!({
                "name": "Evening",
                "weekdays": ["tue", "fri"],
                "starts": ["19:30"],
                "run_times": [{ "zone": 2, "minutes": 12 }, { "zone": 4, "minutes": 8 }],
            }),
        )
        .await;
    let runs = all["schedules"][0]["runs"].as_array().unwrap();
    let evening = runs.iter().find(|r| r["name"] == "Evening").unwrap();
    assert_eq!(evening["minutes_per_start"], 20);
    let id = evening["id"].clone();

    // A set run is replaced whole: the zone left out is gone.
    let all = agent
        .call(
            "set_run",
            json!({
                "run": id,
                "frequency": "every_n_days",
                "every_days": 3,
                "starts": ["20:00"],
                "run_times": [{ "zone": 2, "minutes": 5 }],
            }),
        )
        .await;
    let runs = all["schedules"][0]["runs"].as_array().unwrap();
    let evening = runs.iter().find(|r| r["id"] == id).unwrap();
    assert_eq!(evening["name"], "Evening");
    assert_eq!(evening["every_days"], 3);
    assert_eq!(evening["starts"], json!(["20:00"]));
    assert_eq!(evening["run_times"].as_array().unwrap().len(), 1);

    let all = agent.call("delete_run", json!({ "run": "Evening" })).await;
    assert!(!run_names(&all["schedules"][0]).contains(&"Evening"));
    let why = agent.refused("delete_run", json!({ "run": id })).await;
    assert!(why.contains("there is no run"), "{why}");
}

#[tokio::test]
async fn set_run_needs_a_run_and_known_fields() {
    let agent = Agent::new().await;
    for arguments in [
        json!({ "starts": [], "run_times": [] }),
        json!({ "run": 1, "starts": [], "run_times": [], "litres": 4 }),
    ] {
        let reply = agent.send("set_run", arguments).await;
        assert_eq!(reply["error"]["code"], INVALID_PARAMS, "{reply}");
    }
}

#[tokio::test]
async fn restrictions_answers_the_last_check() {
    let agent = Agent::new().await;
    agent
        .db
        .record_check(&Check {
            checked_at: 1_780_000_000,
            stage: Some(2),
            ..Check::default()
        })
        .await
        .unwrap();
    let restrictions = agent.call("restrictions", json!({})).await;
    assert_eq!(restrictions["following"], false);
    assert_eq!(restrictions["stage"], 2);
    assert_eq!(restrictions["rule"], "stage-2");
    assert_eq!(restrictions["checked_at"], 1_780_000_000);
}

#[tokio::test]
async fn check_restrictions_needs_a_utility_to_follow() {
    let agent = Agent::new().await;
    let why = agent.refused("check_restrictions", json!({})).await;
    assert!(why.contains("choose a water utility"), "{why}");
}
