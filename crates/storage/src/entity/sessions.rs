//! `sessions` table.

use sea_orm::entity::prelude::*;

/// One row of `sessions`.
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "sessions")]
pub struct Model {
    /// Session id, carried in the JWT as `sid`.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    /// Owner.
    pub user_id: String,
    /// Browser user agent at sign-in.
    pub user_agent: String,
    /// Epoch ms.
    pub created_at: i64,
    /// Epoch ms of the last authenticated request (throttled).
    pub last_seen_at: i64,
    /// Epoch ms.
    pub expires_at: i64,
    /// Epoch ms, set when signed out or revoked.
    pub revoked_at: Option<i64>,
}

/// A session belongs to one user.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// The session's owner.
    #[sea_orm(
        belongs_to = "super::users::Entity",
        from = "Column::UserId",
        to = "super::users::Column::Id"
    )]
    User,
}

impl Related<super::users::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::User.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
