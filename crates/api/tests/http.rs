//! End-to-end API tests: the router driven in process against PostgreSQL and
//! an S3-compatible server. Needs `DATABASE_URL` (a throwaway database; the
//! schema is wiped) and `S3_TEST_ENDPOINT`; skips without them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "integration test"
)]

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use sea_orm::ConnectionTrait;
use serde_json::{json, Value};
use std::sync::OnceLock;
use tokio::sync::Mutex;
use tower::ServiceExt;
use vault::{ServerCredentials, Vault};

static LOCK: Mutex<()> = Mutex::const_new(());

fn vault() -> Vault {
    static PEM: OnceLock<String> = OnceLock::new();
    let pem = PEM.get_or_init(|| Vault::generate().unwrap().1);
    Vault::from_pem(pem).unwrap()
}

struct Ctx {
    app: Router,
    vault: Vault,
    endpoint: String,
}

async fn setup() -> Option<Ctx> {
    setup_behind("").await
}

/// [`setup`] with the server trusting the proxies in `trusted_proxies`.
async fn setup_behind(trusted_proxies: &str) -> Option<Ctx> {
    let (Ok(url), Ok(endpoint)) = (
        std::env::var("DATABASE_URL"),
        std::env::var("S3_TEST_ENDPOINT"),
    ) else {
        eprintln!("skipping: DATABASE_URL or S3_TEST_ENDPOINT not set");
        return None;
    };
    let conn = sea_orm::Database::connect(&url).await.unwrap();
    conn.execute_unprepared("DROP SCHEMA public CASCADE; CREATE SCHEMA public;")
        .await
        .unwrap();
    drop(conn);
    let store = storage::Store::connect(&url, 5, Some("admin-password"))
        .await
        .unwrap();
    let (audit, _task) = audit::AuditLog::start(store.clone(), audit::ChainKey::new(vec![7; 32]));
    let s3 = domain::config::S3Config {
        allow_private_endpoints: true,
        allow_insecure_endpoints: true,
        ..Default::default()
    };
    let state = api::AppState::new(store, vault(), audit, vec![1; 32], 3600, s3, 30)
        .with_trusted_proxies(api::TrustedProxies::parse(trusted_proxies).unwrap());
    Some(Ctx {
        app: api::router(state),
        vault: vault(),
        endpoint,
    })
}

