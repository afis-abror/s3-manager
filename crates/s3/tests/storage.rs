//! Object operations against a real S3-compatible server. Run the dev stack
//! (`docker compose --profile dev up -d s3`) and set
//! `S3_TEST_ENDPOINT=http://127.0.0.1:9000`; tests skip without it.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "integration test"
)]

use aws_sdk_s3::primitives::ByteStream;
use futures_util::StreamExt;
use s3::types::S3DeleteTarget;
use s3::{EndpointPolicy, S3Error, ServerClient};
use std::time::Duration;
use vault::ServerCredentials;

async fn client() -> Option<ServerClient> {
    let Ok(endpoint) = std::env::var("S3_TEST_ENDPOINT") else {
        eprintln!("skipping: S3_TEST_ENDPOINT not set");
        return None;
    };
    let creds = ServerCredentials {
        endpoint,
        region: "us-east-1".into(),
        access_key: std::env::var("S3_TEST_ACCESS_KEY").unwrap_or_else(|_| "s3madmin".into()),
        secret_key: std::env::var("S3_TEST_SECRET_KEY")
            .unwrap_or_else(|_| "s3madmin-secret".into()),
        session_token: None,
    };
    let policy = EndpointPolicy {
        allow_private: true,
        allow_insecure: true,
    };
    Some(
        ServerClient::connect(creds, policy, Duration::from_secs(30))
            .await
            .unwrap(),
    )
}

fn bucket_name(tag: &str) -> String {
    format!("s3m-test-{tag}-{}", std::process::id())
}

#[tokio::test]
async fn object_lifecycle() {
    let Some(c) = client().await else { return };
    let name = bucket_name("life");
    match c.create_bucket(&name).await {
        Ok(()) | Err(S3Error::Conflict(_)) => {}
        Err(e) => panic!("create bucket: {e}"),
    }
    assert!(c.establish().await.unwrap().list_buckets_allowed);
    let b = c.bucket(&name).await;

    let up = b
        .put(
            "docs/a.txt",
            ByteStream::from_static(b"hello"),
            5,
            "text/plain",
            None,
            false,
        )
        .await
        .unwrap();
    assert_eq!(up.size, 5);
    let again = b
        .put(
            "docs/a.txt",
            ByteStream::from_static(b"x"),
            1,
            "text/plain",
            None,
            false,
        )
        .await;
    assert!(matches!(again, Err(S3Error::Conflict(_))), "{again:?}");
    let stale = b
        .put(
            "docs/a.txt",
            ByteStream::from_static(b"x"),
            1,
            "text/plain",
            Some("\"nope\""),
            false,
        )
        .await;
    assert!(matches!(stale, Err(S3Error::Precondition(_))), "{stale:?}");

    b.create_folder("docs/sub/").await.unwrap();
    let page = b.list_page("docs/", None, 100).await.unwrap();
    assert_eq!(
        page.objects
            .iter()
            .map(|o| (o.key.as_str(), o.is_folder))
            .collect::<Vec<_>>(),
        vec![("docs/sub/", true), ("docs/a.txt", false)]
    );

    let (bytes, head) = b.read_small("docs/a.txt", 1024).await.unwrap();
    assert_eq!(&bytes[..], b"hello");
    let etag = head.e_tag.clone().unwrap();

    b.copy("docs/a.txt", "docs/b.txt", Some(&etag), None, false)
        .await
        .unwrap();
    b.rename("docs/b.txt", "docs/c.txt", None).await.unwrap();
    let exist = b
        .exists(&["docs/b.txt".into(), "docs/c.txt".into()])
        .await
        .unwrap();
    assert_eq!(exist.existing, vec!["docs/c.txt".to_owned()]);

    let mut settings = s3::types::SettingsUpdate {
        content_type: "text/markdown".into(),
        ..Default::default()
    };
    settings.cache_control = Some("max-age=60".into());
    settings.metadata.insert("owner".into(), "team".into());
    let updated = b
        .update_settings("docs/a.txt", &settings, &etag)
        .await
        .unwrap();
    assert_eq!(updated.content_type, "text/markdown");
    assert_eq!(
        updated.metadata.get("owner").map(String::as_str),
        Some("team")
    );

    let url = b
        .presign_get("docs/a.txt", Some("a.txt"), None)
        .await
        .unwrap();
    assert!(url.url.contains("X-Amz-Signature"));

    let entries = s3::archive::collect_entries(&b, &["docs/".into()], |_| true, 100, 1 << 20)
        .await
        .unwrap();
    assert_eq!(entries.len(), 2);
    let mut zip = s3::archive::stream_zip(b.clone(), entries);
    let mut total = Vec::new();
    while let Some(chunk) = zip.next().await {
        total.extend_from_slice(&chunk.unwrap());
    }
    assert_eq!(&total[..2], b"PK");

    let deleted = b
        .delete_many(vec![
            S3DeleteTarget {
                key: "docs/a.txt".into(),
                expected_e_tag: Some("\"stale\"".into()),
            },
            S3DeleteTarget {
                key: "docs/c.txt".into(),
                expected_e_tag: None,
            },
            S3DeleteTarget {
                key: "docs/sub/".into(),
                expected_e_tag: None,
            },
        ])
        .await;
    assert_eq!(deleted.deleted.len(), 2);
    assert_eq!(deleted.failed.len(), 1);
    b.delete_checked("docs/a.txt", None).await.unwrap();
    c.base().delete_bucket().bucket(&name).send().await.unwrap();
}

