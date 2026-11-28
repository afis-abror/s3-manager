//! Activity log rows. Each server has its own hash chain: a row's hash covers
//! its content and the previous row's hash. The hashing lives in the `audit`
//! crate; this module only stores rows in chain order.

use crate::entity::{audit_chain_head, audit_log};
use crate::{db_err, Store};
use domain::Result;
use sea_orm::sea_query::extension::postgres::PgExpr;
use sea_orm::sea_query::{Expr, OnConflict};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
    Set, TransactionTrait,
};
use serde::Serialize;

/// A row waiting to be chained and written.
#[derive(Debug, Clone)]
pub struct NewAuditRow {
    /// Server.
    pub server_id: String,
    /// Epoch ms.
    pub at: i64,
    /// Acting user.
    pub actor_id: Option<String>,
    /// Actor username.
    pub actor_name: String,
    /// Action name.
    pub action: String,
    /// Bucket, if any.
    pub bucket: Option<String>,
    /// Target, if any.
    pub target: Option<String>,
    /// Extra detail (a flat JSON object).
    pub detail: serde_json::Value,
    /// False when the outcome is unknown.
    pub confirmed: bool,
}

/// A stored row.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditRow {
    /// Row id.
    pub id: i64,
    /// Server.
    pub server_id: String,
    /// Position in the chain.
    pub seq: i64,
    /// Epoch ms.
    pub at: i64,
    /// Acting user.
    pub actor_id: Option<String>,
    /// Actor username.
    pub actor_name: String,
    /// Action name.
    pub action: String,
    /// Bucket.
    pub bucket: Option<String>,
    /// Target.
    pub target: Option<String>,
    /// Extra detail.
    pub detail: serde_json::Value,
    /// Whether the outcome is known.
    pub confirmed: bool,
    /// Previous row's hash.
    pub prev_hash: String,
    /// This row's hash.
    pub hash: String,
}

impl From<audit_log::Model> for AuditRow {
    fn from(m: audit_log::Model) -> Self {
        Self {
            id: m.id,
            server_id: m.server_id,
            seq: m.seq,
            at: m.at,
            actor_id: m.actor_id,
            actor_name: m.actor_name,
            action: m.action,
            bucket: m.bucket,
            target: m.target,
            detail: m.detail,
            confirmed: m.confirmed,
            prev_hash: m.prev_hash,
            hash: m.hash,
        }
    }
}

/// What a reader may see and wants to see.
#[derive(Debug, Clone, Default)]
pub struct AuditFilter {
    /// Server.
    pub server_id: String,
    /// Action prefix, e.g. `object.`.
    pub action: Option<String>,
    /// Actor username substring.
    pub actor: Option<String>,
    /// Exact bucket.
    pub bucket: Option<String>,
    /// Target substring.
    pub q: Option<String>,
    /// From epoch ms, inclusive.
    pub from: Option<i64>,
    /// To epoch ms, exclusive.
    pub to: Option<i64>,
    /// Only rows with `seq` below this (keyset cursor).
    pub before_seq: Option<i64>,
    /// Page size.
    pub limit: u64,
    /// When set, the reader is limited: they see these buckets, plus their own
    /// rows without a bucket. `None` means server-wide.
    pub reach: Option<Vec<String>>,
    /// The reader's id, used with `reach`.
    pub reader_id: Option<String>,
}

fn like(s: &str) -> String {
    format!("%{}%", s.replace(['%', '_', '\\'], ""))
}

impl Store {
    /// Append rows for one server in order, computing each hash with
    /// `hash(prev_hash, seq, row)`. Runs in one transaction holding the chain
    /// head's row lock, so concurrent writers cannot fork the chain.
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn append_audit<F>(
        &self,
        server_id: &str,
        rows: &[NewAuditRow],
        hash: F,
    ) -> Result<()>
    where
        F: Fn(&str, i64, &NewAuditRow) -> String + Send + Sync,
    {
        if rows.is_empty() {
            return Ok(());
        }
        let txn = self.conn.begin().await.map_err(db_err)?;
        audit_chain_head::Entity::insert(audit_chain_head::ActiveModel {
            server_id: Set(server_id.to_owned()),
            seq: Set(0),
            hash: Set(String::new()),
            pruned_through_seq: Set(0),
        })
        .on_conflict(
            OnConflict::column(audit_chain_head::Column::ServerId)
                .do_nothing()
                .to_owned(),
        )
        .exec_without_returning(&txn)
        .await
        .map_err(db_err)?;
        let head = audit_chain_head::Entity::find_by_id(server_id)
            .lock_exclusive()
            .one(&txn)
            .await
            .map_err(db_err)?
            .ok_or_else(|| domain::Error::Storage("audit chain head vanished".into()))?;
        let mut seq = head.seq;
        let mut prev = head.hash.clone();
        for r in rows {
            seq += 1;
            let h = hash(&prev, seq, r);
            audit_log::ActiveModel {
                server_id: Set(server_id.to_owned()),
                seq: Set(seq),
                at: Set(r.at),
                actor_id: Set(r.actor_id.clone()),
                actor_name: Set(r.actor_name.clone()),
                action: Set(r.action.clone()),
                bucket: Set(r.bucket.clone()),
                target: Set(r.target.clone()),
                detail: Set(r.detail.clone()),
                confirmed: Set(r.confirmed),
                prev_hash: Set(prev.clone()),
                hash: Set(h.clone()),
                ..Default::default()
            }
            .insert(&txn)
            .await
            .map_err(db_err)?;
            prev = h;
        }
        let mut am: audit_chain_head::ActiveModel = head.into();
        am.seq = Set(seq);
        am.hash = Set(prev);
        am.update(&txn).await.map_err(db_err)?;
        txn.commit().await.map_err(db_err)
    }

