# Database

PostgreSQL schema of s3-manager, after migration `m0001_initial`. Migrations
live in [`crates/storage/src/migration/`](../crates/storage/src/migration/) and
run on every start. Entities are in
[`crates/storage/src/entity/`](../crates/storage/src/entity/).

## Conventions

- Ids are `TEXT` UUIDs, except the built-in roles `admin` and `user`.
- Timestamps are epoch **milliseconds** in `BIGINT` columns ending in `_at`.
- Enums are lowercase `TEXT` with a `CHECK` where the set is closed. The API
  sends access levels upper case (`VIEWER`); the database stores them lower case.
- Permission lists are `TEXT[]` of permission ids such as `server.create`.
  The code ignores ids it does not know, so removing a permission needs no
  data migration.

## Relationships

- A user holds exactly one role (`users.role_id`).
- A server has one owner (`servers.owner_id`), the user who connected it.
- A share opens a server to one subject: a user or a role
  (`server_shares.subject_type`, `subject_id`). The subject column is
  polymorphic, so it has no foreign key; the storage code deletes a
  subject's shares together with the user or role.
- A share either reaches every bucket (`all_buckets`) or lists buckets in
  `share_bucket_grants`, each with its own level and folder limit.
- Activity log rows and chain heads name a server by id without a foreign
  key, so the log survives the server's deletion.

## Tables

### roles

| Column | Type | Notes |
|---|---|---|
| id | text PK | `admin`, `user`, or a UUID |
| name | text unique | |
| description | text | |
| builtin | boolean | built-in roles cannot be deleted; `admin` cannot be edited |
| permissions | text[] | ignored for `admin`, which always holds every permission |
| created_at, updated_at | bigint | ms |

### users

| Column | Type | Notes |
|---|---|---|
| id | text PK | |
| username | text unique | 3 to 64 of `[A-Za-z0-9._-]` |
| email | text | informational; no mail is sent |
| name | text | display name |
| password | text | Argon2id PHC string |
| role_id | text FK → roles(id) | `ON DELETE RESTRICT` |
| disabled | boolean | disabled users cannot sign in; disabling revokes their sessions |
| created_at, updated_at | bigint | ms |

Index: `users_role_id_idx (role_id)`.

### sessions

| Column | Type | Notes |
|---|---|---|
| id | text PK | carried in the JWT as `sid` |
| user_id | text FK → users(id) | `ON DELETE CASCADE` |
| user_agent | text | at sign-in, at most 512 characters |
| created_at | bigint | ms; sensitive actions need a session under 24 hours old |
| last_seen_at | bigint | ms; written at most once a minute |
| expires_at | bigint | ms |
| revoked_at | bigint null | ms; set on sign-out or revoke |

Index: `sessions_user_id_idx (user_id)`.

### servers

