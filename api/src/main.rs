//! rainbird-api: the sprinkler controller's server.
//!
//! Reads and drives a Rain Bird controller over its local API, for the web
//! app (which proxies `/api/`) and for agents (`/api/mcp`). It is meant for a
//! home network and has no sign-in: anyone who can reach it can water the
//! garden, as they can from the Rain Bird app.

mod clock;
mod config;
mod controller;
mod db;
mod error;
mod mcp;
mod planner;
mod profiles;
mod restrictions;
mod schedule;
mod settings;
mod sip;
mod sprinklers;
mod worker;

use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;
use tower_http::trace::TraceLayer;

use crate::settings::{ConnectionChange, Source};
use crate::sprinklers::{Error, ProgramBody, Reached, Restrictions, Schedule, Sprinklers, Status};

/// How often the water restrictions are read: often enough that a stage
/// taking effect at midnight is followed before the 6 a.m. window.
const CHECK_EVERY: Duration = Duration::from_secs(3 * 60 * 60);
/// After a check that could not follow the stage.
const CHECK_AGAIN: Duration = Duration::from_secs(30 * 60);
/// Seconds within which a check counts as just made.
const JUST_CHECKED: u64 = 60;

pub(crate) type AppState = Arc<Sprinklers>;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "rainbird_api=info,tower_http=warn".into()),
        )
        .init();

    let config = config::Config::from_env()?;
    let db = db::Db::open(&config.data_dir).await?;
    db.import_files(&config.data_dir).await?;
    db.upgrade_profiles().await?;
    db.own_programs().await?;
    if std::env::var("PROGRAM_NAMES").is_ok_and(|v| !v.trim().is_empty()) {
        tracing::warn!(
            "PROGRAM_NAMES is no longer read: each program keeps its own name, set in the app"
        );
    }
    let store = settings::Store::new(db.settings().await?, config.env);
    let set_up = store.connection().map(|c| c.host);
    let state: AppState = Arc::new(Sprinklers::new(
        db,
        store,
        config.data_dir.clone(),
        restrictions::Site::new()?,
    )?);
    tokio::spawn(follow_restrictions(state.clone()));

    let listener = tokio::net::TcpListener::bind(("0.0.0.0", config.port)).await?;
    match set_up {
        Some(host) => {
            tracing::info!(port = config.port, controller = %host, data = %config.data_dir.display(), "listening")
        }
        None => {
            tracing::info!(port = config.port, data = %config.data_dir.display(), "listening; no controller yet, set one up in Settings")
        }
    }
    axum::serve(listener, app(state))
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

/// Check the water restrictions while they are followed: soon after start,
/// then every few hours, sooner after a check that could not follow them.
/// Switching following on in Settings wakes it at once.
async fn follow_restrictions(s: AppState) {
    tokio::time::sleep(Duration::from_secs(20)).await;
    loop {
        let wait = if s.following().is_some() {
            // Settings checks at once when following is switched on, and
            // wakes this loop too: one reading of the utility's site does.
            let last = s.restrictions().await;
            let just_checked = last.problem.is_none()
                && last
                    .checked_at
                    .is_some_and(|at| sprinklers::now().saturating_sub(at) < JUST_CHECKED);
            let followed = just_checked
                || s.check_restrictions()
                    .await
                    .is_ok_and(|r| r.problem.is_none());
            if followed { CHECK_EVERY } else { CHECK_AGAIN }
        } else {
            CHECK_EVERY
        };
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = s.wake.notified() => {}
        }
    }
}

