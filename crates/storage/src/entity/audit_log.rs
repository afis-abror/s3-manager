//! `audit_log` table.

use sea_orm::entity::prelude::*;

/// One row of `audit_log`.
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "audit_log")]
pub struct Model {
    /// Row id.
    #[sea_orm(primary_key)]
    pub id: i64,
    /// Server the row belongs to (no FK: rows outlive the server).
    pub server_id: String,
    /// Position in the server chain, from 1.
    pub seq: i64,
    /// Epoch ms.
    pub at: i64,
    /// Acting user, if any.
    pub actor_id: Option<String>,
    /// Actor username at the time.
    pub actor_name: String,
    /// Action name, e.g. `object.delete`.
    pub action: String,
    /// Bucket, if the action was inside one.
    pub bucket: Option<String>,
    /// Object key or other target.
    pub target: Option<String>,
    /// Extra detail.
    pub detail: Json,
    /// False when the outcome of the S3 call is unknown.
    pub confirmed: bool,
    /// Hash of the previous row (empty for the first).
    pub prev_hash: String,
    /// HMAC of this row chained to `prev_hash`.
    pub hash: String,
}

/// No relations are declared; joins are written as explicit queries.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