async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    let req = match body {
        Some(b) => req
            .header("content-type", "application/json")
            .body(Body::from(b.to_string()))
            .unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

async fn upload(app: &Router, token: &str, uri: &str, data: &'static [u8]) -> StatusCode {
    let req = Request::builder()
        .method("PUT")
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .header("content-length", data.len())
        .body(Body::from(data))
        .unwrap();
    app.clone().oneshot(req).await.unwrap().status()
}

async fn login(app: &Router, user: &str, pass: &str) -> String {
    let (s, v) = call(
        app,
        "POST",
        "/auth/login",
        None,
        Some(json!({ "username": user, "password": pass })),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["token"].as_str().unwrap().to_owned()
}

fn creds(ctx: &Ctx, user_id: &str) -> String {
    let c = ServerCredentials {
        endpoint: ctx.endpoint.clone(),
        region: "us-east-1".into(),
        access_key: std::env::var("S3_TEST_ACCESS_KEY").unwrap_or_else(|_| "s3madmin".into()),
        secret_key: std::env::var("S3_TEST_SECRET_KEY")
            .unwrap_or_else(|_| "s3madmin-secret".into()),
        session_token: None,
    };
    ctx.vault.seal(&c, user_id).unwrap()
}

#[tokio::test]
async fn roles_sharing_and_folder_limits() {
    let _g = LOCK.lock().await;
    let Some(ctx) = setup().await else { return };
    let app = &ctx.app;

    assert_eq!(
        call(app, "GET", "/api/me", None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(
            app,
            "POST",
            "/auth/login",
            None,
            Some(json!({"username": "admin", "password": "nope"}))
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let admin = login(app, "admin", "admin-password").await;
    let (_, me) = call(app, "GET", "/api/me", Some(&admin), None).await;
    let admin_id = me["user"]["id"].as_str().unwrap().to_owned();
    assert_eq!(me["user"]["roleId"], "admin");

    // A custom role and two users.
    let (s, role) = call(
        app,
        "POST",
        "/api/roles",
        Some(&admin),
        Some(json!({"name": "team", "permissions": []})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{role}");
    let role_id = role["id"].as_str().unwrap().to_owned();
    let (s, bob) = call(
        app,
        "POST",
        "/api/users",
        Some(&admin),
        Some(json!({"username": "bob", "password": "bob-password", "roleId": role_id})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{bob}");
    let (s, _) = call(
        app,
        "POST",
        "/api/users",
        Some(&admin),
        Some(json!({"username": "carol", "password": "carol-password"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let bob_token = login(app, "bob", "bob-password").await;
    let carol = login(app, "carol", "carol-password").await;

    // Role gates: bob cannot manage users or connect servers.
    assert_eq!(
        call(app, "GET", "/api/users", Some(&bob_token), None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let bob_id = bob["id"].as_str().unwrap();
    let (s, _) = call(
        app,
        "POST",
        "/api/servers",
        Some(&bob_token),
        Some(json!({"encryptedCredentials": creds(&ctx, bob_id), "serverName": "x"})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // Admin connects a server and creates a bucket with two folders.
    let (s, est) = call(
        app,
        "POST",
        "/api/servers/establish",
        Some(&admin),
        Some(json!({"encryptedCredentials": creds(&ctx, &admin_id)})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{est}");
    let (s, srv) = call(
        app,
        "POST",
        "/api/servers",
        Some(&admin),
        Some(json!({"encryptedCredentials": creds(&ctx, &admin_id), "serverName": "Local"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{srv}");
    let sid = srv["server"]["id"].as_str().unwrap().to_owned();
    let bucket = "s3m-http-test".to_owned();
    let (s, v) = call(
        app,
        "POST",
        &format!("/api/servers/{sid}/buckets"),
        Some(&admin),
        Some(json!({"bucketName": bucket})),
    )
    .await;
    assert!(
        s == StatusCode::CREATED || s == StatusCode::CONFLICT,
        "{s} {v}"
    );
    let objs = format!("/api/servers/{sid}/buckets/{bucket}/objects");
    assert_eq!(
        upload(
            app,
            &admin,
            &format!("{objs}/v3/upload?objectKey=team/a.txt"),
            b"team"
        )
        .await,
        StatusCode::CREATED
    );
    assert_eq!(
        upload(
            app,
            &admin,
            &format!("{objs}/v3/upload?objectKey=secret/b.txt"),
            b"secret"
        )
        .await,
        StatusCode::CREATED
    );
    assert_eq!(
        upload(
            app,
            &admin,
            &format!("{objs}/v3/upload?objectKey=team/a.txt"),
            b"again"
        )
        .await,
        StatusCode::CONFLICT
    );
    // The UI reads the new folder's key from the reply.
    let (s, v) = call(
        app,
        "POST",
        &format!("{objs}/v3/folders"),
        Some(&admin),
        Some(json!({"folderKey": "secret/new/"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v, json!({"key": "secret/new/"}));

    // Bob sees nothing until the server is shared with his role.
    assert_eq!(
        call(
            app,
            "GET",
            &format!("/api/servers/{sid}"),
            Some(&bob_token),
            None
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let share = json!({
        "subject": {"type": "role", "id": role_id},
        "role": "VIEWER",
        "allBuckets": false,
        "grants": [{"bucketName": bucket, "role": "VIEWER", "folders": ["team/"]}]
    });
    let (s, v) = call(
        app,
        "POST",
        &format!("/api/servers/{sid}/shares"),
        Some(&admin),
        Some(share),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");

    let (_, list) = call(app, "GET", "/api/servers", Some(&bob_token), None).await;
    assert_eq!(list["servers"][0]["shared"], true);
    assert_eq!(list["servers"][0]["userRole"], "VIEWER");
    assert_eq!(
        call(app, "GET", "/api/servers", Some(&carol), None).await.1["servers"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // Root listing shows only the path to his folder; inside it he sees files.
    let (_, root) = call(
        app,
        "GET",
        &format!("{objs}?prefix="),
        Some(&bob_token),
        None,
    )
    .await;
    assert_eq!(root["objects"].as_array().unwrap().len(), 1, "{root}");
    assert_eq!(root["objects"][0]["key"], "team/");
    let (_, team) = call(
        app,
        "GET",
        &format!("{objs}?prefix=team/"),
        Some(&bob_token),
        None,
    )
    .await;
    assert_eq!(team["objects"][0]["key"], "team/a.txt");
    let (s, v) = call(
        app,
        "GET",
        &format!("{objs}/download-url?objectKey=secret/b.txt"),
        Some(&bob_token),
        None,
    )
    .await;
    assert_eq!(
        (s, v["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("FOLDER_ACCESS"))
    );
    assert_eq!(
        call(
            app,
            "GET",
            &format!("{objs}/download-url?objectKey=team/a.txt"),
            Some(&bob_token),
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        upload(
            app,
            &bob_token,
            &format!("{objs}/v3/upload?objectKey=team/c.txt"),
            b"x"
        )
        .await,
        StatusCode::FORBIDDEN
    );

    // Bob can't share; giving his role server.share is not enough below manager.
    let (s, _) = call(
        app,
        "GET",
        &format!("/api/servers/{sid}/shares"),
        Some(&bob_token),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // Revoking the session locks the token out.
    let (_, sessions) = call(app, "GET", "/api/me/sessions", Some(&bob_token), None).await;
    let bob_sid = sessions[0]["id"].as_str().unwrap();
    assert_eq!(
        call(
            app,
            "DELETE",
            &format!("/api/sessions/{bob_sid}"),
            Some(&admin),
            None
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(app, "GET", "/api/me", Some(&bob_token), None).await.0,
        StatusCode::UNAUTHORIZED
    );

    // Clean up storage and check the log chain.
    let (_, del) = call(app, "DELETE", &format!("{objs}/v3"), Some(&admin), Some(json!({"objects": [
        {"key": "team/a.txt", "expectedETag": null}, {"key": "secret/b.txt", "expectedETag": null},
        {"key": "secret/new/", "expectedETag": null}
    ]}))).await;
    assert_eq!(del["deleted"].as_array().unwrap().len(), 3, "{del}");
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    let (s, log) = call(
        app,
        "GET",
        &format!("/api/servers/{sid}/audit"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{log}");
    assert!(log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["action"] == "object.delete"));
    let (_, verdict) = call(
        app,
        "GET",
        &format!("/api/servers/{sid}/audit/verify"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(verdict["ok"], true, "{verdict}");
}

#[tokio::test]
async fn server_create_permission_and_admin_guards() {
    let _g = LOCK.lock().await;
    let Some(ctx) = setup().await else { return };
    let app = &ctx.app;
    let admin = login(app, "admin", "admin-password").await;
    let (_, role) = call(
        app,
        "POST",
        "/api/roles",
        Some(&admin),
        Some(json!({"name": "uploader", "permissions": ["server.create"]})),
    )
    .await;
    let rid = role["id"].as_str().unwrap();
    let (_, dana) = call(
        app,
        "POST",
        "/api/users",
        Some(&admin),
        Some(json!({"username": "dana", "password": "dana-password", "roleId": rid})),
    )
    .await;
    let dana_id = dana["id"].as_str().unwrap().to_owned();
    let token = login(app, "dana", "dana-password").await;

    let (s, v) = call(
        app,
        "POST",
        "/api/servers",
        Some(&token),
        Some(json!({"encryptedCredentials": creds(&ctx, &dana_id), "serverName": "Dana"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    // Credentials sealed for someone else do not open.
    let (s, v) = call(
        app,
        "POST",
        "/api/servers/establish",
        Some(&token),
        Some(json!({"encryptedCredentials": creds(&ctx, "someone-else")})),
    )
    .await;
    assert_eq!(
        (s, v["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("CREDENTIALS_UNREADABLE"))
    );

    // A role manager can't hand out permissions they don't hold.
    let (_, rm) = call(
        app,
        "POST",
        "/api/roles",
        Some(&admin),
        Some(json!({"name": "role-admin", "permissions": ["role.manage"]})),
    )
    .await;
    let rm_id = rm["id"].as_str().unwrap();
    call(
        app,
        "POST",
        "/api/users",
        Some(&admin),
        Some(json!({"username": "erin", "password": "erin-password", "roleId": rm_id})),
    )
    .await;
    let erin = login(app, "erin", "erin-password").await;
    let (s, _) = call(
        app,
        "POST",
        "/api/roles",
        Some(&erin),
        Some(json!({"name": "x", "permissions": ["user.manage"]})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = call(
        app,
        "PUT",
        "/api/roles/admin",
        Some(&erin),
        Some(json!({"name": "admin", "permissions": []})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // The last admin can't be disabled, and admins can't disable themselves.
    let (_, me) = call(app, "GET", "/api/me", Some(&admin), None).await;
    let (s, _) = call(
        app,
        "PATCH",
        &format!("/api/users/{}", me["user"]["id"].as_str().unwrap()),
        Some(&admin),
        Some(json!({"disabled": true})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn owners_delete_buckets_and_missing_buckets_are_forgotten() {
    let _g = LOCK.lock().await;
    let Some(ctx) = setup().await else { return };
    let app = &ctx.app;
    let admin = login(app, "admin", "admin-password").await;
    let (_, me) = call(app, "GET", "/api/me", Some(&admin), None).await;
    let admin_id = me["user"]["id"].as_str().unwrap().to_owned();
    let (_, srv) = call(
        app,
        "POST",
        "/api/servers",
        Some(&admin),
        Some(json!({"encryptedCredentials": creds(&ctx, &admin_id), "serverName": "Local"})),
    )
    .await;
    let sid = srv["server"]["id"].as_str().unwrap().to_owned();
    assert_eq!(srv["server"]["canDeleteBuckets"], true);
    assert_eq!(srv["server"]["canRemoveBuckets"], false, "not restricted");

    let doomed = "s3m-destroy-test";
    let gone = "s3m-vanish-test";
    for b in [doomed, gone] {
        let (s, v) = call(
            app,
            "POST",
            &format!("/api/servers/{sid}/buckets"),
            Some(&admin),
            Some(json!({"bucketName": b})),
        )
        .await;
        assert!(
            s == StatusCode::CREATED || s == StatusCode::CONFLICT,
            "{s} {v}"
        );
    }
    let put = format!("/api/servers/{sid}/buckets/{doomed}/objects/v3/upload?objectKey=a/b.txt");
    assert_eq!(upload(app, &admin, &put, b"x").await, StatusCode::CREATED);
    let (_, role) = call(
        app,
        "POST",
        "/api/roles",
        Some(&admin),
        Some(json!({"name": "readers"})),
    )
    .await;
    let share = json!({
        "subject": {"type": "role", "id": role["id"]},
        "role": "VIEWER",
        "allBuckets": false,
        "grants": [
            {"bucketName": doomed, "role": "VIEWER", "folders": null},
            {"bucketName": gone, "role": "VIEWER", "folders": null}
        ]
    });
    let (s, v) = call(
        app,
        "POST",
        &format!("/api/servers/{sid}/shares"),
        Some(&admin),
        Some(share),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");

    let destroy = format!("/api/servers/{sid}/buckets/{doomed}/destroy");
    let (s, _) = call(
        app,
        "POST",
        &destroy,
        Some(&admin),
        Some(json!({"confirmName": "nope"})),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, v) = call(
        app,
        "POST",
        &destroy,
        Some(&admin),
        Some(json!({"confirmName": doomed})),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "not empty: {v}");
    let (s, v) = call(
        app,
        "POST",
        &destroy,
        Some(&admin),
        Some(json!({"confirmName": doomed, "emptyFirst": true})),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");

    // A bucket deleted behind the app's back disappears from grants on the next listing.
    let client = s3::ServerClient::connect(
        ServerCredentials {
            endpoint: ctx.endpoint.clone(),
            region: "us-east-1".into(),
            access_key: std::env::var("S3_TEST_ACCESS_KEY").unwrap_or_else(|_| "s3madmin".into()),
            secret_key: std::env::var("S3_TEST_SECRET_KEY")
                .unwrap_or_else(|_| "s3madmin-secret".into()),
            session_token: None,
        },
        s3::EndpointPolicy {
            allow_private: true,
            allow_insecure: true,
        },
        std::time::Duration::from_secs(30),
    )
    .await
    .unwrap();
    client.delete_bucket(gone, true).await.unwrap();

    let (_, list) = call(
        app,
        "GET",
        &format!("/api/servers/{sid}/buckets"),
        Some(&admin),
        None,
    )
    .await;
    let names: Vec<&str> = list["buckets"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|b| b["name"].as_str())
        .collect();
    assert!(
        !names.contains(&doomed) && !names.contains(&gone),
        "{names:?}"
    );
    let (_, shares) = call(
        app,
        "GET",
        &format!("/api/servers/{sid}/shares"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(
        shares["shares"][0]["grants"].as_array().unwrap().len(),
        0,
        "{shares}"
    );
}

/// A failed login from TCP peer `peer`, optionally carrying `X-Real-IP`.
async fn wrong_login_from(
    app: &Router,
    peer: &str,
    real_ip: Option<&str>,
    user: &str,
) -> StatusCode {
    let mut req = Request::builder()
        .method("POST")
        .uri("/auth/login")
        .header("content-type", "application/json");
    if let Some(ip) = real_ip {
        req = req.header("x-real-ip", ip);
    }
    let mut req = req
        .body(Body::from(
            json!({ "username": user, "password": "wrong" }).to_string(),
        ))
        .unwrap();
    let peer: std::net::SocketAddr = peer.parse().unwrap();
    req.extensions_mut()
        .insert(axum::extract::ConnectInfo(peer));
    app.clone().oneshot(req).await.unwrap().status()
}

#[tokio::test]
async fn the_login_limit_is_per_client_behind_a_trusted_proxy() {
    let _g = LOCK.lock().await;
    let Some(ctx) = setup_behind("192.168.0.0/16").await else {
        return;
    };
    let gateway = "192.168.1.112:40000";
    // Distinct names, so only the per-IP bucket fills.
    for i in 0..10 {
        let s = wrong_login_from(
            &ctx.app,
            gateway,
            Some("198.51.100.4"),
            &format!("ghost-a{i}"),
        )
        .await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "attempt {i}");
    }
    let s = wrong_login_from(&ctx.app, gateway, Some("198.51.100.4"), "ghost-a10").await;
    assert_eq!(
        s,
        StatusCode::TOO_MANY_REQUESTS,
        "the 11th try from one client"
    );
    // Another client through the same gateway pod has its own bucket.
    let s = wrong_login_from(&ctx.app, gateway, Some("198.51.100.5"), "ghost-b0").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // A direct peer cannot escape its bucket by varying the header.
    for i in 0..10 {
        let forged = format!("203.0.113.{i}");
        let s = wrong_login_from(
            &ctx.app,
            "198.18.0.9:40000",
            Some(&forged),
            &format!("ghost-c{i}"),
        )
        .await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "attempt {i}");
    }
    let s = wrong_login_from(
        &ctx.app,
        "198.18.0.9:40000",
        Some("203.0.113.99"),
        "ghost-c10",
    )
    .await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
}
