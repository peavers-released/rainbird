//! The sprinklers for agents: an MCP server at `/api/mcp`.
//!
//! Hand-written: Streamable HTTP answered with JSON only, no
//! event stream and no sessions. It speaks the stateless revision
//! (2026-07-28: `server/discover`, the version in every request's `_meta`) and
//! the `initialize` revisions before it. Every tool calls the same function a
//! page does (sprinklers.rs), so an agent and the dashboard cannot disagree.
//! No sign-in, like the dashboard: it is reachable only on the home network,
//! and `same_origin` (main.rs) keeps browser pages from driving it.

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde_json::{Value, json};

use serde::Serialize;

use crate::AppState;
use crate::profiles::MAX_NAME;
use crate::restrictions;
use crate::schedule::{self, MAX_CYCLE_DAYS, MAX_RUN_MINUTES};
use crate::sprinklers::{MAX_DELAY_DAYS, MAX_MINUTES, ProgramBody};

const STATELESS: &str = "2026-07-28";
const SESSIONED: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];
const VERSION_META: &str = "io.modelcontextprotocol/protocolVersion";

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const HEADER_MISMATCH: i64 = -32020;
const UNSUPPORTED_VERSION: i64 = -32022;

const INSTRUCTIONS: &str = "\
A Rain Bird sprinkler controller: one controller, its zones numbered from 1, each with a name.

- `status` reads it: every zone and whether it is watering now, the rain sensor, and any rain delay. Readings can be up to five seconds old.
- `start_zone` waters one zone now for a number of minutes, then the controller stops it by itself. The controller waters one zone at a time, so starting a zone stops whatever was running.
- `stop_watering` stops all watering at once, manual or scheduled.
- `set_rain_delay` pauses scheduled watering for a number of days (0 resumes it). Watering a zone by hand still works while paused.
- `rain_sensor_active` true means the sensor reports rain. Scheduled runs are skipped while it does only if `rain_sensor_enabled` is true; `set_rain_sensor` obeys the sensor (true) or ignores it (false).
- `rename_zone` names a zone; an empty name goes back to its number.
- Watering is set up as schedules and runs. A run is when to water and for how long: the days it waters on (weekdays, every N days, or odd or even days of the month), up to four start times, and minutes for each zone. At each start the controller waters the run's zones one at a time, in zone order, so one start takes `minutes_per_start`. A schedule is a named set of runs, such as one per stage of a water restriction. Exactly one schedule is in use (`in_use`): its runs water, and every other schedule's wait.
- `schedules` reads every schedule with its runs, each run with a number (`id`). `add_schedule` makes one, empty or a copy of another's runs; `change_schedule` renames one or sets the water restriction rule it is for; `use_schedule` puts one in use; `delete_schedule` deletes one that is not in use, with its runs.
- `add_run` adds a run to a schedule (the one in use unless you name another). `set_run` replaces one with what you send: read `schedules` first and send it whole; zones you leave out are taken out of it. `delete_run` removes one. Name a run by its `id`; a name works too, and means the run in the schedule in use when two schedules have one of that name.
- The controller holds three runs at a time. The app loads the ones in use into its slots (`slot` A, B or C) ahead of their starts and takes them out after, so a schedule can have any number of runs as long as no more than three water within the same hour or so. A change that would break that is refused with the reason.
- Every change is kept by the app at once and reaches the controller in the background, usually within a minute: `schedules` shows `sync` and each run's `pending` until it has.
- `restrictions` reads the water restrictions of the utility chosen in Settings, as last checked: the stage in force, the rule it calls for (`rule`, `rule_label`), the schedule set for that rule (`profile`), and the schedule last put in use for it (`applied`). The api reads the stage every three hours and, when the stage calls for a different rule, puts the schedule set for it in use. A schedule chosen by hand stays until then. `check_restrictions` checks now.

Start, stop or pause watering, add, change or delete a run or a schedule, change the rain sensor, or put a schedule in use only when the user asks you to. The controller serves one client at a time: if it says it is busy (the Rain Bird app is open), wait a moment and try again.";

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/api/mcp", post(rpc).get(no_stream).delete(no_stream))
}

