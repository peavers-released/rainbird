//! How a failure reads over HTTP: `{"error": "…"}` with a status that says
//! whose problem it is.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::controller::ControllerError;
use crate::sprinklers::Error;

impl Error {
    pub(crate) fn status(&self) -> StatusCode {
        match self {
            Error::Minutes | Error::Days | Error::Invalid(_) => StatusCode::BAD_REQUEST,
            Error::UnknownZone { .. } | Error::UnknownProgram(_) | Error::UnknownProfile(_) => {
                StatusCode::NOT_FOUND
            }
            Error::NoPrograms(_) => StatusCode::NOT_IMPLEMENTED,
            // The database: ours, not the controller's.
            Error::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
            // The first reading of the programs is still on its way.
            Error::NotReadYet(_) => StatusCode::SERVICE_UNAVAILABLE,
            // Set one up in Settings first.
            Error::NotSetUp => StatusCode::SERVICE_UNAVAILABLE,
            // Busy or locked out clears by itself: try again later.
            Error::Controller(ControllerError::Busy | ControllerError::LockedOut) => {
                StatusCode::SERVICE_UNAVAILABLE
            }
            // Everything else is the controller's side of the line.
            Error::Controller(_) => StatusCode::BAD_GATEWAY,
        }
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = self.status();
        if status.is_server_error() {
            tracing::warn!(error = %self, "request failed");
        }
        (status, Json(json!({ "error": self.to_string() }))).into_response()
    }
}
