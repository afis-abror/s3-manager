# Operations

There is no production deployment yet. This file will hold the access rules
for one (where it runs, how to read its logs, what agents may and may not
touch) once it exists.

## Running locally

```sh
make dev-deps                 # Postgres on 5433, RustFS (S3) on 9000
cp .env.sample .env           # then set S3M_S3__ALLOW_PRIVATE_ENDPOINTS=true
cargo run -p app              # API on :7790
cd web-ui && npm run dev      # UI on :3000, proxying /api and /auth to :7790
```

Sign in as `admin` / `admin` (or `S3M_BOOTSTRAP__ADMIN_PASSWORD`) and change
the password. Connect the local S3 with endpoint `http://127.0.0.1:9000`,
region `us-east-1`, access key `s3madmin`, secret `s3madmin-secret`.

## The compose stack

`make up` builds the static binary and the exported UI, then starts Postgres
and the app on `http://localhost:8080`. Generated secrets live in the
`s3m-appdata` volume; `make destroy` deletes them along with the database.

## Backups

Back up the database and `S3M_DATA_DIR` together. The data directory holds the
RSA key that opens stored credentials and the audit chain key; a database
restored without them cannot reach any server and its log no longer verifies.
