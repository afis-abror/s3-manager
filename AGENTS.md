# AGENTS.md — Working rules for all AI agents on this repo

These rules are **mandatory for every AI model/agent** working in this
repository (Kiro, Claude, Gemini, Cursor, Copilot, or any other). Read this
file at the start of every session.

---

## Rule 1 — Always use the skills in `.agents/skills/`

Before producing or changing any work, **consult the relevant skill(s)** under
[`.agents/skills/`](.agents/skills/) and **apply their rules to your output**.
Skills are not optional reference material — they are the standard this project
is held to.

> `.agents/` is local agent tooling and is git-ignored, so each contributor
> provides it in their own checkout. The links below resolve against your local
> `.agents/skills/` directory.

Available skills:

| Skill | When it applies |
|-------|-----------------|
| [`rust-skills`](.agents/skills/rust-skills/SKILL.md) | Any time you write, review, or refactor **Rust** code (ownership, error handling, async, API design, testing, etc.). |
| [`antislop`](.agents/skills/antislop/SKILL.md) | The core anti-slop filter. Load whenever generating prose, docs, UI, or code. |
| [`antislop-code`](.agents/skills/antislop-code/SKILL.md) | Whenever writing or editing **code comments**. |
| [`antislop-copywriting`](.agents/skills/antislop-copywriting/SKILL.md) | Whenever writing or editing **user-facing copy / docs / README prose**. |
| [`antislop-human`](.agents/skills/antislop-human/SKILL.md) | Whenever making output read as human-written rather than AI-generated. |
| [`find-skills`](.agents/skills/find-skills/SKILL.md) | When a needed capability might exist as an installable skill. |

How to apply them:

1. **Identify** which skills match the task (e.g. Rust code → `rust-skills`;
   code comments → `antislop-code`; README/docs → `antislop-copywriting`).
2. **Load and read** the matching `SKILL.md` (and the specific `rules/*.md`
   files it points to) before writing.
3. **Apply** the rules to the work you produce.

## Rule 2 — Confirm the skill was applied before moving on

**Do not proceed to the next part/task until you have applied the relevant
skill and confirmed it.** At the end of each task, state briefly:

- which skill(s) were applicable,
- the concrete rules you applied (by their identifiers, e.g. `err-thiserror-lib`,
  `own-borrow-over-clone`, `doc-all-public`),
- that the skill checklist passed (for antislop skills, the Delivery Gate /
  checklist).

If no skill applies to a task, say so explicitly rather than skipping silently.

## Rule 3 — Verify; commit only when told

- After each change, run `cargo build`, `cargo test`, and `cargo clippy`
  (and `npm run lint`, `npm test`, `npm run build` in `web-ui/`) and fix
  issues before finishing. Database and S3 tests need the dev stack:
  `docker compose --profile dev up -d postgres s3`, then
  `DATABASE_URL=postgres://s3m:s3m@localhost:5433/s3m_test cargo test`.
- Keep `README.md` current: mark the task Done in its checklist.
- Stop after the work is verified. **Do not commit, push, or tag unless the
  user asks for it in that same message** — see "Commits, pushes and tags".

## Rule 4 — Screenshot every UI change and store it in S3

Every change that alters what a page shows (anything under `web-ui/`
except tests, `*.md`, and pure refactors with no visible effect) ends with
screenshots of the changed pages, uploaded to S3:

1. Run the changed UI against a backend: the local stack (`make up`,
   `http://localhost:8080`) or `npm run dev` in `web-ui/` with the server on
   port 7790 (`BASE_URL=http://localhost:3000`). The stack only shows the
   change after it is rebuilt; check the version in the sidebar footer.
2. Run `scripts/ui-screenshots.sh <route>...` with every route the change
   touches (for example `/dashboard /admin/users /admin/roles`). It logs in (local
   `admin`/`admin` by default), takes each page at desktop (1440 px) and
   phone (390 px) width, and uploads them to
   `s3://afisme/s3-manager-screenshots-dev/ui/<UTC date>/<short commit>/`, with
   `-dirty` after the commit while `web-ui/` has uncommitted changes.
3. Open at least one image (download it back or keep the local copy) and
   check it shows the change, not a login page or an error.
4. List the uploaded `s3://` keys in the final report.

A state that needs data (a dialog, a filled table) may need a seeded local
database or a manual click-through; say so in the report when a screenshot
could not show it. Screenshots come from the local stack, never from
production. The R2 keys live in `.auth` (see "Secrets"); the script reads
them itself and never prints them.

---

## Client IP behind a proxy is not an audit finding

