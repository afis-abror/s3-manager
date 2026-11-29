# Design notes

Decisions that are deliberately simple, and where they stop working.

## Accounts are created by admins (2026-11-29)

There is no sign-up, email verification, password reset by email, or GitHub
login. Admins create users and set their first password. This removes the
mail setup s3-viewer needed. It stops working when people outside the admin's
reach need accounts; self-service sign-up would need email delivery back.

## Bearer tokens in localStorage (2026-11-29)

The UI keeps the JWT in `localStorage` under `s3m.token` and sends it as a
bearer header. Without cookies there is no CSRF surface, so the API has no
origin check. The cost is that any script running on the UI origin can read
the token, which is why the CSP allows same-origin scripts only and the API
never serves bucket content with its real type (`/content` is an attachment
with `nosniff`).

Every request re-reads the user and session, so revoking a session or
disabling a user takes effect at once.

## Credentials are sealed, not end-to-end encrypted (2026-11-29)

The browser seals S3 credentials with the instance's RSA public key
(RSA-OAEP-SHA256 wrapping an AES-256-GCM key, the user id as associated data),
the same envelope s3-viewer used. The server holds the private key and opens
the envelope to talk to S3. Sharing a server never sends the credentials to
the people it is shared with. Losing the key in `S3M_DATA_DIR` makes every
stored credential unreadable; owners would have to enter them again.

## Endpoint checks happen when a client is built (2026-11-29)

The SSRF guard resolves the endpoint host when credentials are tested or a
client is first built, and refuses private, loopback, link-local and cloud
metadata addresses. A host that later re-resolves to a private address is
not caught, because the AWS SDK resolves names itself. Pinning resolved
addresses into the HTTP connector would close that gap.

## ETag checks before writes (2026-11-29)

Overwrites, deletes, renames and metadata edits compare the caller's ETag
with a HEAD request first, on every provider, and also send `If-Match` where
the SDK supports it. Between the HEAD and the write another client can still
change the object on providers that ignore `If-Match`. s3-viewer made the
same trade.

## Bucket names in the database follow storage (2026-11-29)

The allow-list and share grants store bucket names, so a bucket deleted by
another tool would linger in them. Every bucket listing reconciles: it uses
ListBuckets when the credentials allow it, otherwise HeadBucket on up to 50
stored names, and forgets a name only when storage answers that the bucket is
gone. Servers with more stored names than that and no ListBuckets permission
keep stale names until someone opens the bucket and gets "not found".

## One process holds the upload budget (2026-11-29)

Upload slots and the login rate limiter are in memory. Running more than one
replica multiplies both limits. A shared limiter (Postgres or Redis) is the
next step if the app scales out.

## Local S3 for tests is RustFS (2026-11-29)

The MinIO image is no longer published on Docker Hub, so the dev stack and CI
use `rustfs/rustfs`. Tests use only plain S3 calls and should pass on any
S3-compatible server.
