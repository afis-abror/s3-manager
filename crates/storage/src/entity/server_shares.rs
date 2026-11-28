//! `server_shares` table.

use sea_orm::entity::prelude::*;

/// One row of `server_shares`.
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "server_shares")]
pub struct Model {
    /// Share id.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    /// Shared server.
    pub server_id: String,
    /// `user` or `role`.
    pub subject_type: String,
    /// User or role id.
    pub subject_id: String,
    /// `viewer`, `editor` or `manager`.
    pub level: String,
    /// Reach every bucket at `level`.
    pub all_buckets: bool,
    /// User who created the share.
    pub created_by: String,
    /// Epoch ms.
    pub created_at: i64,
    /// Epoch ms.
    pub updated_at: i64,
}

/// No relations are declared; joins are written as explicit queries.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
