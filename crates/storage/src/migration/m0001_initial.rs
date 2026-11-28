//! Initial schema: users and roles, sessions, servers and shares, the
//! activity log, zip tickets and instance secret fingerprints.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub(crate) struct Migration;

const UP: &str = r"
CREATE TABLE IF NOT EXISTS roles (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL UNIQUE,
    description TEXT NOT NULL DEFAULT '',
    builtin     BOOLEAN NOT NULL DEFAULT FALSE,
    permissions TEXT[] NOT NULL DEFAULT '{}',
    created_at  BIGINT NOT NULL,
    updated_at  BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS users (
    id         TEXT PRIMARY KEY,
    username   TEXT NOT NULL UNIQUE,
    email      TEXT NOT NULL DEFAULT '',
    name       TEXT NOT NULL,
    password   TEXT NOT NULL,
    role_id    TEXT NOT NULL REFERENCES roles(id) ON DELETE RESTRICT,
    disabled   BOOLEAN NOT NULL DEFAULT FALSE,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS users_role_id_idx ON users (role_id);

CREATE TABLE IF NOT EXISTS sessions (
    id           TEXT PRIMARY KEY,
    user_id      TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    user_agent   TEXT NOT NULL DEFAULT '',
    created_at   BIGINT NOT NULL,
    last_seen_at BIGINT NOT NULL,
    expires_at   BIGINT NOT NULL,
    revoked_at   BIGINT
);
CREATE INDEX IF NOT EXISTS sessions_user_id_idx ON sessions (user_id);

CREATE TABLE IF NOT EXISTS servers (
    id                   TEXT PRIMARY KEY,
    name                 TEXT NOT NULL,
    provider             TEXT NOT NULL CHECK (provider IN ('s3', 'r2', 'other')),
    credentials          TEXT NOT NULL,
    sealed_by            TEXT NOT NULL,
    owner_id             TEXT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    restricted_buckets   BOOLEAN NOT NULL DEFAULT FALSE,
    allowed_buckets      TEXT[] NOT NULL DEFAULT '{}',
    capabilities         JSONB NOT NULL DEFAULT '{}',
    audit_enabled        BOOLEAN NOT NULL DEFAULT TRUE,
    audit_level          TEXT NOT NULL DEFAULT 'changes' CHECK (audit_level IN ('all', 'changes')),
    audit_retention_days INTEGER NOT NULL DEFAULT 90,
    audit_view_level     TEXT NOT NULL DEFAULT 'manager',
    audit_manage_level   TEXT NOT NULL DEFAULT 'owner',
    created_at           BIGINT NOT NULL,
    updated_at           BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS servers_owner_id_idx ON servers (owner_id);

CREATE TABLE IF NOT EXISTS server_shares (
    id           TEXT PRIMARY KEY,
    server_id    TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    subject_type TEXT NOT NULL CHECK (subject_type IN ('user', 'role')),
    subject_id   TEXT NOT NULL,
    level        TEXT NOT NULL CHECK (level IN ('viewer', 'editor', 'manager')),
    all_buckets  BOOLEAN NOT NULL DEFAULT FALSE,
    created_by   TEXT NOT NULL,
    created_at   BIGINT NOT NULL,
    updated_at   BIGINT NOT NULL,
    UNIQUE (server_id, subject_type, subject_id)
);
CREATE INDEX IF NOT EXISTS server_shares_subject_idx ON server_shares (subject_type, subject_id);

CREATE TABLE IF NOT EXISTS share_bucket_grants (
    share_id    TEXT NOT NULL REFERENCES server_shares(id) ON DELETE CASCADE,
    bucket_name TEXT NOT NULL,
    level       TEXT NOT NULL CHECK (level IN ('viewer', 'editor', 'manager')),
    folders     TEXT[],
    PRIMARY KEY (share_id, bucket_name),
    CHECK (folders IS NULL OR level <> 'manager')
);

CREATE TABLE IF NOT EXISTS audit_log (
    id         BIGSERIAL PRIMARY KEY,
    server_id  TEXT NOT NULL,
    seq        BIGINT NOT NULL,
    at         BIGINT NOT NULL,
    actor_id   TEXT,
    actor_name TEXT NOT NULL,
    action     TEXT NOT NULL,
    bucket     TEXT,
    target     TEXT,
    detail     JSONB NOT NULL DEFAULT '{}',
    confirmed  BOOLEAN NOT NULL DEFAULT TRUE,
    prev_hash  TEXT NOT NULL,
    hash       TEXT NOT NULL,
    UNIQUE (server_id, seq)
);
CREATE INDEX IF NOT EXISTS audit_log_server_at_idx ON audit_log (server_id, at DESC);

CREATE TABLE IF NOT EXISTS audit_chain_head (
    server_id          TEXT PRIMARY KEY,
    seq                BIGINT NOT NULL,
    hash               TEXT NOT NULL,
    pruned_through_seq BIGINT NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS archive_tickets (
    id         TEXT PRIMARY KEY,
    user_id    TEXT NOT NULL,
    server_id  TEXT NOT NULL,
    bucket     TEXT NOT NULL,
    payload    JSONB NOT NULL,
    expires_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS archive_tickets_expires_idx ON archive_tickets (expires_at);

CREATE TABLE IF NOT EXISTS instance_secrets (
    name        TEXT PRIMARY KEY,
    fingerprint TEXT NOT NULL,
    created_at  BIGINT NOT NULL
);
";

const DOWN: &str = r"
DROP TABLE IF EXISTS instance_secrets;
DROP TABLE IF EXISTS archive_tickets;
DROP TABLE IF EXISTS audit_chain_head;
DROP TABLE IF EXISTS audit_log;
DROP TABLE IF EXISTS share_bucket_grants;
DROP TABLE IF EXISTS server_shares;
DROP TABLE IF EXISTS servers;
DROP TABLE IF EXISTS sessions;
DROP TABLE IF EXISTS users;
DROP TABLE IF EXISTS roles;
";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(UP)
            .await
            .map(|_| ())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(DOWN)
            .await
            .map(|_| ())
    }
}