#[tokio::test]
async fn multipart_and_stream_upload() {
    let Some(c) = client().await else { return };
    let name = bucket_name("mp");
    match c.create_bucket(&name).await {
        Ok(()) | Err(S3Error::Conflict(_)) => {}
        Err(e) => panic!("create bucket: {e}"),
    }
    let b = c.bucket(&name).await;
    let part = vec![7u8; 5 * 1024 * 1024];
    let created = b
        .create_upload(
            "big.bin",
            "application/octet-stream",
            6 * 1024 * 1024,
            None,
            false,
        )
        .await
        .unwrap();
    let p1 = b
        .upload_part(
            "big.bin",
            &created.upload_id,
            1,
            ByteStream::from(part.clone()),
            5 * 1024 * 1024,
        )
        .await
        .unwrap();
    let p2 = b
        .upload_part(
            "big.bin",
            &created.upload_id,
            2,
            ByteStream::from(vec![1u8; 1024 * 1024]),
            1024 * 1024,
        )
        .await
        .unwrap();
    let listed = b.list_parts("big.bin", &created.upload_id).await.unwrap();
    assert_eq!(listed.len(), 2);
    let done = b
        .complete_upload("big.bin", &created.upload_id, &[p1, p2], None, false)
        .await
        .unwrap();
    assert_eq!(done.size, 6 * 1024 * 1024);

    let src = c.bucket(&name).await;
    let target = s3::transfer::TransferTarget {
        bucket: &b,
        key: "copy.bin",
        overwrite: false,
        same_server: false,
    };
    let moved = s3::transfer::transfer(&src, "big.bin", None, target)
        .await
        .unwrap();
    assert_eq!(moved.size, 6 * 1024 * 1024);

    let orphan = b
        .create_upload("orphan.bin", "application/octet-stream", 10, None, false)
        .await
        .unwrap();
    let uploads = b.list_uploads("", None, None).await.unwrap();
    assert!(uploads
        .uploads
        .iter()
        .any(|u| u.upload_id == orphan.upload_id));
    b.abort_upload("orphan.bin", &orphan.upload_id)
        .await
        .unwrap();

    for k in ["big.bin", "copy.bin"] {
        b.delete_checked(k, None).await.unwrap();
    }
    c.base().delete_bucket().bucket(&name).send().await.unwrap();
}
