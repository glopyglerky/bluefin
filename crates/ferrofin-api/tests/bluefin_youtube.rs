//! Admission through the real HTTP router: authentication precedes provider access.
use axum::Router;
use ferrofin_api::{
    create_router,
    test_support::{authed_fake_state_with_policy, elevated_fake_state, fake_state},
};
use ferrofin_model::users::UserPolicy;
use reqwest::StatusCode;
use serde_json::{Value, json};

async fn serve(router: Router) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    (format!("http://{address}"), task)
}

#[tokio::test]
async fn youtube_http_requires_a_current_user_with_playback_access() {
    let disabled = UserPolicy {
        enable_media_playback: false,
        ..UserPolicy::default()
    };
    for (state, expected) in [
        (fake_state(), StatusCode::UNAUTHORIZED),
        (elevated_fake_state(), StatusCode::FORBIDDEN),
        (
            authed_fake_state_with_policy(disabled),
            StatusCode::FORBIDDEN,
        ),
    ] {
        let (base, task) = serve(create_router(state)).await;
        let response = reqwest::Client::new()
            .post(format!("{base}/Bluefin/YouTube/Prepare"))
            .json(&json!({"videoId":"dQw4w9WgXcQ"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), expected);
        task.abort();
    }
}

#[tokio::test]
async fn youtube_http_fallback_is_explicit_private_and_rejects_authority_inputs() {
    let policy = UserPolicy {
        enable_media_playback: true,
        ..UserPolicy::default()
    };
    let (base, task) = serve(create_router(authed_fake_state_with_policy(policy))).await;
    let client = reqwest::Client::new();
    let response = client
        .post(format!("{base}/Bluefin/YouTube/Prepare"))
        .json(&json!({"videoId":"dQw4w9WgXcQ"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let value: Value = response.json().await.unwrap();
    assert_eq!(value["availability"], "notConfigured");
    assert_eq!(value["videoId"], "dQw4w9WgXcQ");
    assert!(value["embeddable"].is_null() && value["madeForKids"].is_null());
    assert!(value["checkedAt"].is_null() && value["expiresAt"].is_null());
    assert!(
        value.get("apiKey").is_none()
            && value.get("token").is_none()
            && value.get("mediaUrl").is_none()
    );
    for id in [
        "",
        "too-short",
        "https://youtube.com/watch?v=dQw4w9WgXcQ",
        "aaaaaaaaaa/",
    ] {
        assert_eq!(
            client
                .post(format!("{base}/Bluefin/YouTube/Prepare"))
                .json(&json!({"videoId":id}))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
    }
    for body in [
        json!({"videoId":"dQw4w9WgXcQ","apiKey":"synthetic-private-key"}),
        json!({"videoId":"dQw4w9WgXcQ","userId":"someone-else"}),
        json!({"videoId":"dQw4w9WgXcQ","madeForKids":false}),
    ] {
        assert_eq!(
            client
                .post(format!("{base}/Bluefin/YouTube/Prepare"))
                .json(&body)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    assert_eq!(
        client
            .post(format!("{base}/Bluefin/YouTube/Prepare?userId=other"))
            .json(&json!({"videoId":"dQw4w9WgXcQ"}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    task.abort();
}
