use axum::http::Method;
use axum::{body::Body, http::Request, middleware::Next, response::Response};
use axum::{http::StatusCode, response::IntoResponse, Json};

use crate::auth::role::Role;
use crate::middleware::auth::AuthContext;

/// Gate for ordinary authenticated Webungsaktionen.
///
/// Safe methods pass through. Mutating methods require a valid account
/// session, but deliberately do not distinguish Gast and Weber. Ownership or
/// stewardship rules remain the responsibility of the resource handler.
pub async fn require_authenticated(req: Request<Body>, next: Next) -> Response {
    if req.method() == Method::GET
        || req.method() == Method::HEAD
        || req.method() == Method::OPTIONS
    {
        return next.run(req).await;
    }

    let ctx = req
        .extensions()
        .get::<AuthContext>()
        .cloned()
        .unwrap_or(AuthContext {
            authenticated: false,
            account_id: None,
            device_id: None,
            role: Role::Gast,
            expires_at: None,
        });

    if !ctx.authenticated || ctx.account_id.is_none() {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    next.run(req).await
}

/// Gate for stewardship and formal-governance write endpoints:
/// - Safe methods (GET, HEAD, OPTIONS) pass through.
/// - Others:
///   - no valid session -> 401
///   - authenticated as Gast -> 403 (Weber/Admin required)
pub async fn require_write(req: Request<Body>, next: Next) -> Response {
    if req.method() == Method::GET
        || req.method() == Method::HEAD
        || req.method() == Method::OPTIONS
    {
        return next.run(req).await;
    }

    let ctx = req
        .extensions()
        .get::<AuthContext>()
        .cloned()
        .unwrap_or(AuthContext {
            authenticated: false,
            account_id: None,
            device_id: None,
            role: Role::Gast,
            expires_at: None,
        });

    if !ctx.authenticated {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if ctx.role == Role::Gast {
        let problem = serde_json::json!({
            "code": "weber_required",
            "message": "This action requires Weber or administrator status.",
        });
        return (StatusCode::FORBIDDEN, Json(problem)).into_response();
    }

    next.run(req).await
}

/// Gate for admin-only endpoints (e.g. account creation):
/// - Safe methods (GET, HEAD, OPTIONS) pass through.
/// - Others:
///   - no valid session -> 401
///   - authenticated but not Admin -> 403
pub async fn require_admin(req: Request<Body>, next: Next) -> Response {
    if req.method() == Method::GET
        || req.method() == Method::HEAD
        || req.method() == Method::OPTIONS
    {
        return next.run(req).await;
    }

    let ctx = req
        .extensions()
        .get::<AuthContext>()
        .cloned()
        .unwrap_or(AuthContext {
            authenticated: false,
            account_id: None,
            device_id: None,
            role: Role::Gast,
            expires_at: None,
        });

    if !ctx.authenticated {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if ctx.role != Role::Admin {
        return StatusCode::FORBIDDEN.into_response();
    }

    next.run(req).await
}
