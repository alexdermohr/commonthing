use axum::{
    body::{to_bytes, Body},
    extract::Request,
    http::{
        header::{CONTENT_LENGTH, CONTENT_TYPE},
        StatusCode,
    },
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};

const MAX_MESSAGE_BYTES: usize = 8 * 1024;

/// Every refusal carries a code for programs and a sentence for people, also
/// where a handler, an extractor or a guard answers with a bare status or text.
/// Answers that already have a form of their own stay as they are.
pub async fn json_problems(request: Request, next: Next) -> Response {
    let response = next.run(request).await;
    let status = response.status();
    let unformed = response.headers().get(CONTENT_TYPE).is_none_or(|value| {
        value
            .to_str()
            .is_ok_and(|value| value.starts_with("text/plain"))
    });
    if !(status.is_client_error() || status.is_server_error()) || !unformed {
        return response;
    }

    let (mut parts, body) = response.into_parts();
    let text = to_bytes(body, MAX_MESSAGE_BYTES).await.unwrap_or_default();
    let message = match std::str::from_utf8(&text).map(str::trim) {
        Ok(text) if !text.is_empty() => text,
        _ => status.canonical_reason().unwrap_or("Request failed"),
    };
    let problem = Json(serde_json::json!({ "code": code(status), "message": message }));
    let (formed, body): (_, Body) = problem.into_response().into_parts();
    parts.headers.remove(CONTENT_LENGTH);
    parts.headers.extend(formed.headers);
    Response::from_parts(parts, body)
}

/// The general code of a refusal that names none itself.
fn code(status: StatusCode) -> &'static str {
    match status {
        StatusCode::UNAUTHORIZED => "authentication_required",
        StatusCode::FORBIDDEN => "forbidden",
        StatusCode::NOT_FOUND => "not_found",
        StatusCode::METHOD_NOT_ALLOWED => "method_not_allowed",
        StatusCode::CONFLICT => "conflict",
        StatusCode::PRECONDITION_FAILED => "precondition_failed",
        StatusCode::PRECONDITION_REQUIRED => "precondition_required",
        StatusCode::PAYLOAD_TOO_LARGE => "request_too_large",
        StatusCode::TOO_MANY_REQUESTS => "rate_limited",
        StatusCode::SERVICE_UNAVAILABLE => "unavailable",
        status if status.is_client_error() => "invalid_request",
        _ => "internal_error",
    }
}

#[cfg(test)]
mod tests {
    use axum::{http::header::SET_COOKIE, middleware::from_fn, routing::get, Router};
    use tower::ServiceExt;

    use super::*;

    async fn answer(path: &str) -> (Response<()>, String) {
        let app = Router::new()
            .route("/bare", get(|| async { StatusCode::FORBIDDEN }))
            .route(
                "/text",
                get(|| async {
                    (
                        StatusCode::CONFLICT,
                        [(SET_COOKIE, "a=b")],
                        " only \"once\" ",
                    )
                }),
            )
            .route(
                "/formed",
                get(|| async { (StatusCode::CONFLICT, Json(serde_json::json!({ "own": 1 }))) }),
            )
            .route("/fine", get(|| async { "text" }))
            .layer(from_fn(json_problems));
        let request = Request::get(path).body(Body::empty()).expect("request");
        let (parts, body) = app.oneshot(request).await.expect("response").into_parts();
        let body = to_bytes(body, usize::MAX).await.expect("body");
        (
            Response::from_parts(parts, ()),
            String::from_utf8(body.to_vec()).expect("utf8"),
        )
    }

    #[tokio::test]
    async fn only_unformed_refusals_get_the_common_form() {
        let (response, body) = answer("/bare").await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(response.headers()[CONTENT_TYPE], "application/json");
        assert_eq!(body, r#"{"code":"forbidden","message":"Forbidden"}"#);

        let (response, body) = answer("/text").await;
        assert_eq!(response.headers()[SET_COOKIE], "a=b");
        assert_eq!(
            response
                .headers()
                .get_all(CONTENT_TYPE)
                .iter()
                .collect::<Vec<_>>(),
            ["application/json"]
        );
        assert_eq!(body, r#"{"code":"conflict","message":"only \"once\""}"#);

        assert_eq!(answer("/formed").await.1, r#"{"own":1}"#);
        assert_eq!(answer("/fine").await.1, "text");
        assert_eq!(
            answer("/unknown").await.1,
            r#"{"code":"not_found","message":"Not Found"}"#
        );
    }
}
