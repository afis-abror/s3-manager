//! HTTP API for s3-manager, built on axum.
//!
//! Routes live under `/auth` (sign-in) and `/api` (everything else). When a
//! web directory is configured, the exported UI is served from `/` too, so
//! one binary runs the whole app on one origin.

pub mod access;
pub mod account;
pub mod admin;
pub mod archive;
pub mod audit_routes;
pub mod auth;
pub mod body;
pub mod buckets;
pub mod client_ip;
pub mod error;
pub mod multipart;
pub mod objects;
pub mod servers;
pub mod state;
pub mod transfers;
mod web;

pub use client_ip::TrustedProxies;
pub use state::AppState;

use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use serde_json::json;
use std::future::Future;
use tokio::net::TcpListener;
use tower_http::trace::TraceLayer;

const JSON_LIMIT: usize = 1024 * 1024;

async fn health(
    axum::extract::State(state): axum::extract::State<AppState>,
) -> Json<serde_json::Value> {
    let db = state.store.ping().await.is_ok();
    Json(json!({ "ok": db, "version": domain::VERSION }))
}

fn object_routes() -> Router<AppState> {
    let b = "/api/servers/{id}/buckets/{bucket}";
    let o = format!("{b}/objects");
    let v3 = format!("{o}/v3");
    let mp = format!("{v3}/multipart-uploads");
    Router::new()
        .route(b, delete(buckets::remove))
        .route(&format!("{b}/destroy"), post(buckets::destroy))
        .route(&o, get(objects::list))
        .route(&format!("{o}/keys"), get(objects::keys))
        .route(&format!("{o}/exists"), post(objects::exists))
        .route(&format!("{o}/download-url"), get(objects::download_url))
        .route(&format!("{o}/preview-url"), get(objects::preview_url))
        .route(&v3, delete(objects::delete_objects))
        .route(&format!("{v3}/content"), get(objects::content))
        .route(
            &format!("{v3}/settings"),
            get(objects::get_settings).patch(objects::update_settings),
        )
        .route(&format!("{v3}/folders"), post(objects::create_folder))
        .route(&format!("{v3}/rename"), post(objects::rename))
        .route(&format!("{v3}/move"), post(objects::move_objects))
        .route(&format!("{v3}/copy"), post(objects::copy))
        .route(&format!("{v3}/archive"), post(archive::create))
        .route(&format!("{v3}/archive/{{token}}"), get(archive::download))
        .route(
            &mp,
            get(multipart::list)
                .post(multipart::create)
                .delete(multipart::abort_many),
        )
        .route(&format!("{mp}/complete"), post(multipart::complete))
        .route(&format!("{mp}/upload"), delete(multipart::abort))
        .route(&format!("{mp}/parts"), get(multipart::list_parts))
}

/// Routes whose bodies are file bytes, exempt from the JSON body limit.
fn upload_routes() -> Router<AppState> {
    let v3 = "/api/servers/{id}/buckets/{bucket}/objects/v3";
    Router::new()
        .route(&format!("{v3}/upload"), put(objects::upload))
        .route(
            &format!("{v3}/multipart-uploads/parts"),
            put(multipart::upload_part),
        )
        .layer(DefaultBodyLimit::disable())
}

/// Build the router.
pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route("/api/health", get(health))
        .route("/auth/login", post(auth::login))
        .route("/auth/logout", post(auth::logout))
        .route("/api/config", get(servers::config))
        .route("/api/me", get(account::me).patch(account::update_me))
        .route("/api/me/password", post(account::change_password))
        .route("/api/me/sessions", get(account::my_sessions))
        .route(
            "/api/me/sessions/revoke-others",
            post(account::revoke_other_sessions),
        )
        .route("/api/me/sessions/{sid}", delete(account::revoke_my_session))
        .route("/api/permissions", get(admin::list_permissions))
        .route(
            "/api/users",
            get(admin::list_users).post(admin::create_user),
        )
        .route(
            "/api/users/{uid}",
            patch(admin::update_user).delete(admin::delete_user),
        )
        .route(
            "/api/roles",
            get(admin::list_roles).post(admin::create_role),
        )
        .route(
            "/api/roles/{rid}",
            put(admin::update_role).delete(admin::delete_role),
        )
        .route("/api/sessions", get(admin::list_all_sessions))
        .route("/api/sessions/{sid}", delete(admin::revoke_any_session))
        .route("/api/share-subjects", get(servers::share_subjects))
        .route("/api/servers", get(servers::list).post(servers::create))
        .route("/api/servers/establish", post(servers::establish))
        .route(
            "/api/servers/validate-buckets",
            post(servers::validate_buckets),
        )
        .route(
            "/api/servers/{id}",
            get(servers::get)
                .patch(servers::rename)
                .delete(servers::delete),
        )
        .route(
            "/api/servers/{id}/credentials",
            patch(servers::update_credentials),
        )
        .route("/api/servers/{id}/leave", post(servers::leave))
        .route(
            "/api/servers/{id}/shares",
            get(servers::list_shares).post(servers::create_share),
        )
        .route(
            "/api/servers/{id}/shares/{share}",
            patch(servers::update_share).delete(servers::delete_share),
        )
        .route("/api/servers/{id}/transfers", post(transfers::create))
        .route("/api/servers/{id}/audit", get(audit_routes::search))
        .route(
            "/api/servers/{id}/audit/settings",
            get(audit_routes::get_settings).patch(audit_routes::update_settings),
        )
        .route("/api/servers/{id}/audit/verify", get(audit_routes::verify))
        .route("/api/servers/{id}/audit/export", get(audit_routes::export))
        .route(
            "/api/servers/{id}/buckets",
            get(buckets::list).post(buckets::create),
        )
        .merge(object_routes())
        .layer(DefaultBodyLimit::max(JSON_LIMIT))
        .merge(upload_routes());
    let app = web::attach(api, state.web_dir.as_deref().map(String::as_str));
    web::security_headers(app.layer(TraceLayer::new_for_http())).with_state(state)
}

/// Serve until `shutdown` resolves.
///
/// # Errors
/// Returns the I/O error that stopped the server.
pub async fn serve<F>(listener: TcpListener, app: Router, shutdown: F) -> std::io::Result<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown)
    .await
}