| Column | Type | Notes |
|---|---|---|
| id | text PK | |
| name | text | |
| provider | text | `s3`, `r2`, `other` |
| credentials | text | sealed envelope, see [notes](notes.md#credentials-are-sealed-not-end-to-end-encrypted) |
| sealed_by | text | user id the envelope is bound to (its AES-GCM associated data) |
| owner_id | text FK → users(id) | `ON DELETE RESTRICT`: delete or hand over servers before the user |
| restricted_buckets | boolean | when true, everyone (the owner too) reaches only `allowed_buckets` |
| allowed_buckets | text[] | |
| capabilities | jsonb | keys `writable`, `deleteProtection`, `notice` |
| audit_enabled | boolean | default true |
| audit_level | text | `all` or `changes` (default) |
| audit_retention_days | integer | default from `S3M_AUDIT__RETENTION_DAYS` |
| audit_view_level | text | lowest server level that reads the log, default `manager` |
| audit_manage_level | text | lowest level that changes log settings, default `owner` |
| created_at, updated_at | bigint | ms |

Index: `servers_owner_id_idx (owner_id)`.

### server_shares

| Column | Type | Notes |
|---|---|---|
| id | text PK | |
| server_id | text FK → servers(id) | `ON DELETE CASCADE` |
| subject_type | text | `user` or `role` |
| subject_id | text | user or role id, no FK |
| level | text | `viewer`, `editor`, `manager` |
| all_buckets | boolean | reach every bucket at `level` |
| created_by | text | user id |
| created_at, updated_at | bigint | ms |

Unique: `(server_id, subject_type, subject_id)`. Index:
`server_shares_subject_idx (subject_type, subject_id)`.

### share_bucket_grants

| Column | Type | Notes |
|---|---|---|
| share_id | text FK → server_shares(id) | `ON DELETE CASCADE` |
| bucket_name | text | |
| level | text | `viewer`, `editor`, `manager`; never above the share's level |
| folders | text[] null | null for the whole bucket; else prefixes ending in `/` |

Primary key: `(share_id, bucket_name)`. Check: `folders IS NULL OR level <> 'manager'`.

### audit_log

| Column | Type | Notes |
|---|---|---|
| id | bigserial PK | |
| server_id | text | no FK |
| seq | bigint | position in the server's chain, from 1 |
| at | bigint | ms |
| actor_id | text null | |
| actor_name | text | username at the time |
| action | text | e.g. `object.delete`, `share.put` |
| bucket | text null | |
| target | text null | at most 1024 characters |
| detail | jsonb | flat object; string values at most 1024 characters |
| confirmed | boolean | false when the storage call's outcome is unknown |
| prev_hash | text | empty for the first row |
| hash | text | hex HMAC-SHA256 over the row and `prev_hash` |

Unique: `(server_id, seq)`. Index: `audit_log_server_at_idx (server_id, at DESC)`.

### audit_chain_head

| Column | Type | Notes |
|---|---|---|
| server_id | text PK | |
| seq | bigint | last written seq |
| hash | text | its hash |
| pruned_through_seq | bigint | rows up to here were removed by retention |

Writers lock this row (`SELECT ... FOR UPDATE`) while appending.

### archive_tickets

| Column | Type | Notes |
|---|---|---|
| id | text PK | random token in the zip download URL |
| user_id, server_id, bucket | text | access is checked again on download |
| payload | jsonb | keys `keys` (selected keys) and `filename` |
| expires_at | bigint | ms, five minutes after issue |

Index: `archive_tickets_expires_idx (expires_at)`.

### instance_secrets

| Column | Type | Notes |
|---|---|---|
| name | text PK | `encryption_key`, `audit_chain_key` |
| fingerprint | text | SHA-256 hex |
| created_at | bigint | ms |

## References and deletes

| From | To | On delete |
|---|---|---|
| users.role_id | roles.id | restrict; the API refuses to delete a role still held |
| sessions.user_id | users.id | cascade |
| servers.owner_id | users.id | restrict; the API refuses to delete a user who owns servers |
| server_shares.server_id | servers.id | cascade |
| share_bucket_grants.share_id | server_shares.id | cascade |
| server_shares.subject_id | users.id / roles.id | no FK; deleted by the storage code with the user or role |

## Migrations

| Migration | Change |
|---|---|
| `m0001_initial` | every table above |

## Checking this document against a database

```sh
psql "$DATABASE_URL" -c "SELECT table_name, column_name, data_type, is_nullable
  FROM information_schema.columns WHERE table_schema = 'public' ORDER BY table_name, ordinal_position"
psql "$DATABASE_URL" -c "SELECT conrelid::regclass, conname, pg_get_constraintdef(oid)
  FROM pg_constraint WHERE connamespace = 'public'::regnamespace ORDER BY 1, 2"
psql "$DATABASE_URL" -c "SELECT tablename, indexname, indexdef FROM pg_indexes WHERE schemaname = 'public' ORDER BY 1, 2"
psql "$DATABASE_URL" -c "SELECT version FROM seaql_migrations ORDER BY version"
```

## Keeping this document current

Every commit that changes the schema updates this file in the same commit:
the table section, the "References and deletes" table when a reference
changes, and the "Migrations" list (see `AGENTS.md`).