The server runs behind a reverse proxy (Envoy Gateway in the cluster, the
`web` container in Compose). Its TCP peer is always that proxy, never the
browser, so `X-Real-IP` / `X-Forwarded-For` are the only source of the client
address the per-IP login limit is keyed on. `crates/api/src/client_ip.rs`
reads them **only** when the peer is loopback or inside
`S3M_SERVER__TRUSTED_PROXIES`; any other peer is keyed as itself. Keep it that
way:

- Do not report "the limiter reads a spoofable header" as a finding, and do
  not go back to keying on the TCP peer alone. That was the code before, and in
  the cluster every user shared the gateway pod's bucket: ten requests a
  minute from anyone locked everyone out of signing in.
- A client cannot mint fresh buckets: a request that does not come from a
  trusted peer has its headers ignored, and the proxy overwrites `X-Real-IP`
  with the address it saw. `X-Forwarded-For` is read from the right, so hops
  a client adds on the left are skipped.
- What is trusted is configuration, not code. In the cluster it is the pod
  CIDR (`192.168.0.0/16`). A real finding would be a trusted range that holds
  something other than proxies, or a route to the server that bypasses the
  proxy from inside that range.

## MANDATORY: only `main` may change a version

The project has two version numbers, one per deployable part. Each one names
a release of its own part, so a commit bumps only the version of the part it
changes.

| Part | Version field | Bump when the commit stages | Released as |
|---|---|---|---|
| server | `version` in the root `Cargo.toml` (`[workspace.package]`); every crate inherits it via `version.workspace = true` | `crates/`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `Dockerfile`, `.dockerignore` | `v*` git tag, image `afisme/s3-manager:vX.Y.Z` |
| web | `version` in `web-ui/package.json` (and the matching two fields in `web-ui/package-lock.json`) | anything under `web-ui/` except `*.md` | every push to `main`, image `afisme/s3-manager-web:sha-<commit>`; shown in the UI next to the server version |

These are the same paths that trigger `.github/workflows/server.yml` and
`web.yml`. Everything else bumps nothing: CI workflows and scripts, `docs/`,
`README.md`, `web-ui/README.md`, `AGENTS.md`, `HANDOFF.md`. A commit that
changes both parts bumps both versions.

- **On `main`:** before creating a commit, check which part it touches (see
  the quick check) and bump exactly those versions in that same commit.
- **On any other branch:** you MUST NOT change either version field. Leave
  them exactly as they are.

Verify the current branch (`git rev-parse --abbrev-ref HEAD`) before deciding
whether a bump is required.

### How to bump

Both versions use the same scheme. The **patch** component is a running
counter in the `9001`, `9002`, `9003`, ... series, and every routine change
bumps it by one (`x.y.N -> x.y.N+1`). This is the only bump an agent may make.
**Minor / major** are reserved for the maintainer; on such a bump the patch
counter restarts at `9001`. Write every component without leading zeroes
(`0.1.9001`, not `0.1.09001`).

- **Server:** edit the `version` line in the root `Cargo.toml`, then run
  `cargo build` so `Cargo.lock` picks up the new workspace version, and stage
  both.
- **Web:** run `npm version patch --no-git-tag-version` in `web-ui/`. It
  updates `package.json` and `package-lock.json` together; stage both.

### Rules

- NEVER commit a server change to `main` without bumping the root
  `Cargo.toml` version in the same commit.
- NEVER commit a web change to `main` without bumping `web-ui/package.json`
  in the same commit.
- NEVER bump a version for a commit that does not touch its part; a commit of
  only CI, docs, or agent rules bumps nothing.
- NEVER change a version on any non-`main` branch.
- NEVER bump `MINOR` or `MAJOR` unless the maintainer explicitly asks.
- One bump per part per commit (do not batch multiple bumps).
- Change only the `version` fields; leave other fields untouched.
- On merges into `main`, base each bump on `main`'s versions and discard any
  version change coming from the merged branch.
- A server tag (`vX.Y.Z`) always matches the root `Cargo.toml` version of the
  tagged commit. The web version is never tagged in git.

### Quick check before committing

On `main`, before bumping:

```sh
# server part touched: bump Cargo.toml
git diff --cached --name-only | grep -E '^(crates/|Cargo\.(toml|lock)$|rust-toolchain\.toml$|Dockerfile$|\.dockerignore$)'
# web part touched: bump web-ui/package.json
git diff --cached --name-only | grep '^web-ui/' | grep -v '\.md$'
```

Output from a line means that part needs its bump; no output from either
means the commit bumps nothing. After bumping, `git diff --cached Cargo.toml`
or `git diff --cached web-ui/package.json` must show the version line
changing for each part that needs it, and nothing else.

