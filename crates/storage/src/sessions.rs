//! Signed-in sessions. Each JWT carries a session id, so a session can be
//! revoked before its token expires.

use crate::entity::{sessions, users};
use crate::{db_err, new_id, Store};
use domain::{now_ms, Result};
use sea_orm::sea_query::Expr;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};
use serde::Serialize;

/// A session as the API returns it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRow {
    /// Session id.
    pub id: String,
    /// Owner.
    pub user_id: String,
    /// Owner's username, for the admin view.
    pub username: String,
    /// Browser user agent at sign-in.
    pub user_agent: String,
    /// Epoch ms.
    pub created_at: i64,
    /// Epoch ms.
    pub last_seen_at: i64,
    /// Epoch ms.
    pub expires_at: i64,
    /// Epoch ms, when revoked.
    pub revoked_at: Option<i64>,
}

impl SessionRow {
    /// Whether the session can still authenticate at `now`.
    #[must_use]
    pub fn is_active(&self, now: i64) -> bool {
        self.revoked_at.is_none() && self.expires_at > now
    }
}

fn row(m: sessions::Model, username: String) -> SessionRow {
    SessionRow {
        id: m.id,
        user_id: m.user_id,
        username,
        user_agent: m.user_agent,
        created_at: m.created_at,
        last_seen_at: m.last_seen_at,
        expires_at: m.expires_at,
        revoked_at: m.revoked_at,
    }
}

/// `last_seen_at` is written at most this often per session.
const TOUCH_INTERVAL_MS: i64 = 60_000;

impl Store {
    /// Start a session for `user_id` lasting `ttl_ms`.
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn create_session(
        &self,
        user_id: &str,
        user_agent: &str,
        ttl_ms: i64,
    ) -> Result<SessionRow> {
        let now = now_ms();
        let m = sessions::ActiveModel {
            id: Set(new_id()),
            user_id: Set(user_id.to_owned()),
            user_agent: Set(user_agent.chars().take(512).collect()),
            created_at: Set(now),
            last_seen_at: Set(now),
            expires_at: Set(now.saturating_add(ttl_ms)),
            revoked_at: Set(None),
        }
        .insert(&self.conn)
        .await
        .map_err(db_err)?;
        Ok(row(m, String::new()))
    }

    /// Load a session.
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn get_session(&self, id: &str) -> Result<Option<SessionRow>> {
        Ok(sessions::Entity::find_by_id(id)
            .one(&self.conn)
            .await
            .map_err(db_err)?
            .map(|m| row(m, String::new())))
    }

    /// Record activity, at most once a minute per session.
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn touch_session(&self, s: &SessionRow) -> Result<()> {
        let now = now_ms();
        if now - s.last_seen_at < TOUCH_INTERVAL_MS {
            return Ok(());
        }
        sessions::Entity::update_many()
            .col_expr(sessions::Column::LastSeenAt, Expr::value(now))
            .filter(sessions::Column::Id.eq(&s.id))
            .exec(&self.conn)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    /// Revoke one session. Returns whether it existed and was active.
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn revoke_session(&self, id: &str) -> Result<bool> {
        let res = sessions::Entity::update_many()
            .col_expr(sessions::Column::RevokedAt, Expr::value(now_ms()))
            .filter(sessions::Column::Id.eq(id))
            .filter(sessions::Column::RevokedAt.is_null())
            .exec(&self.conn)
            .await
            .map_err(db_err)?;
        Ok(res.rows_affected > 0)
    }

    /// Revoke every session of a user, optionally keeping one.
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn revoke_user_sessions(&self, user_id: &str, keep: Option<&str>) -> Result<()> {
        let mut q = sessions::Entity::update_many()
            .col_expr(sessions::Column::RevokedAt, Expr::value(now_ms()))
            .filter(sessions::Column::UserId.eq(user_id))
            .filter(sessions::Column::RevokedAt.is_null());
        if let Some(k) = keep {
            q = q.filter(sessions::Column::Id.ne(k));
        }
        q.exec(&self.conn).await.map_err(db_err)?;
        Ok(())
    }

    /// Active sessions, newest first; all users when `user_id` is `None`.
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn list_sessions(&self, user_id: Option<&str>) -> Result<Vec<SessionRow>> {
        let now = now_ms();
        let mut q = sessions::Entity::find()
            .find_also_related(users::Entity)
            .filter(sessions::Column::RevokedAt.is_null())
            .filter(sessions::Column::ExpiresAt.gt(now))
            .order_by_desc(sessions::Column::LastSeenAt);
        if let Some(u) = user_id {
            q = q.filter(sessions::Column::UserId.eq(u));
        }
        let rows = q.all(&self.conn).await.map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|(s, u)| row(s, u.map(|u| u.username).unwrap_or_default()))
            .collect())
    }

    /// Delete sessions that expired or were revoked more than a day ago.
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn prune_sessions(&self) -> Result<u64> {
        let cutoff = now_ms() - 86_400_000;
        let res = sessions::Entity::delete_many()
            .filter(
                sessions::Column::ExpiresAt
                    .lt(cutoff)
                    .or(sessions::Column::RevokedAt.lt(cutoff)),
            )
            .exec(&self.conn)
            .await
            .map_err(db_err)?;
        Ok(res.rows_affected)
    }
}
