use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rust_embed::Embed;
use serde_json::json;

#[derive(Embed)]
#[folder = "../dist"]
struct FrontendAssets;

pub async fn serve_static_asset(uri: Uri) -> Response {
    let raw_path = uri.path();
    if raw_path.starts_with("/api/") {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({
                "error": "API endpoint not found",
                "code": "not_found",
            })),
        )
            .into_response();
    }

    let trimmed = raw_path.trim_start_matches('/');
    let lookup_path = if trimmed.is_empty() {
        "index.html"
    } else {
        trimmed
    };

    if let Some(file) = FrontendAssets::get(lookup_path) {
        return build_asset_response(lookup_path, file.data.into_owned());
    }

    // SPA fallback for client-side paths without an extension
    if !lookup_path.contains('.') {
        if let Some(index) = FrontendAssets::get("index.html") {
            return build_asset_response("index.html", index.data.into_owned());
        }
    }

    (StatusCode::NOT_FOUND, "Not Found").into_response()
}

fn build_asset_response(path: &str, bytes: Vec<u8>) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };

    let mut resp = Response::new(axum::body::Body::from(bytes));
    *resp.status_mut() = StatusCode::OK;
    if let Ok(ct) = HeaderValue::from_str(mime.as_ref()) {
        resp.headers_mut().insert(CONTENT_TYPE, ct);
    }
    resp.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static(cache));
    resp
}
