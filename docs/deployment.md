# Deployment

S3 Manager ships as two images that run the same way on Docker Compose and on
Kubernetes:

| Image | Built from | Listens | Holds |
|---|---|---|---|
| `afisme/s3-manager:vX.Y.Z` | `Dockerfile` (static binary on `scratch`, uid 65532) | `:8080` | the API, migrations, the audit writer |
| `afisme/s3-manager-web:sha-<commit>` | `web-ui/Dockerfile` (exported UI on nginx-unprivileged, uid 101) | `:8080` | static files only |

Both also carry a `latest` tag. CI publishes them (see
[Releasing](#releasing)); to build them yourself, see
[Building the images](#building-the-images).

## Routing

The UI calls the API on its own origin, so one hostname serves both parts and
any number of hostnames can point at the same instance. Whatever sits in front
(an ingress, a reverse proxy, the Compose web container) must route:

| Path | Goes to |
|---|---|
| `/api/` | server |
| `/auth/` | server |
| everything else | web |

`/health` (also `/api/health`) answers on the server without auth. It returns
200 with `{"ok": <db reachable>, "version": ...}`; the status stays 200 when
the database is down, so it suits liveness and readiness but not a database
check.

The proxy in front should allow large request bodies and stream them: uploads
send parts of 16 MiB or more, and zip downloads stream until done. Turn off
request and response buffering and raise the read and send timeouts to about
an hour. Behind Cloudflare's proxy a single request body stops at 100 MB,
which the multipart upload stays under.

The login rate limit (10 per minute per client address) needs the client
address, and behind a proxy the TCP peer is the proxy. The server reads the
proxy's `X-Real-IP`, else the right-most `X-Forwarded-For` hop that is not a
proxy, but only when the peer is loopback or inside
`S3M_SERVER__TRUSTED_PROXIES`. From any other peer the headers are ignored
and the peer is the key. Leave it unset and every client behind the proxy
shares one bucket. Why this is not a forgery hole:
[AGENTS.md](../AGENTS.md#client-ip-behind-a-proxy-is-not-an-audit-finding).

## Configuration

The server reads `S3M_*` environment variables; `__` separates sections.
[`.env.sample`](../.env.sample) lists them with defaults. The ones a
deployment sets:

| Variable | Notes |
|---|---|
| `S3M_DATABASE__URL` | required, `postgres://user:pass@host:5432/db` |
| `S3M_JWT__SECRET` | at least 32 characters |
| `S3M_ENCRYPTION__PRIVATE_KEY` | RSA private key, PEM (PKCS#8 or PKCS#1), 2048 bits or more |
| `S3M_AUDIT__CHAIN_KEY` | base64 of 32 or more random bytes |
| `S3M_DATA_DIR` | where the three secrets above are generated when not set |
| `S3M_BOOTSTRAP__ADMIN_PASSWORD` | password of `admin` on an empty database (default `admin`) |
| `S3M_DATABASE__MAX_CONNECTIONS` | pool size, default 10 |
| `S3M_SERVER__TRUSTED_PROXIES` | IPs or CIDRs of the proxies in front, comma separated; in Kubernetes the pod CIDR (see [Routing](#routing)). Empty trusts only loopback; an invalid entry stops the server at start |
| `S3M_S3__ALLOW_PRIVATE_ENDPOINTS`, `S3M_S3__ALLOW_INSECURE_ENDPOINTS` | keep `false` unless the storage is on a private network or plain http |
| `RUST_LOG` | log filter, default `info` |

Give the three secrets either as variables or through a writable
`S3M_DATA_DIR`, never neither. With all three set, the server writes nothing
to disk and can run on a read-only filesystem. The database records a
fingerprint of the RSA key and of the chain key, and the server refuses to
start with different ones unless `S3M_ENCRYPTION__ACCEPT_NEW_KEY` or
`S3M_AUDIT__ACCEPT_NEW_CHAIN_KEY` is set for one start.

Generate them once and keep a copy:

```sh
openssl rand -base64 48                                                 # S3M_JWT__SECRET
openssl rand -base64 32                                                 # S3M_AUDIT__CHAIN_KEY
openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:4096 -out key.pem   # S3M_ENCRYPTION__PRIVATE_KEY
```

Losing the RSA key makes every stored S3 credential unreadable; server owners
would have to enter their keys again.

The server runs its migrations at start. Run one replica: upload slots, the
login limiter and the audit chain writer live in the process.

### Database

PostgreSQL; the Compose stack and CI use 17. The app code uses no extensions,
advisory locks or `LISTEN`. Production reaches the database through PgBouncer
in transaction mode, which needs PgBouncer 1.22 or later for sqlx's prepared
statements. Create a role that owns its database:

```sql
CREATE ROLE s3manager LOGIN PASSWORD '...';
CREATE DATABASE s3manager OWNER s3manager;
```

## Docker Compose

[`docker-compose.yml`](../docker-compose.yml) runs Postgres, `server` and
`web`. The web container takes the place of an ingress: it mounts
[`deploy/compose/api-proxy.conf`](../deploy/compose/api-proxy.conf) into
`/etc/nginx/s3m.d/`, which proxies `/api/` and `/auth/` to `server:8080`.
Of the app containers only `web` publishes a port; Postgres listens on
`127.0.0.1:5433` for the tests.

### From this checkout

```sh
make up        # builds web-ui/out and target/s3m-app, then the two images
make logs      # server and web
make down      # stop, keep data
make destroy   # stop and delete the database, generated secrets and local S3
```

The stack answers on http://localhost:8080 (`S3M_HTTP_PORT` changes the
port). Sign in as `admin` / `admin` and change the password. Generated secrets
live in the `s3m-appdata` volume.

### With the published images

On a host that should not build anything, replace the two `build:` blocks
with the published images, and set real secrets:

```yaml
  server:
    image: afisme/s3-manager:v0.1.9003
    environment:
      S3M_DATABASE__URL: postgres://s3m:${POSTGRES_PASSWORD}@postgres:5432/s3m
      S3M_DATA_DIR: /data
      S3M_BOOTSTRAP__ADMIN_PASSWORD: ${ADMIN_PASSWORD}
      S3M_S3__ALLOW_PRIVATE_ENDPOINTS: "false"
      S3M_S3__ALLOW_INSECURE_ENDPOINTS: "false"
  web:
    image: afisme/s3-manager-web:latest
```

Pin the server to a release tag; the server and web versions are independent.
Put TLS in front of the `web` port (Caddy, Traefik, a Cloudflare Tunnel) and
make that proxy overwrite `X-Forwarded-For`. `api-proxy.conf` forwards the
address it sees to the server; the server believes it only when
`S3M_SERVER__TRUSTED_PROXIES` covers the Compose network the `web` container
is on. Without that the login limit counts the `web` container, not each
client.

Back up the Postgres volume and `s3m-appdata` together.

## Kubernetes

The manifests below are a working starting point. Replace the hostname and
the Secret values; the rest is what the production deployment uses.

### Secret

```sh
kubectl create namespace s3-manager
kubectl -n s3-manager create secret generic s3-manager-secrets \
  --from-literal=S3M_DATABASE__URL='postgres://s3manager:...@db-host:5432/s3manager' \
  --from-literal=S3M_JWT__SECRET="$(openssl rand -base64 48)" \
  --from-literal=S3M_AUDIT__CHAIN_KEY="$(openssl rand -base64 32)" \
  --from-file=S3M_ENCRYPTION__PRIVATE_KEY=key.pem \
  --from-literal=S3M_BOOTSTRAP__ADMIN_PASSWORD='...'
```

Keep a copy of these values outside the cluster. The pod has no data
directory, so the Secret is the only place they exist.

### Workloads

```yaml
apiVersion: apps/v1
kind: Deployment
metadata: { name: server, namespace: s3-manager }
spec:
  replicas: 1
  strategy: { type: Recreate }   # migrations run at start; never two versions at once
  selector: { matchLabels: { app: server } }
  template:
    metadata: { labels: { app: server } }
    spec:
      securityContext:
        runAsNonRoot: true
        runAsUser: 65532
        seccompProfile: { type: RuntimeDefault }
      terminationGracePeriodSeconds: 20   # the audit writer flushes for up to 10 s
      containers:
        - name: server
          image: afisme/s3-manager:v0.1.9003
          envFrom: [{ secretRef: { name: s3-manager-secrets } }]
          env:
            - { name: S3M_SERVER__PORT, value: "8080" }
            # Pod CIDR of the ingress/gateway pods: their X-Real-IP keys the login limit.
            - { name: S3M_SERVER__TRUSTED_PROXIES, value: "192.168.0.0/16" }
            - { name: S3M_S3__ALLOW_PRIVATE_ENDPOINTS, value: "false" }
            - { name: S3M_S3__ALLOW_INSECURE_ENDPOINTS, value: "false" }
          ports: [{ containerPort: 8080 }]
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: { drop: [ALL] }
          startupProbe:   { httpGet: { path: /health, port: 8080 }, periodSeconds: 3, failureThreshold: 40 }
          readinessProbe: { httpGet: { path: /health, port: 8080 }, periodSeconds: 10 }
          livenessProbe:  { httpGet: { path: /health, port: 8080 }, periodSeconds: 20 }
          resources:
            requests: { cpu: 50m, memory: 64Mi }
            limits: { memory: 512Mi }   # upload part buffers, up to 16 uploads at once
---
apiVersion: v1
kind: Service
metadata: { name: server, namespace: s3-manager }
spec:
  selector: { app: server }
  ports: [{ port: 8080 }]
---
apiVersion: apps/v1
kind: Deployment
metadata: { name: web, namespace: s3-manager }
spec:
  replicas: 1
  strategy: { rollingUpdate: { maxUnavailable: 0, maxSurge: 1 } }
  selector: { matchLabels: { app: web } }
  template:
    metadata: { labels: { app: web } }
    spec:
      securityContext:
        runAsNonRoot: true
        runAsUser: 101
        seccompProfile: { type: RuntimeDefault }
      containers:
        - name: web
          image: afisme/s3-manager-web:latest
          ports: [{ containerPort: 8080 }]
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: { drop: [ALL] }
          volumeMounts: [{ name: tmp, mountPath: /tmp }]
          readinessProbe: { httpGet: { path: /healthz, port: 8080 } }
          livenessProbe:  { httpGet: { path: /healthz, port: 8080 } }
          resources:
            requests: { cpu: 10m, memory: 16Mi }
            limits: { memory: 64Mi }
      volumes:
        - { name: tmp, emptyDir: { sizeLimit: 64Mi } }
---
apiVersion: v1
kind: Service
metadata: { name: web, namespace: s3-manager }
spec:
  selector: { app: web }
  ports: [{ port: 8080 }]
```

### Ingress

With ingress-nginx:

```yaml
apiVersion: networking.k8s.io/v1
kind: Ingress
metadata:
  name: s3-manager
  namespace: s3-manager
  annotations:
    nginx.ingress.kubernetes.io/proxy-body-size: "110m"
    nginx.ingress.kubernetes.io/proxy-request-buffering: "off"
    nginx.ingress.kubernetes.io/proxy-buffering: "off"
    nginx.ingress.kubernetes.io/proxy-read-timeout: "3600"
    nginx.ingress.kubernetes.io/proxy-send-timeout: "3600"
spec:
  ingressClassName: nginx
  rules:
    - host: files.example.com
      http:
        paths:
          - { path: /api/,  pathType: Prefix, backend: { service: { name: server, port: { number: 8080 } } } }
          - { path: /auth/, pathType: Prefix, backend: { service: { name: server, port: { number: 8080 } } } }
          - { path: /,      pathType: Prefix, backend: { service: { name: web,    port: { number: 8080 } } } }
```

Add a TLS block (or terminate TLS before the ingress). More hostnames are
more rules with the same three paths. Check that the ingress sets `X-Real-IP` to
the address it saw, and that `S3M_SERVER__TRUSTED_PROXIES` covers the ingress
pods (see [Routing](#routing)).

### Deploying from CI

The workflows roll out new images with `kubectl set image` and
`kubectl rollout status`. They sign in as a service account that may only do
that in the namespace:

```yaml
apiVersion: v1
kind: ServiceAccount
metadata: { name: ci-deployer, namespace: s3-manager }
---
apiVersion: v1
kind: Secret
metadata:
  name: ci-deployer-token
  namespace: s3-manager
  annotations: { kubernetes.io/service-account.name: ci-deployer }
type: kubernetes.io/service-account-token
---
apiVersion: rbac.authorization.k8s.io/v1
kind: Role
metadata: { name: ci-deployer, namespace: s3-manager }
rules:
  - { apiGroups: ["apps"], resources: ["deployments"], verbs: ["get", "list", "watch", "patch"] }
  - { apiGroups: ["apps"], resources: ["replicasets"], verbs: ["get", "list", "watch"] }
  - { apiGroups: [""], resources: ["pods"], verbs: ["get", "list", "watch"] }
---
apiVersion: rbac.authorization.k8s.io/v1
kind: RoleBinding
metadata: { name: ci-deployer, namespace: s3-manager }
subjects: [{ kind: ServiceAccount, name: ci-deployer, namespace: s3-manager }]
roleRef: { apiGroup: rbac.authorization.k8s.io, kind: Role, name: ci-deployer }
```

Then set the repository secrets (`gh` reads the value from stdin, so nothing
lands in the shell history or the logs):

```sh
R=<owner>/s3-manager
kubectl config view --raw --minify -o jsonpath='{.clusters[0].cluster.server}' | gh secret set KUBE_SERVER -R $R
kubectl config view --raw --minify -o jsonpath='{.clusters[0].cluster.certificate-authority-data}' | gh secret set KUBE_CA_DATA -R $R
kubectl -n s3-manager get secret ci-deployer-token -o jsonpath='{.data.token}' | base64 -d | gh secret set KUBE_TOKEN -R $R
printf '%s' afisme | gh secret set DOCKER_USERNAME -R $R
gh secret set DOCKER_TOKEN -R $R    # Docker Hub access token: Read, Write, Delete
```

The API server URL is a secret of its own because the repository and its
Actions logs are public; `.github/scripts/kubeconfig.sh` also masks the host
in kubectl's error messages. Once CI manages the image fields, apply the
manifests again only with the digests that are running, or the Deployments
go back to `latest`.

## Releasing

| Part | Trigger | Image tags | Workflow |
|---|---|---|---|
| server | push a `v*` tag equal to the root `Cargo.toml` version | `vX.Y.Z`, `latest` | `.github/workflows/server.yml` |
| web | push to `main` touching `web-ui/` (not `*.md`) | `sha-<commit>`, `latest` | `.github/workflows/web.yml` |

Each run tests the part, pushes the image, keeps the newest four tags of that
kind plus `latest`, and rolls the Deployment to the new digest. A manual run
of `server.yml` on a tag redeploys that release; a manual run of `web.yml` on
`main` redeploys the UI. Version numbers follow the rules in
[`AGENTS.md`](../AGENTS.md).

## Building the images

```sh
make static                                   # web-ui/out and target/s3m-app
docker build -t s3-manager .                  # server
docker build -t s3-manager-web web-ui         # web
```

`make static` needs Rust with the `x86_64-unknown-linux-musl` target and Node
22 or later. The server's build context is the repository root with only
`target/s3m-app` let through by `.dockerignore`; the web context is `web-ui/`
with only `out/` and `nginx.conf`.
