//! `instance_secrets` table.

use sea_orm::entity::prelude::*;

/// One row of `instance_secrets`.
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "instance_secrets")]
pub struct Model {
    /// Secret name.
    #[sea_orm(primary_key, auto_increment = false)]
    pub name: String,
    /// SHA-256 fingerprint of the secret.
    pub fingerprint: String,
    /// Epoch ms.
    pub created_at: i64,
}

/// No relations are declared; joins are written as explicit queries.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
