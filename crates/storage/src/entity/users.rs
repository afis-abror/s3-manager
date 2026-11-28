//! `users` table.

use sea_orm::entity::prelude::*;

/// One row of `users`.
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "users")]
pub struct Model {
    /// User id.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    /// Unique login name.
    pub username: String,
    /// Contact email.
    pub email: String,
    /// Display name.
    pub name: String,
    /// Argon2 hash.
    pub password: String,
    /// Role held.
    pub role_id: String,
    /// Disabled users cannot sign in.
    pub disabled: bool,
    /// Epoch ms.
    pub created_at: i64,
    /// Epoch ms.
    pub updated_at: i64,
}

/// No relations are declared; joins are written as explicit queries.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
