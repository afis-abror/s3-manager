//! An envelope sealed by the browser's WebCrypto code (run under Node with the
//! The key is a throwaway generated for this test only.
//! same calls as `web-ui/lib/utils/encryption.ts`) must open in Rust.
#![allow(clippy::unwrap_used, reason = "integration test")]

use vault::Vault;

#[test]
fn opens_envelope_sealed_by_webcrypto() {
    let body = include_str!("fixtures/webcrypto-test-key.b64").trim();
    let lines: Vec<&str> = body
        .as_bytes()
        .chunks(64)
        .filter_map(|c| std::str::from_utf8(c).ok())
        .collect();
    // nosemgrep: detected-private-key -- throwaway key made for this test, it protects nothing
    let key = format!(
        "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
        lines.join("\n")
    );
    let blob = include_str!("fixtures/webcrypto-envelope.txt");
    let v = Vault::from_pem(&key).unwrap();
    let creds = v.open(blob, "user-42").unwrap();
    assert_eq!(creds.endpoint, "http://127.0.0.1:9000");
    assert_eq!(creds.access_key, "minio");
    assert!(v.open(blob, "user-43").is_err());
}
