//! Short-lived tickets for zip downloads. The browser navigates to the zip URL
//! directly, so it cannot send the bearer token; the ticket stands in for it.

use crate::entity::archive_tickets;
use crate::{db_err, Store};
use domain::{now_ms, Result};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};

/// A stored ticket.
#[derive(Debug, Clone)]
pub struct ArchiveTicket {
    /// Token, also the URL segment.
    pub id: String,
    /// Requesting user.
    pub user_id: String,
    /// Server.
    pub server_id: String,
    /// Bucket.
    pub bucket: String,
    /// Selected keys and file name.
    pub payload: serde_json::Value,
    /// Epoch ms.
    pub expires_at: i64,
}

impl Store {
    /// Store a ticket.
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn create_ticket(&self, t: &ArchiveTicket) -> Result<()> {
        archive_tickets::ActiveModel {
            id: Set(t.id.clone()),
            user_id: Set(t.user_id.clone()),
            server_id: Set(t.server_id.clone()),
            bucket: Set(t.bucket.clone()),
            payload: Set(t.payload.clone()),
            expires_at: Set(t.expires_at),
        }
        .insert(&self.conn)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    /// Load an unexpired ticket.
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn get_ticket(&self, id: &str) -> Result<Option<ArchiveTicket>> {
        Ok(archive_tickets::Entity::find_by_id(id)
            .filter(archive_tickets::Column::ExpiresAt.gt(now_ms()))
            .one(&self.conn)
            .await
            .map_err(db_err)?
            .map(|m| ArchiveTicket {
                id: m.id,
                user_id: m.user_id,
                server_id: m.server_id,
                bucket: m.bucket,
                payload: m.payload,
                expires_at: m.expires_at,
            }))
    }

    /// Delete a stored ticket (consumed on redemption).
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn delete_ticket(&self, id: &str) -> Result<()> {
        archive_tickets::Entity::delete_by_id(id)
            .exec(&self.conn)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    /// Delete expired tickets.
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn prune_tickets(&self) -> Result<u64> {
        let res = archive_tickets::Entity::delete_many()
            .filter(archive_tickets::Column::ExpiresAt.lte(now_ms()))
            .exec(&self.conn)
            .await
            .map_err(db_err)?;
        Ok(res.rows_affected)
    }
}