/// No event stream to open and no session to end.
async fn no_stream() -> Response {
    (
        StatusCode::METHOD_NOT_ALLOWED,
        [(header::ALLOW, HeaderValue::from_static("POST"))],
    )
        .into_response()
}

async fn rpc(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    let msg: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => return failure(Value::Null, PARSE_ERROR, "the body is not JSON", None),
    };
    if msg.is_array() {
        return failure(
            Value::Null,
            INVALID_REQUEST,
            "send one message per request",
            None,
        );
    }
    let Some(method) = msg.get("method").and_then(Value::as_str) else {
        return StatusCode::ACCEPTED.into_response();
    };
    let Some(id) = msg.get("id").cloned() else {
        // A notification (`notifications/initialized`, a cancellation).
        return StatusCode::ACCEPTED.into_response();
    };
    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));

    let stateless = match revision(&headers, method, &params) {
        Ok(stateless) => stateless,
        Err((code, message, data)) => return failure(id, code, &message, data),
    };
    let answer = match method {
        "initialize" => Ok(initialize(&params)),
        "server/discover" => Ok(discover()),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => call(&state, &params).await,
        _ => Err((METHOD_NOT_FOUND, format!("there is no method {method}"))),
    };
    match answer {
        Ok(mut result) => {
            if stateless {
                result["resultType"] = json!("complete");
            }
            Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response()
        }
        Err((METHOD_NOT_FOUND, message)) if stateless => {
            let mut res = failure(id, METHOD_NOT_FOUND, &message, None);
            *res.status_mut() = StatusCode::NOT_FOUND;
            res
        }
        Err((code, message)) => failure(id, code, &message, None),
    }
}

/// Whether this request is the stateless revision's, checked against its
/// headers: its version in `_meta` must agree with `MCP-Protocol-Version`.
fn revision(
    headers: &HeaderMap,
    method: &str,
    params: &Value,
) -> Result<bool, (i64, String, Option<Value>)> {
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let in_meta = params
        .get("_meta")
        .and_then(|m| m.get(VERSION_META))
        .and_then(Value::as_str);
    let in_header = header("mcp-protocol-version");
    if in_meta.is_none() && in_header != Some(STATELESS) {
        return match in_header {
            Some(v) if method != "initialize" && !SESSIONED.contains(&v) => Err((
                INVALID_REQUEST,
                format!("MCP-Protocol-Version {v} is not one this server speaks"),
                Some(supported(v)),
            )),
            _ => Ok(false),
        };
    }
    let Some(version) = in_meta else {
        return Err((
            HEADER_MISMATCH,
            format!("MCP-Protocol-Version is {STATELESS} but _meta names no version"),
            None,
        ));
    };
    if version != STATELESS {
        return Err((
            UNSUPPORTED_VERSION,
            format!("protocol version {version} is not one this server speaks"),
            Some(supported(version)),
        ));
    }
    if in_header != Some(version) {
        return Err((
            HEADER_MISMATCH,
            "MCP-Protocol-Version does not match _meta".into(),
            None,
        ));
    }
    if header("mcp-method").is_some_and(|m| m != method) {
        return Err((
            HEADER_MISMATCH,
            "Mcp-Method does not match the method".into(),
            None,
        ));
    }
    let name = params.get("name").and_then(Value::as_str);
    if header("mcp-name").is_some_and(|n| Some(n) != name) {
        return Err((
            HEADER_MISMATCH,
            "Mcp-Name does not match params.name".into(),
            None,
        ));
    }
    Ok(true)
}

fn supported(requested: &str) -> Value {
    let mut all = vec![STATELESS];
    all.extend_from_slice(SESSIONED);
    json!({ "supported": all, "requested": requested })
}

fn server_info() -> Value {
    json!({ "name": "rainbird", "title": "Rain Bird sprinklers", "version": env!("CARGO_PKG_VERSION") })
}

fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let version = asked
        .filter(|v| SESSIONED.contains(v))
        .unwrap_or(SESSIONED[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": server_info(),
        "instructions": INSTRUCTIONS,
    })
}

