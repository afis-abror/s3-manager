//! Servers (saved S3 connections) and the shares that open them to other
//! users and roles.

use crate::entity::{roles, server_shares, servers, share_bucket_grants, users};
use crate::{db_err, new_id, Store};
use domain::{now_ms, BucketGrant, Error, Provider, Result, ServerRole, ShareInput, ShareSubject};
use sea_orm::sea_query::extension::postgres::PgExpr;
use sea_orm::sea_query::{Expr, OnConflict};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder,
    QuerySelect, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Activity log settings of one server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditSettings {
    /// Whether activity is logged.
    pub enabled: bool,
    /// `ALL` logs reads too; `CHANGES` logs writes only.
    pub level: AuditLevel,
    /// Days to keep rows.
    pub retention_days: u32,
    /// Lowest level that can read the log.
    pub view_role: ServerRole,
    /// Lowest level that can change these settings.
    pub manage_role: ServerRole,
}

/// How much activity is logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AuditLevel {
    /// Reads and writes.
    All,
    /// Writes only.
    Changes,
}

impl AuditLevel {
    fn as_db(self) -> &'static str {
        match self {
            AuditLevel::All => "all",
            AuditLevel::Changes => "changes",
        }
    }

    fn from_db(s: &str) -> Self {
        if s == "all" {
            AuditLevel::All
        } else {
            AuditLevel::Changes
        }
    }
}

/// A stored server.
#[derive(Debug, Clone)]
pub struct ServerRow {
    /// Server id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Provider kind.
    pub provider: Provider,
    /// Sealed credential envelope.
    pub credentials: String,
    /// User id the envelope is bound to.
    pub sealed_by: String,
    /// Creator.
    pub owner_id: String,
    /// Limit everyone to `allowed_buckets`.
    pub restricted_buckets: bool,
    /// Bucket allow-list.
    pub allowed_buckets: Vec<String>,
    /// Provider capabilities.
    pub capabilities: serde_json::Value,
    /// Activity log settings.
    pub audit: AuditSettings,
    /// Epoch ms.
    pub created_at: i64,
}

fn server_row(m: servers::Model) -> ServerRow {
    ServerRow {
        id: m.id,
        name: m.name,
        provider: Provider::from_db(&m.provider),
        credentials: m.credentials,
        sealed_by: m.sealed_by,
        owner_id: m.owner_id,
        restricted_buckets: m.restricted_buckets,
        allowed_buckets: m.allowed_buckets,
        capabilities: m.capabilities,
        audit: AuditSettings {
            enabled: m.audit_enabled,
            level: AuditLevel::from_db(&m.audit_level),
            retention_days: u32::try_from(m.audit_retention_days).unwrap_or(0),
            view_role: ServerRole::from_db(&m.audit_view_level).unwrap_or(ServerRole::Manager),
            manage_role: ServerRole::from_db(&m.audit_manage_level).unwrap_or(ServerRole::Owner),
        },
        created_at: m.created_at,
    }
}

/// Input for a new server.
#[derive(Debug, Clone)]
pub struct NewServer {
    /// Display name.
    pub name: String,
    /// Provider kind.
    pub provider: Provider,
    /// Sealed envelope.
    pub credentials: String,
    /// Creator, who is also the envelope's binding.
    pub owner_id: String,
    /// When set, the server is limited to these buckets.
    pub allowed_buckets: Option<Vec<String>>,
    /// Provider capabilities.
    pub capabilities: serde_json::Value,
    /// Default log retention.
    pub audit_retention_days: u32,
}

/// A share with the subject's display name.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareRow {
    /// Share id.
    pub id: String,
    /// Server.
    pub server_id: String,
    /// User or role the share is for.
    pub subject: ShareSubject,
    /// Username or role name.
    pub subject_name: String,
    /// Level and bucket grants.
    #[serde(flatten)]
    pub share: ShareInput,
    /// Who created it.
    pub created_by: String,
    /// Epoch ms.
    pub created_at: i64,
}

/// A user or role matched by a share search.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubjectHit {
    /// The subject.
    pub subject: ShareSubject,
    /// Username or role name.
    pub name: String,
    /// Display name or description.
    pub detail: String,
}

fn level(s: &str) -> ServerRole {
    ServerRole::from_db(s).unwrap_or(ServerRole::Viewer)
}

