//! Fingerprints of instance secrets, so the app refuses to start with a key
//! that silently differs from the one data was written with.

use crate::entity::instance_secrets;
use crate::{db_err, Store};
use domain::{now_ms, Result};
use sea_orm::sea_query::OnConflict;
use sea_orm::{EntityTrait, Set};

impl Store {
    /// The recorded fingerprint for a secret, if any.
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn secret_fingerprint(&self, name: &str) -> Result<Option<String>> {
        Ok(instance_secrets::Entity::find_by_id(name)
            .one(&self.conn)
            .await
            .map_err(db_err)?
            .map(|m| m.fingerprint))
    }

    /// Record or replace a secret's fingerprint.
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn record_secret_fingerprint(&self, name: &str, fingerprint: &str) -> Result<()> {
        instance_secrets::Entity::insert(instance_secrets::ActiveModel {
            name: Set(name.to_owned()),
            fingerprint: Set(fingerprint.to_owned()),
            created_at: Set(now_ms()),
        })
        .on_conflict(
            OnConflict::column(instance_secrets::Column::Name)
                .update_column(instance_secrets::Column::Fingerprint)
                .to_owned(),
        )
        .exec_without_returning(&self.conn)
        .await
        .map_err(db_err)?;
        Ok(())
    }
}
