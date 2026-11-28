//! Store tests against a real PostgreSQL. Set `DATABASE_URL` (for example
//! `postgres://s3m:s3m@localhost:5433/s3m_test`); tests skip without it. Each
//! test wipes the schema, so point it at a throwaway database.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "integration test"
)]

use domain::user::{ADMIN_ROLE_ID, USER_ROLE_ID};
use domain::{BucketGrant, Permission, ServerRole, ShareInput, ShareSubject};
use sea_orm::ConnectionTrait;
use storage::{NewAuditRow, NewServer, NewUser, RoleDraft, Store, UserPatch};
use tokio::sync::Mutex;

static LOCK: Mutex<()> = Mutex::const_new(());

async fn fresh() -> Option<Store> {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("skipping: DATABASE_URL not set");
        return None;
    };
    let conn = sea_orm::Database::connect(&url).await.unwrap();
    conn.execute_unprepared("DROP SCHEMA public CASCADE; CREATE SCHEMA public;")
        .await
        .unwrap();
    drop(conn);
    Some(Store::connect(&url, 5, None).await.unwrap())
}

fn new_user(name: &str, role: &str) -> NewUser {
    NewUser {
        username: name.into(),
        email: format!("{name}@example.test"),
        name: name.into(),
        password: "password123".into(),
        role_id: role.into(),
    }
}

#[tokio::test]
async fn seeds_admin_and_builtin_roles() {
    let _g = LOCK.lock().await;
    let Some(store) = fresh().await else { return };
    let (admin, hash) = store.find_login("admin").await.unwrap().unwrap();
    assert_eq!(admin.role_id, ADMIN_ROLE_ID);
    assert_eq!(admin.permissions.len(), Permission::ALL.len());
    assert!(storage::password::verify_password("admin", &hash));
    let roles = store.list_roles().await.unwrap();
    assert_eq!(roles.len(), 2);
    assert!(roles.iter().all(|r| r.builtin));
}

