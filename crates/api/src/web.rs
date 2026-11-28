//! Serving the exported web UI and the security headers around it.
//!
//! `next build` with `output: "export"` writes one HTML file per page
//! (`browse.html`, `admin/users.html`, ...). A request for `/browse` serves
//! `browse.html`; unknown paths get `404.html` with a 404 status.

use crate::state::AppState;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::Router;
use std::path::{Component, Path, PathBuf};
use tower::ServiceExt;
use tower_http::services::ServeFile;

/// Content-Security-Policy for UI pages. Previews load straight from the
/// storage provider through presigned URLs, so media and frames allow any
/// http(s) origin; scripts stay same-origin.
const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
img-src 'self' data: blob: https: http:; media-src 'self' blob: https: http:; \
frame-src 'self' blob: https: http:; connect-src 'self' https: http:; font-src 'self' data:; \
object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'";

fn safe_join(root: &Path, request_path: &str) -> Option<PathBuf> {
    let rel = Path::new(request_path.trim_start_matches('/'));
    if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    Some(root.join(rel))
}

async fn is_file(p: &Path) -> bool {
    tokio::fs::metadata(p).await.is_ok_and(|m| m.is_file())
}

async fn resolve(root: &Path, path: &str) -> Option<PathBuf> {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return Some(root.join("index.html")).filter(|p| p.exists());
    }
    let base = safe_join(root, trimmed)?;
    let candidates = [
        base.clone(),
        base.with_extension("html"),
        base.join("index.html"),
    ];
    for c in candidates {
        if is_file(&c).await {
            return Some(c);
        }
    }
    None
}

async fn serve_static(State(state): State<AppState>, req: Request) -> Response {
    let Some(dir) = state.web_dir.clone() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let root = PathBuf::from(dir.as_str());
    let path = req.uri().path().to_owned();
    if path.starts_with("/api/") || path.starts_with("/auth/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let (file, status) = match resolve(&root, &path).await {
        Some(f) => (f, StatusCode::OK),
        None => (root.join("404.html"), StatusCode::NOT_FOUND),
    };
    let immutable = path.starts_with("/_next/static/");
    match ServeFile::new(&file).oneshot(req).await {
        Ok(res) => {
            let mut res = res.map(Body::new);
            if status == StatusCode::NOT_FOUND {
                *res.status_mut() = StatusCode::NOT_FOUND;
            }
            let cache = if immutable {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache"
            };
            res.headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
            res
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Add the static UI as the fallback when a web directory is set.
pub(crate) fn attach(api: Router<AppState>, web_dir: Option<&str>) -> Router<AppState> {
    match web_dir {
        Some(_) => api.fallback(serve_static),
        None => api,
    }
}

async fn headers(req: Request, next: Next) -> Response {
    let is_api = req.uri().path().starts_with("/api/") || req.uri().path().starts_with("/auth/");
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    if is_api {
        h.entry(header::CACHE_CONTROL)
            .or_insert(HeaderValue::from_static("no-store"));
    } else {
        h.insert("content-security-policy", HeaderValue::from_static(CSP));
    }
    res
}

/// Wrap every response with security headers.
pub(crate) fn security_headers(app: Router<AppState>) -> Router<AppState> {
    app.layer(middleware::from_fn(headers))
}