fn discover() -> Value {
    let mut versions = vec![STATELESS];
    versions.extend_from_slice(SESSIONED);
    json!({
        "supportedVersions": versions,
        "capabilities": { "tools": {} },
        "instructions": INSTRUCTIONS,
        "ttlMs": 3_600_000,
        "cacheScope": "private",
        "_meta": { "io.modelcontextprotocol/serverInfo": server_info() },
    })
}

/// Every tool, with its schema and MCP's hints about what it changes.
fn tools() -> Value {
    let nothing = json!({ "type": "object", "properties": {}, "additionalProperties": false });
    // One run, whole: what `set_run` sets.
    let program = json!({
        "type": "object",
        "properties": {
            "frequency": {
                "type": "string",
                "enum": ["weekdays", "every_n_days", "odd_days", "even_days"],
                "default": "weekdays",
                "description": "Which days it waters on: the weekdays listed, every `every_days` days, or the odd or even days of the month.",
            },
            "weekdays": {
                "type": "array",
                "items": { "type": "string", "enum": ["sun", "mon", "tue", "wed", "thu", "fri", "sat"] },
                "uniqueItems": true,
                "description": "The days it waters on, for frequency weekdays only.",
            },
            "every_days": { "type": "integer", "minimum": 1, "maximum": MAX_CYCLE_DAYS, "description": "The interval, for frequency every_n_days only." },
            "starts": {
                "type": "array",
                "items": { "type": "string", "pattern": "^([01]?[0-9]|2[0-3]):[0-5][0-9]$" },
                "maxItems": schedule::STARTS,
                "uniqueItems": true,
                "description": "Start times, 24-hour HH:MM. Each start waters every zone in the run once.",
            },
            "run_times": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "zone": { "type": "integer", "minimum": 1, "description": "The zone number, as `status` lists it." },
                        "minutes": { "type": "integer", "minimum": 0, "maximum": MAX_RUN_MINUTES, "description": "Minutes per start." },
                    },
                    "required": ["zone", "minutes"],
                    "additionalProperties": false,
                },
                "description": "Minutes per start for each zone the run waters.",
            },
        },
        "required": ["starts", "run_times"],
        "additionalProperties": false,
    });
    let schedule_name = json!({ "type": "string", "minLength": 1, "maxLength": MAX_NAME, "description": "The schedule's name." });
    let schedule_ref = json!({ "type": ["integer", "string"], "description": "The schedule's `id` or its name, as `schedules` lists them." });
    let which = json!({ "type": ["integer", "string"], "description": "The run's `id` or its name, as `schedules` lists them." });
    let run_name = json!({ "type": "string", "minLength": 1, "maxLength": MAX_NAME, "description": "The run's name: words, not a number or a single letter." });
    let rules: Vec<&str> = restrictions::RULES.iter().map(|(key, _)| *key).collect();
    let fields = |extra: Value, required: &[&str]| {
        let mut properties = program["properties"].clone();
        if let (Some(map), Some(more)) = (properties.as_object_mut(), extra.as_object()) {
            for (k, v) in more {
                map.insert(k.clone(), v.clone());
            }
        }
        json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        })
    };
    json!([
        {
            "name": "status",
            "title": "Sprinkler status",
            "description": "Every zone and whether it is watering now, the rain sensor, and the rain delay.",
            "inputSchema": nothing,
            "annotations": { "title": "Sprinkler status", "readOnlyHint": true, "openWorldHint": false },
        },
        {
            "name": "start_zone",
            "title": "Water a zone",
            "description": "Water one zone now for a number of minutes. Stops whatever else was running.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "zone": { "type": "integer", "minimum": 1, "description": "The zone number, as `status` lists it." },
                    "minutes": { "type": "integer", "minimum": 1, "maximum": MAX_MINUTES, "description": "How long to water." },
                },
                "required": ["zone", "minutes"],
                "additionalProperties": false,
            },
            "annotations": { "title": "Water a zone", "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false },
        },
        {
            "name": "stop_watering",
            "title": "Stop watering",
            "description": "Stop all watering now, manual or scheduled.",
            "inputSchema": nothing,
            "annotations": { "title": "Stop watering", "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
        },
        {
            "name": "set_rain_delay",
            "title": "Pause watering",
            "description": "Pause scheduled watering for a number of days. 0 resumes it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "days": { "type": "integer", "minimum": 0, "maximum": MAX_DELAY_DAYS, "description": "Days to pause scheduled watering for." },
                },
                "required": ["days"],
                "additionalProperties": false,
            },
            "annotations": { "title": "Pause watering", "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
        },
        {
            "name": "rename_zone",
            "title": "Rename a zone",
            "description": "Give a zone a name. An empty name goes back to its number.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "zone": { "type": "integer", "minimum": 1, "description": "The zone number, as `status` lists it." },
                    "name": { "type": "string", "maxLength": MAX_NAME, "description": "The new name." },
                },
                "required": ["zone", "name"],
                "additionalProperties": false,
            },
            "annotations": { "title": "Rename a zone", "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
        },
        {
            "name": "schedules",
            "title": "Schedules and runs",
            "description": "Every schedule with its runs, and which schedule is in use (`in_use`). Each run has its id, name, days, start times and minutes per zone, and the controller slot that holds it now (`slot`). `rules` lists the water restriction rules a schedule can be for. `sync` says whether the controller has every change yet (synced, pending or failing, with the error), each run's `pending` whether it waits for its change, `drift` lists runs someone changed at the controller that the app's replaced, and `clash` says when more runs water at once than the controller holds.",
            "inputSchema": nothing,
            "annotations": { "title": "Schedules and runs", "readOnlyHint": true, "openWorldHint": false },
        },
        {
            "name": "add_schedule",
            "title": "Add a schedule",
            "description": "Add a schedule: empty, or with a copy of every run in `copy_of`. It is not in use until `use_schedule` puts it in use.",
            "inputSchema": {
                "type": "object",
                "properties": { "name": schedule_name, "copy_of": schedule_ref },
                "required": ["name"],
                "additionalProperties": false,
            },
            "annotations": { "title": "Add a schedule", "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false },
        },
        {
            "name": "change_schedule",
            "title": "Rename a schedule or set its rule",
            "description": "Rename a schedule, or set the water restriction rule it is for: when the utility's stage calls for that rule, it goes in use. null clears the rule. A rule another schedule had moves to this one.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "schedule": schedule_ref,
                    "name": schedule_name,
                    "rule": { "type": ["string", "null"], "enum": rules.iter().map(|r| json!(r)).chain([Value::Null]).collect::<Vec<_>>(), "description": "The rule, as `schedules` lists them in `rules`, or null for none." },
                },
                "required": ["schedule"],
                "additionalProperties": false,
            },
            "annotations": { "title": "Rename a schedule or set its rule", "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
        },
        {
            "name": "use_schedule",
            "title": "Put a schedule in use",
            "description": "Put a schedule in use: its runs water and every other schedule's stop. The app keeps it at once and the controller gets it in the background: `schedules` shows when it has arrived.",
            "inputSchema": {
                "type": "object",
                "properties": { "schedule": schedule_ref },
                "required": ["schedule"],
                "additionalProperties": false,
            },
            "annotations": { "title": "Put a schedule in use", "readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": false },
        },
        {
            "name": "delete_schedule",
            "title": "Delete a schedule",
            "description": "Delete a schedule and its runs. The schedule in use cannot be deleted.",
            "inputSchema": {
                "type": "object",
                "properties": { "schedule": schedule_ref },
                "required": ["schedule"],
                "additionalProperties": false,
            },
            "annotations": { "title": "Delete a schedule", "readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": false },
        },
        {
            "name": "add_run",
            "title": "Add a run",
            "description": "Add a run to a schedule, the one in use unless `schedule` names another: a name, the days it waters on, its start times, and minutes per start for each zone. Refused if more runs would water at once than the controller holds.",
            "inputSchema": fields(json!({ "schedule": schedule_ref, "name": run_name }), &["name", "starts", "run_times"]),
            "annotations": { "title": "Add a run", "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false },
        },
        {
            "name": "set_run",
            "title": "Change a run",
            "description": "Replace one run: the days it waters on, its start times, and minutes per start for each zone, and its name if given. Zones left out are taken out of the run; no start times leaves it idle. The app keeps it at once and sends it to the controller in the background: `schedules` shows when it has arrived.",
            "inputSchema": fields(json!({ "run": which, "name": run_name }), &["run", "starts", "run_times"]),
            "annotations": { "title": "Change a run", "readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": false },
        },
        {
            "name": "delete_run",
            "title": "Delete a run",
            "description": "Delete a run from its schedule.",
            "inputSchema": {
                "type": "object",
                "properties": { "run": which },
                "required": ["run"],
                "additionalProperties": false,
            },
            "annotations": { "title": "Delete a run", "readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": false },
        },
        {
            "name": "set_rain_sensor",
            "title": "Obey or ignore the rain sensor",
            "description": "Obey the rain sensor (scheduled runs are skipped while it reports rain) or ignore it (they go ahead whatever it reports). Sent to the controller in the background; `status` shows `rain_sensor_pending` until it arrives.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "enabled": { "type": "boolean", "description": "true obeys the sensor, false ignores it." },
                },
                "required": ["enabled"],
                "additionalProperties": false,
            },
            "annotations": { "title": "Obey or ignore the rain sensor", "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
        },
        {
            "name": "restrictions",
            "title": "Water restrictions",
            "description": "The water utility's restriction stage as last checked, the rule it calls for, the schedule set for that rule, and the schedule last put in use for it.",
            "inputSchema": nothing,
            "annotations": { "title": "Water restrictions", "readOnlyHint": true, "openWorldHint": true },
        },
        {
            "name": "check_restrictions",
            "title": "Check the water restrictions",
            "description": "Read the restriction stage from the utility's website now and, if it calls for a different rule than the one last followed, put the schedule set for that rule in use.",
            "inputSchema": nothing,
            "annotations": { "title": "Check the water restrictions", "readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": true },
        },
    ])
}

