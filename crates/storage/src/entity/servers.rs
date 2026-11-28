//! `servers` table.

use sea_orm::entity::prelude::*;

/// One row of `servers`.
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "servers")]
pub struct Model {
    /// Server id.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    /// Display name.
    pub name: String,
    /// `s3`, `r2` or `other`.
    pub provider: String,
    /// Sealed credential envelope.
    pub credentials: String,
    /// User id the envelope is bound to (its AAD).
    pub sealed_by: String,
    /// Creator.
    pub owner_id: String,
    /// Limit everyone, including the owner, to `allowed_buckets`.
    pub restricted_buckets: bool,
    /// Bucket allow-list.
    pub allowed_buckets: Vec<String>,
    /// Provider capabilities (writable, delete protection, notice).
    pub capabilities: Json,
    /// Whether activity is logged.
    pub audit_enabled: bool,
    /// `all` or `changes`.
    pub audit_level: String,
    /// Days to keep log rows.
    pub audit_retention_days: i32,
    /// Lowest server level that can read the log.
    pub audit_view_level: String,
    /// Lowest server level that can change log settings.
    pub audit_manage_level: String,
    /// Epoch ms.
    pub created_at: i64,
    /// Epoch ms.
    pub updated_at: i64,
}

/// No relations are declared; joins are written as explicit queries.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