    /// Search one server's log, newest first.
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn query_audit(&self, f: &AuditFilter) -> Result<Vec<AuditRow>> {
        let mut q = audit_log::Entity::find().filter(audit_log::Column::ServerId.eq(&f.server_id));
        if let Some(a) = f.action.as_deref().filter(|s| !s.is_empty()) {
            q = q.filter(audit_log::Column::Action.starts_with(a));
        }
        if let Some(a) = f.actor.as_deref().filter(|s| !s.is_empty()) {
            q = q.filter(Expr::col(audit_log::Column::ActorName).ilike(like(a)));
        }
        if let Some(b) = f.bucket.as_deref().filter(|s| !s.is_empty()) {
            q = q.filter(audit_log::Column::Bucket.eq(b));
        }
        if let Some(t) = f.q.as_deref().filter(|s| !s.is_empty()) {
            q = q.filter(Expr::col(audit_log::Column::Target).ilike(like(t)));
        }
        if let Some(v) = f.from {
            q = q.filter(audit_log::Column::At.gte(v));
        }
        if let Some(v) = f.to {
            q = q.filter(audit_log::Column::At.lt(v));
        }
        if let Some(v) = f.before_seq {
            q = q.filter(audit_log::Column::Seq.lt(v));
        }
        if let Some(reach) = &f.reach {
            let mut c = Condition::any();
            if !reach.is_empty() {
                c = c.add(audit_log::Column::Bucket.is_in(reach.iter().cloned()));
            }
            if let Some(me) = &f.reader_id {
                c = c.add(
                    Condition::all()
                        .add(audit_log::Column::Bucket.is_null())
                        .add(audit_log::Column::ActorId.eq(me.as_str())),
                );
            }
            q = q.filter(c);
        }
        let rows = q
            .order_by_desc(audit_log::Column::Seq)
            .limit(f.limit.max(1))
            .all(&self.conn)
            .await
            .map_err(db_err)?;
        Ok(rows.into_iter().map(AuditRow::from).collect())
    }

    /// Rows of one server in chain order starting at `from_seq`.
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn audit_chain_from(
        &self,
        server_id: &str,
        from_seq: i64,
        limit: u64,
    ) -> Result<Vec<AuditRow>> {
        let rows = audit_log::Entity::find()
            .filter(audit_log::Column::ServerId.eq(server_id))
            .filter(audit_log::Column::Seq.gte(from_seq))
            .order_by_asc(audit_log::Column::Seq)
            .limit(limit)
            .all(&self.conn)
            .await
            .map_err(db_err)?;
        Ok(rows.into_iter().map(AuditRow::from).collect())
    }

    /// The chain head: `(seq, hash, pruned_through_seq)`.
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn audit_head(&self, server_id: &str) -> Result<Option<(i64, String, i64)>> {
        Ok(audit_chain_head::Entity::find_by_id(server_id)
            .one(&self.conn)
            .await
            .map_err(db_err)?
            .map(|h| (h.seq, h.hash, h.pruned_through_seq)))
    }

    /// Delete a server's rows older than `before_ms` and record how far the
    /// chain was pruned. Returns the number of rows removed.
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn prune_audit(&self, server_id: &str, before_ms: i64) -> Result<u64> {
        let last: Option<i64> = audit_log::Entity::find()
            .select_only()
            .column_as(audit_log::Column::Seq.max(), "m")
            .filter(audit_log::Column::ServerId.eq(server_id))
            .filter(audit_log::Column::At.lt(before_ms))
            .into_tuple::<Option<i64>>()
            .one(&self.conn)
            .await
            .map_err(db_err)?
            .flatten();
        let Some(last) = last else { return Ok(0) };
        let txn = self.conn.begin().await.map_err(db_err)?;
        let res = audit_log::Entity::delete_many()
            .filter(audit_log::Column::ServerId.eq(server_id))
            .filter(audit_log::Column::Seq.lte(last))
            .exec(&txn)
            .await
            .map_err(db_err)?;
        audit_chain_head::Entity::update_many()
            .col_expr(
                audit_chain_head::Column::PrunedThroughSeq,
                Expr::value(last),
            )
            .filter(audit_chain_head::Column::ServerId.eq(server_id))
            .exec(&txn)
            .await
            .map_err(db_err)?;
        txn.commit().await.map_err(db_err)?;
        Ok(res.rows_affected)
    }

    /// Ids of servers that have log rows but no longer exist.
    ///
    /// # Errors
    /// Returns [`domain::Error::Storage`] on a database failure.
    pub async fn orphan_audit_servers(&self) -> Result<Vec<String>> {
        use crate::entity::servers;
        let live: Vec<String> = servers::Entity::find()
            .select_only()
            .column(servers::Column::Id)
            .into_tuple()
            .all(&self.conn)
            .await
            .map_err(db_err)?;
        let heads: Vec<String> = audit_chain_head::Entity::find()
            .select_only()
            .column(audit_chain_head::Column::ServerId)
            .filter(audit_chain_head::Column::ServerId.is_not_in(live))
            .into_tuple()
            .all(&self.conn)
            .await
            .map_err(db_err)?;
        Ok(heads)
    }
}