async fn call(state: &AppState, params: &Value) -> Result<Value, (i64, String)> {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return Err((INVALID_PARAMS, "tools/call needs a name".into()));
    };
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let number = |key: &str| args.get(key).and_then(Value::as_u64);
    // Each tool answers with what it reads, or its refusal as the answer: a
    // controller that is busy or a zone that is not wired is for the agent
    // to read and adapt to, not a protocol error.
    match name {
        "schedules" => return Ok(outcome(state.schedules().await)),
        "add_run" | "set_run" => {
            let run = reference(&args, "run");
            let schedule = reference(&args, "schedule");
            let mut rest = args.clone();
            if let Some(map) = rest.as_object_mut() {
                map.remove("run");
                map.remove("schedule");
            }
            let body: ProgramBody = match serde_json::from_value(rest) {
                Ok(body) => body,
                Err(e) => return Err((INVALID_PARAMS, format!("{name}: {e}"))),
            };
            return Ok(match (name, run) {
                ("add_run", _) => outcome(state.create_program(schedule.as_deref(), body).await),
                (_, Some(run)) => outcome(state.set_program(&run, body).await),
                _ => return Err((INVALID_PARAMS, "set_run needs a run".into())),
            });
        }
        "delete_run" => {
            let Some(run) = reference(&args, "run") else {
                return Err((INVALID_PARAMS, "delete_run needs a run".into()));
            };
            return Ok(outcome(state.delete_program(&run).await));
        }
        "restrictions" => return Ok(answer(&state.restrictions().await)),
        "check_restrictions" => return Ok(outcome(state.check_restrictions().await)),
        "add_schedule" => {
            let Some(schedule) = args.get("name").and_then(Value::as_str) else {
                return Err((INVALID_PARAMS, "add_schedule needs a name".into()));
            };
            let copy_of = reference(&args, "copy_of");
            return Ok(outcome(
                state.create_schedule(schedule, copy_of.as_deref()).await,
            ));
        }
        "change_schedule" | "use_schedule" | "delete_schedule" => {
            let Some(schedule) = reference(&args, "schedule") else {
                return Err((INVALID_PARAMS, format!("{name} needs a schedule")));
            };
            return Ok(match name {
                "change_schedule" => {
                    let new_name = args.get("name").and_then(Value::as_str);
                    let rule = match args.get("rule") {
                        None => None,
                        Some(Value::Null) => Some(None),
                        Some(Value::String(r)) => Some(Some(r.as_str())),
                        Some(_) => {
                            return Err((INVALID_PARAMS, "rule is a string or null".into()));
                        }
                    };
                    outcome(state.update_schedule(&schedule, new_name, rule).await)
                }
                "use_schedule" => outcome(state.use_schedule(&schedule).await),
                _ => outcome(state.delete_schedule(&schedule).await),
            });
        }
        "rename_zone" => {
            let (Some(zone), Some(zone_name)) =
                (number("zone"), args.get("name").and_then(Value::as_str))
            else {
                return Err((INVALID_PARAMS, "rename_zone needs a zone and a name".into()));
            };
            return Ok(outcome(
                state
                    .rename_zone(u16::try_from(zone).unwrap_or(u16::MAX), zone_name)
                    .await,
            ));
        }
        _ => {}
    }
    let result = match name {
        "status" => state.status().await,
        "start_zone" => {
            let (Some(zone), Some(minutes)) = (number("zone"), number("minutes")) else {
                return Err((INVALID_PARAMS, "start_zone needs a zone and minutes".into()));
            };
            // Out of range saturates, so the same checks as the page refuse it.
            let zone = u16::try_from(zone).unwrap_or(u16::MAX);
            let minutes = u8::try_from(minutes).unwrap_or(u8::MAX);
            state.start(zone, minutes).await
        }
        "stop_watering" => state.stop().await,
        "set_rain_sensor" => {
            let Some(enabled) = args.get("enabled").and_then(Value::as_bool) else {
                return Err((INVALID_PARAMS, "set_rain_sensor needs enabled".into()));
            };
            state.set_rain_sensor(enabled).await
        }
        "set_rain_delay" => {
            let Some(days) = number("days") else {
                return Err((INVALID_PARAMS, "set_rain_delay needs days".into()));
            };
            state
                .set_rain_delay(u16::try_from(days).unwrap_or(u16::MAX))
                .await
        }
        _ => return Err((INVALID_PARAMS, format!("there is no tool {name}"))),
    };
    Ok(outcome(result))
}

