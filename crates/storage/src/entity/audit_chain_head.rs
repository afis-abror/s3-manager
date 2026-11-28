//! `audit_chain_head` table.

use sea_orm::entity::prelude::*;

/// One row of `audit_chain_head`.
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "audit_chain_head")]
pub struct Model {
    /// Server.
    #[sea_orm(primary_key, auto_increment = false)]
    pub server_id: String,
    /// Last sequence number written.
    pub seq: i64,
    /// Hash of that row.
    pub hash: String,
    /// Rows up to this seq were removed by retention.
    pub pruned_through_seq: i64,
}

/// No relations are declared; joins are written as explicit queries.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