#[tokio::test]
async fn user_and_role_lifecycle() {
    let _g = LOCK.lock().await;
    let Some(store) = fresh().await else { return };
    let role = store
        .create_role(RoleDraft {
            name: "uploader".into(),
            description: "can connect servers".into(),
            permissions: vec![Permission::ServerCreate],
        })
        .await
        .unwrap();
    let u = store
        .create_user(new_user("alice", &role.id))
        .await
        .unwrap();
    assert_eq!(u.permissions, vec![Permission::ServerCreate]);
    assert!(store
        .create_user(new_user("alice", USER_ROLE_ID))
        .await
        .is_err());
    assert!(
        store.delete_role(&role.id).await.is_err(),
        "role still held"
    );

    let s = store.create_session(&u.id, "test", 60_000).await.unwrap();
    let u = store
        .update_user(
            &u.id,
            UserPatch {
                disabled: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(u.disabled);
    let s = store.get_session(&s.id).await.unwrap().unwrap();
    assert!(s.revoked_at.is_some(), "disabling revokes sessions");

    let admin = store.find_login("admin").await.unwrap().unwrap().0;
    let err = store
        .update_user(
            &admin.id,
            UserPatch {
                role_id: Some(USER_ROLE_ID.into()),
                ..Default::default()
            },
        )
        .await;
    assert!(err.is_err(), "the last admin can't be demoted");
    assert!(store
        .update_role(
            ADMIN_ROLE_ID,
            RoleDraft {
                name: "x".into(),
                description: String::new(),
                permissions: vec![],
            }
        )
        .await
        .is_err());
}

#[tokio::test]
async fn shares_apply_through_user_and_role() {
    let _g = LOCK.lock().await;
    let Some(store) = fresh().await else { return };
    let owner = store
        .create_user(new_user("owner", USER_ROLE_ID))
        .await
        .unwrap();
    let bob = store
        .create_user(new_user("bob", USER_ROLE_ID))
        .await
        .unwrap();
    let server = store
        .create_server(NewServer {
            name: "main".into(),
            provider: domain::Provider::Other,
            credentials: "blob".into(),
            owner_id: owner.id.clone(),
            allowed_buckets: None,
            capabilities: serde_json::json!({}),
            audit_retention_days: 30,
        })
        .await
        .unwrap();
    assert!(store
        .servers_visible_to(&bob.id, USER_ROLE_ID, false)
        .await
        .unwrap()
        .is_empty());

    let role_share = ShareInput {
        role: ServerRole::Viewer,
        all_buckets: true,
        grants: vec![],
    };
    store
        .put_share(
            &server.id,
            &ShareSubject::Role(USER_ROLE_ID.into()),
            &role_share,
            &owner.id,
        )
        .await
        .unwrap();
    let direct = ShareInput {
        role: ServerRole::Editor,
        all_buckets: false,
        grants: vec![BucketGrant {
            bucket_name: "media".into(),
            role: ServerRole::Editor,
            folders: Some(vec!["team/".into()]),
        }],
    };
    let row = store
        .put_share(
            &server.id,
            &ShareSubject::User(bob.id.clone()),
            &direct,
            &owner.id,
        )
        .await
        .unwrap();
    assert_eq!(row.subject_name, "bob");
    assert_eq!(
        store
            .servers_visible_to(&bob.id, USER_ROLE_ID, false)
            .await
            .unwrap()
            .len(),
        1
    );

    let map = store
        .shares_for_user(&bob.id, USER_ROLE_ID, None)
        .await
        .unwrap();
    assert_eq!(map.get(&server.id).unwrap().len(), 2);

    // Replacing the share swaps its grants.
    let replaced = ShareInput {
        role: ServerRole::Viewer,
        all_buckets: false,
        grants: vec![],
    };
    store
        .put_share(
            &server.id,
            &ShareSubject::User(bob.id.clone()),
            &replaced,
            &owner.id,
        )
        .await
        .unwrap();
    let shares = store.list_shares(&server.id).await.unwrap();
    assert_eq!(shares.len(), 2);
    assert!(shares.iter().all(|s| s.share.grants.is_empty()));

    let hits = store.search_subjects("bo", 10).await.unwrap();
    assert!(hits.iter().any(|h| h.name == "bob"));

    assert!(
        store.delete_user(&owner.id).await.is_err(),
        "owner of a server"
    );
    store.delete_user(&bob.id).await.unwrap();
    assert_eq!(store.list_shares(&server.id).await.unwrap().len(), 1);
    store.delete_server(&server.id).await.unwrap();
}

#[tokio::test]
async fn audit_chain_appends_in_order() {
    let _g = LOCK.lock().await;
    let Some(store) = fresh().await else { return };
    let row = |action: &str, at: i64| NewAuditRow {
        server_id: "srv".into(),
        at,
        actor_id: Some("u".into()),
        actor_name: "u".into(),
        action: action.into(),
        bucket: Some("b".into()),
        target: Some("k".into()),
        detail: serde_json::json!({}),
        confirmed: true,
    };
    let hash = |prev: &str, seq: i64, r: &NewAuditRow| format!("{prev}|{seq}:{}", r.action);
    store
        .append_audit("srv", &[row("a", 1), row("b", 2)], hash)
        .await
        .unwrap();
    store
        .append_audit("srv", &[row("c", 3)], hash)
        .await
        .unwrap();
    let rows = store.audit_chain_from("srv", 1, 100).await.unwrap();
    assert_eq!(
        rows.iter().map(|r| r.seq).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert_eq!(rows[2].prev_hash, rows[1].hash);
    let (seq, head, _) = store.audit_head("srv").await.unwrap().unwrap();
    assert_eq!((seq, head.as_str()), (3, rows[2].hash.as_str()));
    assert_eq!(store.prune_audit("srv", 3).await.unwrap(), 2);
    assert_eq!(store.audit_head("srv").await.unwrap().unwrap().2, 2);
}