/// A run or schedule an agent names: its id, or its name.
fn reference(args: &Value, key: &str) -> Option<String> {
    match args.get(key)? {
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) => Some(s.clone()),
        _ => None,
    }
}

fn outcome<T: Serialize>(result: Result<T, crate::sprinklers::Error>) -> Value {
    match result {
        Ok(value) => answer(&value),
        Err(e) => refusal(&e.to_string()),
    }
}

fn answer<T: Serialize>(value: &T) -> Value {
    let out = serde_json::to_value(value).unwrap_or(Value::Null);
    json!({
        "content": [{ "type": "text", "text": out.to_string() }],
        "structuredContent": out,
        "isError": false,
    })
}

fn refusal(message: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": message }], "isError": true })
}

fn failure(id: Value, code: i64, message: &str, data: Option<Value>) -> Response {
    let mut error = json!({ "code": code, "message": message });
    if let Some(data) = data {
        error["data"] = data;
    }
    let status = match code {
        PARSE_ERROR | INVALID_REQUEST | HEADER_MISMATCH | UNSUPPORTED_VERSION => {
            StatusCode::BAD_REQUEST
        }
        _ => StatusCode::OK,
    };
    (
        status,
        Json(json!({ "jsonrpc": "2.0", "id": id, "error": error })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn every_tool_has_a_schema_and_hints() {
        for tool in tools().as_array().unwrap() {
            assert!(tool["inputSchema"]["type"] == "object", "{}", tool["name"]);
            assert!(
                tool["annotations"]["readOnlyHint"].is_boolean(),
                "{}",
                tool["name"]
            );
        }
    }
}
