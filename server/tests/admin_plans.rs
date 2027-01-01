//! Admin subscription plan CRUD tests.

mod common;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use serde_json::{json, Value};

use common::app::{login, request, send, test_app, TEST_PASSWORD, TEST_TOKEN};

async fn admin_cookie(app: &axum::Router) -> String {
    let (status, headers) = login(app, TEST_PASSWORD).await;
    assert_eq!(status, StatusCode::OK);
    headers
        .get("set-cookie")
        .and_then(|value| value.to_str().ok())
        .expect("set-cookie header")
        .split(';')
        .next()
        .expect("cookie pair")
        .to_string()
}

fn find_plan<'a>(body: &'a Value, provider: &str, plan_id: &str) -> Option<&'a Value> {
    body["providers"][provider]["subscription_plans"]
        .as_array()?
        .iter()
        .find(|plan| plan["id"] == plan_id)
}

#[tokio::test]
async fn admin_plans_require_an_admin_session() {
    let test = test_app().await;

    let (status, _, _) = send(
        &test.app,
        request(Method::GET, "/api/v1/admin/plans")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // The static client API bearer token is not sufficient for admin routes.
    let bearer = format!("Bearer {TEST_TOKEN}");
    let (status, _, _) = send(
        &test.app,
        request(Method::POST, "/api/v1/admin/plans")
            .header("authorization", bearer)
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "provider": "ollama",
                    "plan": {
                        "id": "bearer-plan",
                        "name": "Bearer Plan",
                        "cost_usd": 5.0
                    }
                })
                .to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let cookie = admin_cookie(&test.app).await;
    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/admin/plans")
            .header("cookie", cookie)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["providers"]["ollama"]["avg_input"], 0.0);
    assert!(find_plan(&body, "ollama", "starter").is_some());
}

#[tokio::test]
async fn admin_plans_crud_round_trip_persists_to_pricing() {
    let test = test_app().await;
    let cookie = admin_cookie(&test.app).await;

    // Create.
    let payload = json!({
        "provider": "ollama",
        "plan": {
            "id": "team",
            "name": "Team",
            "cost_usd": 40.0,
            "credits_usd": 120.0,
            "conversion_rate": 0.333,
            "note": "$40/month for $120 in credits"
        }
    });
    let (status, _, body) = send(
        &test.app,
        request(Method::POST, "/api/v1/admin/plans")
            .header("cookie", cookie.as_str())
            .header("content-type", "application/json")
            .body(Body::from(payload.to_string()))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["id"], "team");
    assert_eq!(body["name"], "Team");
    assert_eq!(body["cost_usd"], 40.0);
    assert_eq!(body["credits_usd"], 120.0);

    // Duplicate create conflicts.
    let (status, _, _) = send(
        &test.app,
        request(Method::POST, "/api/v1/admin/plans")
            .header("cookie", cookie.as_str())
            .header("content-type", "application/json")
            .body(Body::from(payload.to_string()))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // The public catalog endpoint observes the persisted plan.
    let bearer = format!("Bearer {TEST_TOKEN}");
    let (status, _, catalog) = send(
        &test.app,
        request(Method::GET, "/api/v1/plans?provider=ollama")
            .header("authorization", bearer.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let plans = catalog["plans"].as_array().expect("plans");
    assert!(plans.iter().any(|plan| plan["id"] == "team"));

    // Update.
    let update = json!({
        "plan": {
            "id": "team",
            "name": "Team Plus",
            "cost_usd": 45.0,
            "credits_usd": 150.0,
            "conversion_rate": 0.3,
            "note": "Updated"
        }
    });
    let (status, _, body) = send(
        &test.app,
        request(Method::PUT, "/api/v1/admin/plans/ollama/team")
            .header("cookie", cookie.as_str())
            .header("content-type", "application/json")
            .body(Body::from(update.to_string()))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["name"], "Team Plus");
    assert_eq!(body["cost_usd"], 45.0);

    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/admin/plans")
            .header("cookie", cookie.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let stored = find_plan(&body, "ollama", "team").expect("updated plan");
    assert_eq!(stored["name"], "Team Plus");
    assert_eq!(stored["credits_usd"], 150.0);
    assert_eq!(stored["note"], "Updated");

    // Delete.
    let (status, _, _) = send(
        &test.app,
        request(Method::DELETE, "/api/v1/admin/plans/ollama/team")
            .header("cookie", cookie.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/admin/plans")
            .header("cookie", cookie.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(find_plan(&body, "ollama", "team").is_none());
}

#[tokio::test]
async fn admin_plans_validate_input_and_missing_resources() {
    let test = test_app().await;
    let cookie = admin_cookie(&test.app).await;

    let cases = [
        (
            json!({
                "provider": "ollama",
                "plan": { "id": "", "name": "Bad", "cost_usd": 1.0 }
            }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({
                "provider": "ollama",
                "plan": { "id": "negative", "name": "Bad", "cost_usd": -1.0 }
            }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({
                "provider": "unknown-provider",
                "plan": { "id": "x", "name": "X", "cost_usd": 1.0 }
            }),
            StatusCode::NOT_FOUND,
        ),
    ];

    for (payload, expected) in cases {
        let (status, _, _) = send(
            &test.app,
            request(Method::POST, "/api/v1/admin/plans")
                .header("cookie", cookie.as_str())
                .header("content-type", "application/json")
                .body(Body::from(payload.to_string()))
                .expect("request"),
        )
        .await;
        assert_eq!(status, expected, "payload: {payload}");
    }

    let (status, _, _) = send(
        &test.app,
        request(Method::PUT, "/api/v1/admin/plans/ollama/missing")
            .header("cookie", cookie.as_str())
            .header("content-type", "application/json")
            .body(Body::from(
                json!({ "plan": { "id": "missing", "name": "Missing", "cost_usd": 1.0 } })
                    .to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _, _) = send(
        &test.app,
        request(Method::DELETE, "/api/v1/admin/plans/ollama/missing")
            .header("cookie", cookie.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn admin_plans_page_is_served() {
    let test = test_app().await;

    let (status, headers, body) = common::app::send_raw(
        &test.app,
        request(Method::GET, "/admin-plans.html")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let content_type = headers
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    assert!(content_type.starts_with("text/html"), "{content_type}");
    assert!(body.contains("Subscription Plans Manager"));
    assert!(body.contains("/assets/admin-plans.js"));

    let (status, _, script) = common::app::send_raw(
        &test.app,
        request(Method::GET, "/assets/admin-plans.js")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(script.contains("/admin/plans"));
}
