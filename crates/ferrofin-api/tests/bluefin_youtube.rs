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
async fn youtube_public_http_uses_no_account_and_rejects_authority_inputs() {
    let (base, task) = serve(create_router(fake_state())).await;
    let client = reqwest::Client::new();
    for (kind, id) in [("video", "dQw4w9WgXcQ"), ("playlist", "PLC77007E23FF423C6")] {
        let public = format!("{base}/Bluefin/Public/YouTube/{kind}/{id}");
        let response = client.get(&public).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["cache-control"], "no-store");
        let value: Value = response.json().await.unwrap();
        assert_eq!(
            value,
            json!({
                "schemaVersion":1,"kind":kind,"id":id,"availability":"notConfigured",
                "videos":[],"checkedAt":null,"expiresAt":null
            })
        );
        for header in ["authorization", "cookie", "x-emby-token", "x-goog-api-key"] {
            assert_eq!(
                client
                    .get(&public)
                    .header(header, "fixture")
                    .send()
                    .await
                    .unwrap()
                    .status(),
                StatusCode::BAD_REQUEST
            );
        }
        assert_eq!(
            client
                .get(format!("{public}?key=fixture"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
    }
    let invalid = format!("{base}/Bluefin/Public/YouTube/playlist/WL");
    assert_eq!(
        client.get(invalid).send().await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    let catalog = format!("{base}/Bluefin/Public/YouTube/Catalog/handle/example");
    let response = client.get(&catalog).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(
        response.json::<Value>().await.unwrap(),
        json!({
            "schemaVersion":1,
            "source":{"schemaVersion":1,"kind":"handle","id":"example","watchUrl":"https://www.youtube.com/@example"},
            "availability":"notConfigured","items":[],"nextCursor":null
        })
    );
    assert_eq!(
        client
            .get(&catalog)
            .header("cookie", "user=fixture")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    for query in [
        "cursor=provider-token",
        "key=fixture",
        "server=https://invalid.example",
    ] {
        assert_eq!(
            client
                .get(format!("{catalog}?{query}"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
    }
    task.abort();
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

async fn assert_account_middleware_observed(app: Router, calls: &std::sync::atomic::AtomicUsize) {
    use axum::{body::Body, extract::ConnectInfo, http::Request};
    use std::{net::SocketAddr, sync::atomic::Ordering};
    use tower::ServiceExt;
    let mut request = Request::builder()
        .method("POST")
        .uri("/Bluefin/YouTube/Prepare")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"videoId":"dQw4w9WgXcQ"}"#))
        .unwrap();
    request
        .extensions_mut()
        .insert(ConnectInfo("127.0.0.1:3000".parse::<SocketAddr>().unwrap()));
    assert_eq!(
        app.oneshot(request).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn youtube_public_route_keeps_network_policy_without_resolving_account_credentials() {
    use axum::{body::Body, extract::ConnectInfo, http::Request};
    use ferrofin_networking::{NetworkConfiguration, NetworkManager};
    use ferrofin_traits::{
        error::ServiceError,
        net::{AuthorizationContext, RequestContext},
        options::AuthorizationInfo,
    };
    use std::{
        net::SocketAddr,
        sync::{
            Arc, RwLock,
            atomic::{AtomicUsize, Ordering},
        },
    };
    use tower::ServiceExt;
    struct Context(Arc<AtomicUsize>);
    #[async_trait::async_trait]
    impl AuthorizationContext for Context {
        async fn get_authorization_info(
            &self,
            _: &RequestContext,
        ) -> Result<AuthorizationInfo, ServiceError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(AuthorizationInfo::default())
        }
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let network = NetworkManager::with_defaults(
        NetworkConfiguration {
            enable_remote_access: false,
            known_proxies: vec!["10.0.0.0/8".into()],
            ..Default::default()
        },
        "",
    );
    let state = ferrofin_api::test_support::setup_complete_state_as(
        Arc::new(Context(Arc::clone(&calls))),
        Arc::new(ferrofin_api::test_support::FakeAuthService),
        Arc::new(ferrofin_api::test_support::FakeUsers),
    )
    .with_network(Arc::new(RwLock::new(network)));
    let app = create_router(state);
    for (peer, forwarded, credential, expected) in [
        (
            "203.0.113.7:3000",
            None,
            None,
            StatusCode::SERVICE_UNAVAILABLE,
        ),
        (
            "203.0.113.7:3000",
            Some("127.0.0.1"),
            None,
            StatusCode::SERVICE_UNAVAILABLE,
        ),
        (
            "10.4.0.9:3000",
            Some("203.0.113.7"),
            None,
            StatusCode::SERVICE_UNAVAILABLE,
        ),
        ("127.0.0.1:3000", Some("203.0.113.7"), None, StatusCode::OK),
        (
            "127.0.0.1:3000",
            None,
            Some("Bearer fixture-session"),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let mut request = Request::builder()
            .uri("/Bluefin/Public/YouTube/video/dQw4w9WgXcQ")
            .body(Body::empty())
            .unwrap();
        request
            .extensions_mut()
            .insert(ConnectInfo(peer.parse::<SocketAddr>().unwrap()));
        if let Some(value) = forwarded {
            request
                .headers_mut()
                .insert("x-forwarded-for", value.parse().unwrap());
        }
        if let Some(value) = credential {
            request
                .headers_mut()
                .insert("authorization", value.parse().unwrap());
        }
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), expected);
        assert!(response.headers().get("set-cookie").is_none());
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "anonymous request entered account middleware"
        );
    }
    // The same fixture still observes ordinary account middleware, proving the
    // zero above is a route property rather than a disconnected test double.
    assert_account_middleware_observed(app, &calls).await;
}
