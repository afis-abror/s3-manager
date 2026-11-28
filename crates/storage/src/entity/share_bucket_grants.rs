//! `share_bucket_grants` table.

use sea_orm::entity::prelude::*;

/// One row of `share_bucket_grants`.
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "share_bucket_grants")]
pub struct Model {
    /// Owning share.
    #[sea_orm(primary_key, auto_increment = false)]
    pub share_id: String,
    /// Bucket name.
    #[sea_orm(primary_key, auto_increment = false)]
    pub bucket_name: String,
    /// `viewer`, `editor` or `manager`.
    pub level: String,
    /// `None` for the whole bucket.
    pub folders: Option<Vec<String>>,
}

/// No relations are declared; joins are written as explicit queries.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
