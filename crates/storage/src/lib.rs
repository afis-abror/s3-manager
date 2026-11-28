//! PostgreSQL persistence built on SeaORM.
//!
//! [`Store`] owns the connection and exposes typed queries, split by area
//! across modules. [`Store::connect`] runs the migrations in [`migration`] and
//! seeds the built-in roles and the first admin account.

pub mod audit;
#[allow(unused_qualifications, reason = "SeaORM derive output")]
pub mod entity;
pub mod migration;
pub mod password;
mod secrets;
mod servers;
mod sessions;
mod tickets;
mod users;

pub use audit::{AuditFilter, AuditRow, NewAuditRow};
pub use servers::{AuditLevel, AuditSettings, NewServer, ServerRow, ShareRow, SubjectHit};
pub use sessions::SessionRow;
pub use tickets::ArchiveTicket;
pub use users::{NewUser, RoleDraft, UserPatch};

use domain::{Error, Result};
use sea_orm::{ConnectOptions, Database, DatabaseConnection};
use sea_orm_migration::MigratorTrait;

/// Username of the account seeded on an empty database.
pub const DEFAULT_ADMIN_USERNAME: &str = "admin";
/// Password of that account unless `S3M_BOOTSTRAP__ADMIN_PASSWORD` is set.
pub const DEFAULT_ADMIN_PASSWORD: &str = "admin";

pub(crate) fn db_err(e: sea_orm::DbErr) -> Error {
    Error::Storage(e.to_string())
}

pub(crate) fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// The persistence facade.
#[derive(Clone, Debug)]
pub struct Store {
    conn: DatabaseConnection,
}

impl Store {
    /// Connect, run migrations and seed defaults.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] when the database is unreachable or a
    /// migration fails.
    pub async fn connect(
        database_url: &str,
        max_connections: u32,
        admin_password: Option<&str>,
    ) -> Result<Self> {
        let mut opts = ConnectOptions::new(database_url.to_owned());
        opts.max_connections(max_connections).sqlx_logging(false);
        let conn = Database::connect(opts).await.map_err(db_err)?;
        let store = Self { conn };
        store.migrate().await?;
        store
            .seed_defaults(admin_password.unwrap_or(DEFAULT_ADMIN_PASSWORD))
            .await?;
        Ok(store)
    }

    /// Wrap an existing connection (tests).
    #[must_use]
    pub fn from_conn(conn: DatabaseConnection) -> Self {
        Self { conn }
    }

    /// The underlying connection.
    #[must_use]
    pub fn conn(&self) -> &DatabaseConnection {
        &self.conn
    }

    /// Apply pending migrations.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] when a migration fails.
    pub async fn migrate(&self) -> Result<()> {
        migration::Migrator::up(&self.conn, None)
            .await
            .map_err(|e| Error::Storage(format!("migration failed: {e}")))
    }

    /// Check the database answers.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] when it does not.
    pub async fn ping(&self) -> Result<()> {
        self.conn.ping().await.map_err(db_err)
    }
}