fn app(state: AppState) -> Router {
    Router::new()
        // Liveness and readiness say only that this process serves: a
        // controller that is off or busy must not take the dashboard down.
        .route("/health/live", get(|| async { "ok" }))
        .route("/health/ready", get(|| async { "ok" }))
        .route("/api/status", get(status))
        .route("/api/zones/{zone}/start", post(start))
        .route("/api/zones/{zone}/name", put(rename_zone))
        .route("/api/stop", post(stop))
        .route("/api/rain-delay", put(rain_delay))
        .route("/api/rain-sensor", put(rain_sensor))
        .route("/api/schedules", get(schedules).post(create_schedule))
        .route(
            "/api/schedules/{schedule}",
            put(update_schedule).delete(delete_schedule),
        )
        .route("/api/schedules/{schedule}/use", post(use_schedule))
        .route("/api/schedules/{schedule}/runs", post(create_run))
        .route("/api/runs/{run}", put(set_run).delete(delete_run))
        .route("/api/drift/keep", post(keep_drift))
        .route("/api/drift/dismiss", post(dismiss_drift))
        .route("/api/restrictions", get(restrictions))
        .route("/api/restrictions/check", post(check_restrictions))
        .route("/api/settings", get(settings))
        .route("/api/settings/controller", put(set_controller))
        .route("/api/settings/controller/test", post(test_controller))
        .route("/api/settings/names", put(set_names))
        .route("/api/settings/restrictions", put(set_restrictions))
        .route("/api/settings/clock", put(set_clock))
        .merge(mcp::routes())
        .fallback(|| async { (StatusCode::NOT_FOUND, Json(json!({ "error": "not found" }))) })
        .layer(axum::middleware::from_fn(same_origin))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn status(State(s): State<AppState>) -> Result<Json<Status>, Error> {
    Ok(Json(s.status().await?))
}

#[derive(Deserialize)]
struct Run {
    minutes: u8,
}

async fn start(
    State(s): State<AppState>,
    Path(zone): Path<u16>,
    Json(run): Json<Run>,
) -> Result<Json<Status>, Error> {
    Ok(Json(s.start(zone, run.minutes).await?))
}

async fn stop(State(s): State<AppState>) -> Result<Json<Status>, Error> {
    Ok(Json(s.stop().await?))
}

#[derive(Deserialize)]
struct Delay {
    days: u16,
}

async fn rain_delay(
    State(s): State<AppState>,
    Json(d): Json<Delay>,
) -> Result<Json<Status>, Error> {
    Ok(Json(s.set_rain_delay(d.days).await?))
}

#[derive(Deserialize)]
struct Sensor {
    enabled: bool,
}

async fn rain_sensor(
    State(s): State<AppState>,
    Json(sensor): Json<Sensor>,
) -> Result<Json<Status>, Error> {
    Ok(Json(s.set_rain_sensor(sensor.enabled).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ZoneName {
    name: String,
}

async fn rename_zone(
    State(s): State<AppState>,
    Path(zone): Path<u16>,
    Json(body): Json<ZoneName>,
) -> Result<Json<Status>, Error> {
    Ok(Json(s.rename_zone(zone, &body.name).await?))
}

async fn schedules(State(s): State<AppState>) -> Result<Json<Schedule>, Error> {
    Ok(Json(s.schedules().await?))
}

/// A new schedule: empty, or a copy of another's runs.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewSchedule {
    name: String,
    #[serde(default)]
    copy_of: Option<i64>,
}

async fn create_schedule(
    State(s): State<AppState>,
    Json(body): Json<NewSchedule>,
) -> Result<Json<Schedule>, Error> {
    let copy_of = body.copy_of.map(|id| id.to_string());
    Ok(Json(
        s.create_schedule(&body.name, copy_of.as_deref()).await?,
    ))
}

/// What changes about a schedule: its name, or the water restriction rule
/// it is for (null clears it). Each only if given.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScheduleChange {
    #[serde(default)]
    name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    rule: Option<Option<String>>,
}

/// Tells a field given as null (`Some(None)`) from one left out (`None`).
fn present<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

/// `{schedule}` is the schedule's number or its name.
async fn update_schedule(
    State(s): State<AppState>,
    Path(schedule): Path<String>,
    Json(body): Json<ScheduleChange>,
) -> Result<Json<Schedule>, Error> {
    let rule = body.rule.as_ref().map(|r| r.as_deref());
    Ok(Json(
        s.update_schedule(&schedule, body.name.as_deref(), rule)
            .await?,
    ))
}

async fn delete_schedule(
    State(s): State<AppState>,
    Path(schedule): Path<String>,
) -> Result<Json<Schedule>, Error> {
    Ok(Json(s.delete_schedule(&schedule).await?))
}

async fn use_schedule(
    State(s): State<AppState>,
    Path(schedule): Path<String>,
) -> Result<Json<Schedule>, Error> {
    Ok(Json(s.use_schedule(&schedule).await?))
}

async fn create_run(
    State(s): State<AppState>,
    Path(schedule): Path<String>,
    Json(body): Json<ProgramBody>,
) -> Result<Json<Schedule>, Error> {
    Ok(Json(s.create_program(Some(&schedule), body).await?))
}

/// `{run}` is the run's number, its name, or "A" to "C" for the one that
/// controller slot holds now.
async fn set_run(
    State(s): State<AppState>,
    Path(run): Path<String>,
    Json(body): Json<ProgramBody>,
) -> Result<Json<Schedule>, Error> {
    Ok(Json(s.set_program(&run, body).await?))
}

async fn delete_run(
    State(s): State<AppState>,
    Path(run): Path<String>,
) -> Result<Json<Schedule>, Error> {
    Ok(Json(s.delete_program(&run).await?))
}

/// Take back the runs someone changed at the controller.
async fn keep_drift(State(s): State<AppState>) -> Result<Json<Schedule>, Error> {
    Ok(Json(s.keep_drift().await?))
}

/// Keep the app's runs over the ones changed at the controller.
async fn dismiss_drift(State(s): State<AppState>) -> Result<Json<Schedule>, Error> {
    Ok(Json(s.dismiss_drift().await?))
}

async fn restrictions(State(s): State<AppState>) -> Json<Restrictions> {
    Json(s.restrictions().await)
}

async fn check_restrictions(State(s): State<AppState>) -> Result<Json<Restrictions>, Error> {
    Ok(Json(s.check_restrictions().await?))
}

async fn settings(State(s): State<AppState>) -> Json<settings::View> {
    Json(s.settings())
}

/// Try a controller without keeping it: one request, so a wrong PIN counts
/// once towards the module's lockout.
async fn test_controller(
    State(s): State<AppState>,
    Json(change): Json<ConnectionChange>,
) -> Result<Json<Reached>, Error> {
    Ok(Json(s.try_connection(&change).await?))
}

/// Keep a controller once it answers.
async fn set_controller(
    State(s): State<AppState>,
    Json(change): Json<ConnectionChange>,
) -> Result<Json<Reached>, Error> {
    Ok(Json(s.set_connection(&change).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Names {
    zones: BTreeMap<String, String>,
}

async fn set_names(
    State(s): State<AppState>,
    Json(names): Json<Names>,
) -> Result<Json<settings::View>, Error> {
    Ok(Json(s.set_zone_names(&names.zones).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Follow {
    source: Option<Source>,
}

async fn set_restrictions(
    State(s): State<AppState>,
    Json(follow): Json<Follow>,
) -> Result<Json<settings::View>, Error> {
    Ok(Json(s.set_restrictions(follow.source).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Clock {
    time_zone: Option<String>,
}

async fn set_clock(
    State(s): State<AppState>,
    Json(clock): Json<Clock>,
) -> Result<Json<settings::View>, Error> {
    Ok(Json(s.set_time_zone(clock.time_zone.as_deref()).await?))
}

/// No sign-in means any page a household browser opens could otherwise POST
/// here (a form needs no CORS). Writes must come from this origin, or from a
/// client that is not a browser at all (an agent, curl), which sends no Origin.
/// This also stops DNS rebinding against `/api/mcp`, as MCP asks of servers.
async fn same_origin(req: Request, next: Next) -> Response {
    if !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS) {
        let headers = req.headers();
        let text = |name| {
            headers
                .get(name)
                .and_then(|v: &header::HeaderValue| v.to_str().ok())
        };
        if let Some(site) = text(header::HeaderName::from_static("sec-fetch-site"))
            && site != "same-origin"
            && site != "none"
        {
            return forbidden();
        }
        if let Some(origin) = text(header::ORIGIN) {
            let host = text(header::HOST).unwrap_or("");
            let from = origin.split_once("://").map_or("", |(_, rest)| rest);
            if from.is_empty() || !from.eq_ignore_ascii_case(host) {
                return forbidden();
            }
        }
    }
    next.run(req).await
}

fn forbidden() -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(json!({ "error": "cross-origin writes are refused" })),
    )
        .into_response()
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
}