impl Store {
    /// How many servers a user owns.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn count_owned_servers(&self, user_id: &str) -> Result<u64> {
        servers::Entity::find()
            .filter(servers::Column::OwnerId.eq(user_id))
            .count(&self.conn)
            .await
            .map_err(db_err)
    }

    /// Store a new server.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn create_server(&self, new: NewServer) -> Result<ServerRow> {
        let now = now_ms();
        let (restricted, allowed) = match new.allowed_buckets {
            Some(list) => (true, list),
            None => (false, vec![]),
        };
        let m = servers::ActiveModel {
            id: Set(new_id()),
            name: Set(new.name),
            provider: Set(new.provider.as_db().to_owned()),
            credentials: Set(new.credentials),
            sealed_by: Set(new.owner_id.clone()),
            owner_id: Set(new.owner_id),
            restricted_buckets: Set(restricted),
            allowed_buckets: Set(allowed),
            capabilities: Set(new.capabilities),
            audit_enabled: Set(true),
            audit_level: Set(AuditLevel::Changes.as_db().to_owned()),
            audit_retention_days: Set(i32::try_from(new.audit_retention_days).unwrap_or(90)),
            audit_view_level: Set(ServerRole::Manager.as_db().to_owned()),
            audit_manage_level: Set(ServerRole::Owner.as_db().to_owned()),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&self.conn)
        .await
        .map_err(db_err)?;
        Ok(server_row(m))
    }

    /// Load one server.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn get_server(&self, id: &str) -> Result<Option<ServerRow>> {
        Ok(servers::Entity::find_by_id(id)
            .one(&self.conn)
            .await
            .map_err(db_err)?
            .map(server_row))
    }

    /// Every server a user can open: owned, shared with them, or shared with
    /// their role. With `all`, every server.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn servers_visible_to(
        &self,
        user_id: &str,
        role_id: &str,
        all: bool,
    ) -> Result<Vec<ServerRow>> {
        let mut q = servers::Entity::find().order_by_asc(servers::Column::Name);
        if !all {
            let shared: Vec<String> = server_shares::Entity::find()
                .select_only()
                .column(server_shares::Column::ServerId)
                .filter(subject_condition(user_id, role_id))
                .into_tuple()
                .all(&self.conn)
                .await
                .map_err(db_err)?;
            q = q.filter(
                Condition::any()
                    .add(servers::Column::OwnerId.eq(user_id))
                    .add(servers::Column::Id.is_in(shared)),
            );
        }
        Ok(q.all(&self.conn)
            .await
            .map_err(db_err)?
            .into_iter()
            .map(server_row)
            .collect())
    }

    /// Rename a server.
    ///
    /// # Errors
    /// Returns [`Error::NotFound`] for an unknown server.
    pub async fn rename_server(&self, id: &str, name: &str) -> Result<()> {
        self.update_server(id, |am| am.name = Set(name.to_owned()))
            .await
    }

    /// Replace a server's credentials, sealed for `sealed_by`.
    ///
    /// # Errors
    /// Returns [`Error::NotFound`] for an unknown server.
    pub async fn set_server_credentials(
        &self,
        id: &str,
        blob: &str,
        sealed_by: &str,
        provider: Provider,
        capabilities: serde_json::Value,
    ) -> Result<()> {
        self.update_server(id, |am| {
            am.credentials = Set(blob.to_owned());
            am.sealed_by = Set(sealed_by.to_owned());
            am.provider = Set(provider.as_db().to_owned());
            am.capabilities = Set(capabilities);
        })
        .await
    }

    /// Replace the bucket allow-list.
    ///
    /// # Errors
    /// Returns [`Error::NotFound`] for an unknown server.
    pub async fn set_allowed_buckets(
        &self,
        id: &str,
        restricted: bool,
        buckets: Vec<String>,
    ) -> Result<()> {
        self.update_server(id, |am| {
            am.restricted_buckets = Set(restricted);
            am.allowed_buckets = Set(buckets);
        })
        .await
    }

    /// Replace the activity log settings.
    ///
    /// # Errors
    /// Returns [`Error::NotFound`] for an unknown server.
    pub async fn set_audit_settings(&self, id: &str, s: &AuditSettings) -> Result<()> {
        self.update_server(id, |am| {
            am.audit_enabled = Set(s.enabled);
            am.audit_level = Set(s.level.as_db().to_owned());
            am.audit_retention_days = Set(i32::try_from(s.retention_days).unwrap_or(i32::MAX));
            am.audit_view_level = Set(s.view_role.as_db().to_owned());
            am.audit_manage_level = Set(s.manage_role.as_db().to_owned());
        })
        .await
    }

    async fn update_server(
        &self,
        id: &str,
        f: impl FnOnce(&mut servers::ActiveModel),
    ) -> Result<()> {
        let Some(m) = servers::Entity::find_by_id(id)
            .one(&self.conn)
            .await
            .map_err(db_err)?
        else {
            return Err(Error::NotFound("Server not found".into()));
        };
        let mut am: servers::ActiveModel = m.into();
        f(&mut am);
        am.updated_at = Set(now_ms());
        am.update(&self.conn).await.map_err(db_err)?;
        Ok(())
    }

    /// Delete a server and its shares. Log rows stay.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn delete_server(&self, id: &str) -> Result<()> {
        servers::Entity::delete_by_id(id)
            .exec(&self.conn)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    /// The shares that apply to a user, grouped by server. Limit to
    /// `server_ids` when given.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn shares_for_user(
        &self,
        user_id: &str,
        role_id: &str,
        server_ids: Option<&[String]>,
    ) -> Result<HashMap<String, Vec<ShareInput>>> {
        let mut q = server_shares::Entity::find().filter(subject_condition(user_id, role_id));
        if let Some(ids) = server_ids {
            q = q.filter(server_shares::Column::ServerId.is_in(ids.iter().cloned()));
        }
        let shares = q.all(&self.conn).await.map_err(db_err)?;
        let grants = self
            .grants_for(shares.iter().map(|s| s.id.clone()).collect())
            .await?;
        let mut out: HashMap<String, Vec<ShareInput>> = HashMap::new();
        for s in shares {
            let input = ShareInput {
                role: level(&s.level),
                all_buckets: s.all_buckets,
                grants: grants.get(&s.id).cloned().unwrap_or_default(),
            };
            out.entry(s.server_id).or_default().push(input);
        }
        Ok(out)
    }

    async fn grants_for(
        &self,
        share_ids: Vec<String>,
    ) -> Result<HashMap<String, Vec<BucketGrant>>> {
        if share_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = share_bucket_grants::Entity::find()
            .filter(share_bucket_grants::Column::ShareId.is_in(share_ids))
            .order_by_asc(share_bucket_grants::Column::BucketName)
            .all(&self.conn)
            .await
            .map_err(db_err)?;
        let mut out: HashMap<String, Vec<BucketGrant>> = HashMap::new();
        for g in rows {
            out.entry(g.share_id).or_default().push(BucketGrant {
                bucket_name: g.bucket_name,
                role: level(&g.level),
                folders: g.folders,
            });
        }
        Ok(out)
    }

    async fn share_rows(&self, shares: Vec<server_shares::Model>) -> Result<Vec<ShareRow>> {
        let grants = self
            .grants_for(shares.iter().map(|s| s.id.clone()).collect())
            .await?;
        let user_ids: Vec<String> = shares
            .iter()
            .filter(|s| s.subject_type == "user")
            .map(|s| s.subject_id.clone())
            .collect();
        let role_ids: Vec<String> = shares
            .iter()
            .filter(|s| s.subject_type == "role")
            .map(|s| s.subject_id.clone())
            .collect();
        let user_names: HashMap<String, String> = users::Entity::find()
            .filter(users::Column::Id.is_in(user_ids))
            .all(&self.conn)
            .await
            .map_err(db_err)?
            .into_iter()
            .map(|u| (u.id, u.username))
            .collect();
        let role_names: HashMap<String, String> = roles::Entity::find()
            .filter(roles::Column::Id.is_in(role_ids))
            .all(&self.conn)
            .await
            .map_err(db_err)?
            .into_iter()
            .map(|r| (r.id, r.name))
            .collect();
        shares
            .into_iter()
            .map(|s| {
                let names = if s.subject_type == "user" {
                    &user_names
                } else {
                    &role_names
                };
                let subject_name = names.get(&s.subject_id).cloned().unwrap_or_default();
                Ok(ShareRow {
                    share: ShareInput {
                        role: level(&s.level),
                        all_buckets: s.all_buckets,
                        grants: grants.get(&s.id).cloned().unwrap_or_default(),
                    },
                    subject: ShareSubject::from_db(&s.subject_type, s.subject_id)?,
                    subject_name,
                    id: s.id,
                    server_id: s.server_id,
                    created_by: s.created_by,
                    created_at: s.created_at,
                })
            })
            .collect()
    }

    /// Every share on a server.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn list_shares(&self, server_id: &str) -> Result<Vec<ShareRow>> {
        let shares = server_shares::Entity::find()
            .filter(server_shares::Column::ServerId.eq(server_id))
            .order_by_asc(server_shares::Column::SubjectType)
            .order_by_asc(server_shares::Column::CreatedAt)
            .all(&self.conn)
            .await
            .map_err(db_err)?;
        self.share_rows(shares).await
    }

    /// One share.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn get_share(&self, id: &str) -> Result<Option<ShareRow>> {
        let Some(s) = server_shares::Entity::find_by_id(id)
            .one(&self.conn)
            .await
            .map_err(db_err)?
        else {
            return Ok(None);
        };
        Ok(self.share_rows(vec![s]).await?.pop())
    }

    /// The share for one subject on a server, if any.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn find_share(
        &self,
        server_id: &str,
        subject: &ShareSubject,
    ) -> Result<Option<ShareRow>> {
        let Some(s) = server_shares::Entity::find()
            .filter(server_shares::Column::ServerId.eq(server_id))
            .filter(server_shares::Column::SubjectType.eq(subject.kind()))
            .filter(server_shares::Column::SubjectId.eq(subject.id()))
            .one(&self.conn)
            .await
            .map_err(db_err)?
        else {
            return Ok(None);
        };
        Ok(self.share_rows(vec![s]).await?.pop())
    }

    /// Whether a subject id refers to an existing user or role.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn subject_exists(&self, subject: &ShareSubject) -> Result<bool> {
        Ok(match subject {
            ShareSubject::User(id) => users::Entity::find_by_id(id)
                .one(&self.conn)
                .await
                .map_err(db_err)?
                .is_some(),
            ShareSubject::Role(id) => roles::Entity::find_by_id(id)
                .one(&self.conn)
                .await
                .map_err(db_err)?
                .is_some(),
        })
    }

    /// Create or replace the share for `subject` on a server.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn put_share(
        &self,
        server_id: &str,
        subject: &ShareSubject,
        share: &ShareInput,
        created_by: &str,
    ) -> Result<ShareRow> {
        let now = now_ms();
        let txn = self.conn.begin().await.map_err(db_err)?;
        server_shares::Entity::insert(server_shares::ActiveModel {
            id: Set(new_id()),
            server_id: Set(server_id.to_owned()),
            subject_type: Set(subject.kind().to_owned()),
            subject_id: Set(subject.id().to_owned()),
            level: Set(share.role.as_db().to_owned()),
            all_buckets: Set(share.all_buckets),
            created_by: Set(created_by.to_owned()),
            created_at: Set(now),
            updated_at: Set(now),
        })
        .on_conflict(
            OnConflict::columns([
                server_shares::Column::ServerId,
                server_shares::Column::SubjectType,
                server_shares::Column::SubjectId,
            ])
            .update_columns([
                server_shares::Column::Level,
                server_shares::Column::AllBuckets,
                server_shares::Column::UpdatedAt,
            ])
            .to_owned(),
        )
        .exec_without_returning(&txn)
        .await
        .map_err(db_err)?;
        let row = server_shares::Entity::find()
            .filter(server_shares::Column::ServerId.eq(server_id))
            .filter(server_shares::Column::SubjectType.eq(subject.kind()))
            .filter(server_shares::Column::SubjectId.eq(subject.id()))
            .one(&txn)
            .await
            .map_err(db_err)?
            .ok_or_else(|| Error::Storage("share vanished".into()))?;
        share_bucket_grants::Entity::delete_many()
            .filter(share_bucket_grants::Column::ShareId.eq(&row.id))
            .exec(&txn)
            .await
            .map_err(db_err)?;
        if !share.grants.is_empty() {
            share_bucket_grants::Entity::insert_many(share.grants.iter().map(|g| {
                share_bucket_grants::ActiveModel {
                    share_id: Set(row.id.clone()),
                    bucket_name: Set(g.bucket_name.clone()),
                    level: Set(g.role.as_db().to_owned()),
                    folders: Set(g.folders.clone()),
                }
            }))
            .exec_without_returning(&txn)
            .await
            .map_err(db_err)?;
        }
        txn.commit().await.map_err(db_err)?;
        self.get_share(&row.id)
            .await?
            .ok_or_else(|| Error::Storage("share vanished".into()))
    }

    /// Remove a share.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn delete_share(&self, id: &str) -> Result<()> {
        server_shares::Entity::delete_by_id(id)
            .exec(&self.conn)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    /// Drop every grant for a bucket on a server, after it was taken off the
    /// server's list.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn remove_bucket_grants(&self, server_id: &str, bucket: &str) -> Result<()> {
        let share_ids: Vec<String> = server_shares::Entity::find()
            .select_only()
            .column(server_shares::Column::Id)
            .filter(server_shares::Column::ServerId.eq(server_id))
            .into_tuple()
            .all(&self.conn)
            .await
            .map_err(db_err)?;
        if share_ids.is_empty() {
            return Ok(());
        }
        share_bucket_grants::Entity::delete_many()
            .filter(share_bucket_grants::Column::ShareId.is_in(share_ids))
            .filter(share_bucket_grants::Column::BucketName.eq(bucket))
            .exec(&self.conn)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    /// Every bucket name any share on a server grants, for reconciling against
    /// what storage still has.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn granted_bucket_names(&self, server_id: &str) -> Result<Vec<String>> {
        let share_ids: Vec<String> = server_shares::Entity::find()
            .select_only()
            .column(server_shares::Column::Id)
            .filter(server_shares::Column::ServerId.eq(server_id))
            .into_tuple()
            .all(&self.conn)
            .await
            .map_err(db_err)?;
        if share_ids.is_empty() {
            return Ok(vec![]);
        }
        let mut names: Vec<String> = share_bucket_grants::Entity::find()
            .select_only()
            .column(share_bucket_grants::Column::BucketName)
            .filter(share_bucket_grants::Column::ShareId.is_in(share_ids))
            .into_tuple()
            .all(&self.conn)
            .await
            .map_err(db_err)?;
        names.sort();
        names.dedup();
        Ok(names)
    }

    /// Forget a bucket that no longer exists: drop it from the allow-list and
    /// from every grant on the server.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn forget_bucket(&self, server_id: &str, bucket: &str) -> Result<()> {
        if let Some(server) = self.get_server(server_id).await? {
            if server.allowed_buckets.iter().any(|b| b == bucket) {
                let list = server
                    .allowed_buckets
                    .into_iter()
                    .filter(|b| b != bucket)
                    .collect();
                self.set_allowed_buckets(server_id, server.restricted_buckets, list)
                    .await?;
            }
        }
        self.remove_bucket_grants(server_id, bucket).await
    }

    /// Find users and roles whose name matches `query`, for the share picker.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn search_subjects(&self, query: &str, limit: u64) -> Result<Vec<SubjectHit>> {
        let pattern = format!("%{}%", query.replace(['%', '_', '\\'], ""));
        let users = users::Entity::find()
            .filter(users::Column::Disabled.eq(false))
            .filter(
                Condition::any()
                    .add(Expr::col(users::Column::Username).ilike(&pattern))
                    .add(Expr::col(users::Column::Name).ilike(&pattern))
                    .add(Expr::col(users::Column::Email).ilike(&pattern)),
            )
            .order_by_asc(users::Column::Username)
            .limit(limit)
            .all(&self.conn)
            .await
            .map_err(db_err)?;
        let roles = roles::Entity::find()
            .filter(Expr::col(roles::Column::Name).ilike(&pattern))
            .order_by_asc(roles::Column::Name)
            .limit(limit)
            .all(&self.conn)
            .await
            .map_err(db_err)?;
        Ok(roles
            .into_iter()
            .map(|r| SubjectHit {
                subject: ShareSubject::Role(r.id),
                name: r.name,
                detail: r.description,
            })
            .chain(users.into_iter().map(|u| SubjectHit {
                subject: ShareSubject::User(u.id),
                name: u.username,
                detail: u.name,
            }))
            .collect())
    }
}

fn subject_condition(user_id: &str, role_id: &str) -> Condition {
    Condition::any()
        .add(
            Condition::all()
                .add(server_shares::Column::SubjectType.eq("user"))
                .add(server_shares::Column::SubjectId.eq(user_id)),
        )
        .add(
            Condition::all()
                .add(server_shares::Column::SubjectType.eq("role"))
                .add(server_shares::Column::SubjectId.eq(role_id)),
        )
}
