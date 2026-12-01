# S3 Manager

A web file manager for S3-compatible storage (AWS S3, Cloudflare R2, MinIO,
RustFS, Backblaze B2 and others), shared by a team. Admins create accounts and
roles; whoever connects a server decides who else can open it, down to single
folders. Nobody but the server owner ever handles the storage keys.

The backend is a Rust rewrite. The web UI is the
[S3 Viewer](https://github.com/maydotinc/s3-viewer) UI, adapted (see
[NOTICE.md](NOTICE.md)).

## Features

- **Accounts made by admins.** Sign in with a username and password. No public
  sign-up and no email setup.
- **Roles with permissions.** `admin` holds everything; `user` is the default;
  admins add their own roles from seven permissions, such as `server.create`
  (may connect S3 servers) or `user.manage`. See
  [docs/permissions.md](docs/permissions.md).
- **Shared servers.** Share a server with one user or with everyone holding a
  role, as Viewer, Editor or Manager, on every bucket or on chosen buckets and
  folders.
- **Browsing and editing**, carried over from S3 Viewer: uploads (multipart
  and resumable for large files), downloads, zip downloads, in-place text
  editing, rename, move, copy, metadata, copy between servers, and cleanup of
  incomplete uploads.
- **Sealed credentials.** The browser encrypts storage keys with the
  instance's public key; the server decrypts them only to talk to S3.
- **Activity log** per server, hash-chained so edits to past rows are
  detectable, with CSV export.
- **Device sessions.** See and sign out your own sessions; admins can see
  everyone's.

## Stack

- Rust (axum 0.8, SeaORM 1.1 on PostgreSQL, aws-sdk-s3), one static binary.
- Next.js 15 (pages router) exported as static files, served by the binary.

## Workspace layout

```
crates/
  domain/   types, config, permissions and the pure access rules
  storage/  PostgreSQL store, migrations, password hashing
  vault/    opens credential envelopes (RSA-OAEP + AES-GCM)
  s3/       S3 clients, object and multipart operations, zip, transfers
  audit/    hash-chained activity log writer and verifier
  api/      HTTP API and static UI serving
  app/      the binary: config, secrets, maintenance, serve
web-ui/     the Next.js UI
docs/       database, permissions, design notes, operations
```

## Getting started

Needs Docker, Rust (stable) and Node 22+.

```sh
make dev-deps                                   # Postgres :5433, RustFS (S3) :9000
cp .env.sample .env                             # set S3M_S3__ALLOW_PRIVATE_ENDPOINTS=true for local S3
cargo run -p app                                # API on :7790
cd web-ui && npm ci && npm run dev              # UI on :3000
```

Open http://localhost:3000 and sign in as `admin` / `admin`, then change the
password under Settings. To connect the local S3, use endpoint
`http://127.0.0.1:9000`, region `us-east-1`, key `s3madmin`, secret
`s3madmin-secret`.

The local stack: `make up` builds the UI and a static binary and starts them
as two containers, `server` and `web`, with Postgres on http://localhost:8080.
Deploying with Docker Compose or Kubernetes is in
[docs/deployment.md](docs/deployment.md).

Tests: `make test-all` runs the Rust tests against the dev stack; `make check`
adds lint, UI tests and the UI build.

## Tasks

- [x] Workspace scaffold, agent rules, CI, Docker and Make targets
- [x] Domain rules: permissions, server levels, shares, folder scope
- [x] Storage: schema, users, roles, sessions, servers, shares, audit rows
- [x] Credential envelopes compatible with the S3 Viewer browser code
- [x] S3 operations: listing, upload, multipart, copy, rename, move, delete, metadata, presign, zip, transfer
- [x] Activity log: hash chain, search, verify, CSV export, retention
- [x] HTTP API with role and share checks, end-to-end tests
- [x] Web UI ported: JWT sign-in, static export, sharing page, admin pages
- [x] Login page redesign: split layout with a preview of shared access
- [x] Owners delete buckets from storage; buckets deleted elsewhere drop out of allow-lists and grants
- [x] Interim logo mark and favicon (a bucket glyph, to be replaced by a final logo)
- [x] Image publishing and deployment in CI
- [x] Check endpoint addresses on every S3 connection, not only when a server is saved (see [docs/notes.md](docs/notes.md))
- [x] Login limit per client behind a trusted proxy (`S3M_SERVER__TRUSTED_PROXIES`, see [docs/deployment.md](docs/deployment.md#routing))

## License

MIT, see [LICENSE](LICENSE) and [NOTICE.md](NOTICE.md).
