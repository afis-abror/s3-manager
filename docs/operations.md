# Operations

## Production

S3 Manager runs on Kubernetes in the `s3-manager` namespace, served at
https://files.afis.me and https://files.ngstech.co.id. Both hosts reach the
same instance: the UI calls `/api` and `/auth` on its own origin, so any host
works without configuration.

| Part | Deployment | Image | Released by |
|---|---|---|---|
| server | `server` | `afisme/s3-manager:vX.Y.Z` | a `v*` tag, `.github/workflows/server.yml` |
| web | `web` | `afisme/s3-manager-web:sha-<commit>` | a push to `main` touching `web-ui/`, `.github/workflows/web.yml` |

The ingress sends `/api/` and `/auth/` to `server` and everything else to
`web`. The web image is nginx serving `web-ui/out` with the same file lookup,
404 page and headers as `crates/api/src/web.rs`; keep `web-ui/nginx.conf` in
step when that file changes.

Each workflow tests, builds, pushes to Docker Hub, prunes all but the newest
four release tags, then rolls out the new image by digest. The server
Deployment uses `Recreate`, so migrations never run from two versions at once.

To release the server, bump the root `Cargo.toml` version on `main`, then tag
that commit `v<version>`. The workflow refuses a tag that does not match.

### Secrets

The repository is public, and so are its Actions logs.

| GitHub secret | Holds |
|---|---|
| `DOCKER_USERNAME`, `DOCKER_TOKEN` | Docker Hub push; the token needs Read, Write and Delete |
| `KUBE_SERVER` | Kubernetes API server URL |
| `KUBE_CA_DATA` | base64 CA bundle of that server |
| `KUBE_TOKEN` | token of the `ci-deployer` service account |

`.github/scripts/kubeconfig.sh` builds the kubeconfig from the three `KUBE_*`
secrets and masks the API host in the logs. `ci-deployer` may only update and
watch Deployments in `s3-manager`; it cannot read Secrets or reach other
namespaces. Do not print pod logs or `kubectl describe` output from CI.

The instance secrets (`S3M_JWT__SECRET`, `S3M_ENCRYPTION__PRIVATE_KEY`,
`S3M_AUDIT__CHAIN_KEY`, `S3M_DATABASE__URL`, `S3M_BOOTSTRAP__ADMIN_PASSWORD`)
live in the cluster Secret `s3-manager-secrets`, so the pod needs no data
directory and runs with a read-only filesystem.

### What agents may touch

Agents may read the workflow runs and the Deployments' status. Changing the
cluster, the Secrets or the DNS records is the operator's job, done from the
cluster configuration repository, not from here.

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