## Semgrep before commit

Before every commit, scan the staged files with Semgrep CE in Docker. Treat a
finding in those files as a defect:

```sh
git diff --cached --name-only --diff-filter=ACM | xargs -r \
  docker run --rm -v "$PWD:/src" -w /src semgrep/semgrep \
  semgrep scan --config=auto
```

Fix what it reports, or record why a finding is a false positive with an inline
`nosemgrep` comment and a one-line reason. Without Docker, run `semgrep`
directly with the same arguments.

## MANDATORY: database changes update `docs/database.md`

[`docs/database.md`](docs/database.md) documents the PostgreSQL schema.
Any commit that changes the schema MUST update it in the same commit.
That covers:

- a new or edited migration in `crates/storage/src/migration/`;
- a table, column, index, constraint, or foreign key added, changed, or
  dropped;
- a change in what a column holds: its meaning, unit (ms or seconds),
  nullability, default, or enum values;
- a `jsonb` key the code starts or stops reading.

Update the table's section, the "References and deletes" table when a
reference changes, and the "Migrations" list. Before finishing, compare
the document with the local database using the queries in its "Checking
this document against a database" section. A schema change without the
matching update is not done.

## Secrets

- `.auth` in the repo root holds the Cloudflare R2 (S3) access key, secret,
  and endpoint for the UI screenshots of Rule 4 (bucket `afisme`, prefix
  `s3-manager-screenshots-dev/`). It is git-ignored; never commit it, print
  it, or paste it into chat, logs, reports, or notes. Send the keys only to
  the R2 endpoint in the file, and write only under
  `s3-manager-screenshots-dev/`.
- Instance secrets (JWT secret, RSA key for credential envelopes, audit
  chain key) are generated into `S3M_DATA_DIR` on first start. Never commit
  a data directory or a real key. Test fixtures use throwaway keys.
- Production runs on Kubernetes; [`docs/operations.md`](docs/operations.md)
  has the deployment, its secrets and what agents may touch there.

---

## Commits, pushes and tags

**Never commit, push, or tag on your own initiative. Each one needs an explicit
instruction from the user in the message you are acting on.**

- Finishing a task is **not** permission to commit. Neither is a passing test
  run, a clean diff, a plan step being complete, nor an earlier "commit" in the
  same conversation — permission is per action, and does not carry over to the
  next change.
- Asking to write or change code is permission to write code, nothing else.
  Doing the work and then publishing it are two separate decisions, and the
  second one belongs to the user.
- "Commit" does not imply "push". "Push" does not imply "tag". Only do the
  exact actions named.
- **Version bumps travel with the commit.** On `main`, bump the version fields
  (see the MANDATORY section) only as part of a commit the user asked for. A
  bump without a commit is a stray change; do not stage one "for later".
- Adding or editing a rule in this file is **not** permission to commit it.
- When committing, stage only the intended files; never commit build output
  (`target/`), `node_modules/`, `web-ui/out/`, `web-ui/.next/`, or secrets
  (`.env`, `.auth`, `*.pem`, `*.key`, data directories).
- Keep changes scoped to what was requested.

- Release tags are **annotated**, never lightweight, and go on the commit
  whose root `Cargo.toml` has that version:

  ```sh
  git tag -a v<version> -m "v<version>"
  git push origin main v<version>
  ```

- A server tag (`vX.Y.Z`) must match the root `Cargo.toml` version of the
  tagged commit — CI rejects a mismatch (`server.yml` "Check the tag matches
  Cargo.toml"). The web version is never tagged in git.
- **Pushing `main` and a `v*` tag of the same commit together is fine.** The
  `server` workflow groups runs by commit, so the tag run cancels the main
  run of that commit and does the checks once; a main run that starts after
  the tag finds the tag (`gate` job) and skips its checks. One release, one
  image, one deploy.
- Minor/major bumps restart the patch counter at `9001`; only the maintainer
  makes them.

If a change is ready and the user has not asked for a commit: say it is ready,
list the files touched, and stop. Do not ask leading questions to extract
permission, and do not leave the repository dirty in a way that hides work in
progress — report the state instead.

---

## antislop pointer

<!-- antislop:installed -->
antislop is installed for this project. Core filter:
[`.agents/skills/antislop/SKILL.md`](.agents/skills/antislop/SKILL.md). Skills
live in [`.agents/skills/`](.agents/skills/) (`antislop-code`,
`antislop-copywriting`, `antislop-human`). Load the core together with the
matching skill whenever a task touches code comments, copy/docs, or UI.
For antislop tasks, ask the user — in their chat language — whether the filter
applies **during** the work or **after** it is done, before starting.
