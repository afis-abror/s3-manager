//! `archive_tickets` table.

use sea_orm::entity::prelude::*;

/// One row of `archive_tickets`.
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "archive_tickets")]
pub struct Model {
    /// Ticket token.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    /// Requesting user.
    pub user_id: String,
    /// Server.
    pub server_id: String,
    /// Bucket.
    pub bucket: String,
    /// Selected keys and the zip file name.
    pub payload: Json,
    /// Epoch ms.
    pub expires_at: i64,
}

/// No relations are declared; joins are written as explicit queries.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
