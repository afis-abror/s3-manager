//! Effective access to a server and its buckets, and the rules for who may
//! share what. Everything here is pure so it can be tested table by table.
//!
//! A user reaches a server in one of three ways:
//! - they own it (created it), or hold [`Permission::ServerManageAll`]: owner;
//! - a share names them directly;
//! - a share names a role they hold.
//!
//! The effective level is the highest of these. Bucket access comes from
//! shares too: an `all_buckets` share reaches every bucket at the share's
//! level, otherwise only the buckets it grants, each with its own level and
//! optional folder limit.

use crate::folder_scope::{folder_scope_covers, union_scopes, validate_folders};
use crate::{Error, Permission, Result, ServerAction, ServerRole};
use serde::{Deserialize, Serialize};

/// One bucket grant inside a share.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BucketGrant {
    /// Bucket name.
    pub bucket_name: String,
    /// Level inside that bucket. Never [`ServerRole::Owner`].
    pub role: ServerRole,
    /// `None` for the whole bucket, else folder prefixes ending in `/`.
    pub folders: Option<Vec<String>>,
}

/// A share as the access rules see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareInput {
    /// Server-level access the share gives.
    pub role: ServerRole,
    /// Reach every bucket at `role`, ignoring `grants`.
    pub all_buckets: bool,
    /// Per-bucket grants when `all_buckets` is false.
    #[serde(default)]
    pub grants: Vec<BucketGrant>,
}

/// What one user may do in one bucket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BucketAccess {
    /// Effective level.
    pub role: ServerRole,
    /// `None` for the whole bucket.
    pub folders: Option<Vec<String>>,
}

impl BucketAccess {
    /// Whether this access includes `action`.
    #[must_use]
    pub fn allows(&self, action: ServerAction) -> bool {
        self.role.allows(action)
    }

    /// Whether the user is limited to folders.
    #[must_use]
    pub fn folders(&self) -> Option<&[String]> {
        self.folders.as_deref()
    }

    fn merge(self, other: BucketAccess) -> BucketAccess {
        match self.role.cmp(&other.role) {
            std::cmp::Ordering::Greater => self,
            std::cmp::Ordering::Less => other,
            std::cmp::Ordering::Equal => BucketAccess {
                role: self.role,
                folders: union_scopes(self.folders(), other.folders()),
            },
        }
    }
}

/// Everything needed to decide one user's access to one server.
#[derive(Debug, Clone)]
pub struct AccessContext {
    /// The user asking.
    pub user_id: String,
    /// The user's global permissions.
    pub permissions: Vec<Permission>,
    /// The server's owner.
    pub owner_id: String,
    /// When true, only `allowed_buckets` are reachable, even for the owner.
    pub restricted_buckets: bool,
    /// The server's bucket allow-list.
    pub allowed_buckets: Vec<String>,
    /// Shares that apply to this user: direct ones and those for their role.
    pub shares: Vec<ShareInput>,
}

impl AccessContext {
    /// Owner-level access: the creator, or a holder of `server.manage_all`.
    #[must_use]
    pub fn is_owner(&self) -> bool {
        self.user_id == self.owner_id || self.permissions.contains(&Permission::ServerManageAll)
    }

    /// The effective server-level access, or `None` when the user has none.
    #[must_use]
    pub fn server_role(&self) -> Option<ServerRole> {
        if self.is_owner() {
            return Some(ServerRole::Owner);
        }
        self.shares.iter().map(|s| s.role).max()
    }

    /// Whether the user may perform a server-level `action`.
    #[must_use]
    pub fn can(&self, action: ServerAction) -> bool {
        self.server_role().is_some_and(|r| r.allows(action))
    }

    /// Whether the user may add, change or remove shares at all. Owners always
    /// can; managers also need the global `server.share` permission.
    #[must_use]
    pub fn can_share(&self) -> bool {
        self.is_owner()
            || (self.can(ServerAction::ManageShares)
                && self.permissions.contains(&Permission::ServerShare))
    }

    /// Whether the server's allow-list lets `bucket` through.
    #[must_use]
    pub fn bucket_allowed(&self, bucket: &str) -> bool {
        !self.restricted_buckets || self.allowed_buckets.iter().any(|b| b == bucket)
    }

    /// Whether the user reaches every bucket on the server (owner, or an
    /// `all_buckets` share), so bucket listing should ask the provider.
    #[must_use]
    pub fn sees_all_buckets(&self) -> bool {
        self.is_owner() || self.shares.iter().any(|s| s.all_buckets)
    }

    /// Bucket names granted one by one. Only meaningful when
    /// [`Self::sees_all_buckets`] is false.
    #[must_use]
    pub fn granted_buckets(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .shares
            .iter()
            .flat_map(|s| s.grants.iter().map(|g| g.bucket_name.clone()))
            .filter(|b| self.bucket_allowed(b))
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// The user's access inside `bucket`, or `None` when they cannot reach it.
    #[must_use]
    pub fn bucket_access(&self, bucket: &str) -> Option<BucketAccess> {
        if !self.bucket_allowed(bucket) {
            return None;
        }
        if self.is_owner() {
            return Some(BucketAccess {
                role: ServerRole::Owner,
                folders: None,
            });
        }
        let mut best: Option<BucketAccess> = None;
        for share in &self.shares {
            let candidates: Vec<BucketAccess> = if share.all_buckets {
                vec![BucketAccess {
                    role: share.role,
                    folders: None,
                }]
            } else {
                share
                    .grants
                    .iter()
                    .filter(|g| g.bucket_name == bucket)
                    .map(|g| BucketAccess {
                        role: g.role,
                        folders: g.folders.clone(),
                    })
                    .collect()
            };
            for c in candidates {
                best = Some(match best {
                    Some(b) => b.merge(c),
                    None => c,
                });
            }
        }
        best
    }

    /// The highest level the user holds across every bucket through an
    /// `all_buckets` share; owners get [`ServerRole::Owner`].
    fn all_buckets_role(&self) -> Option<ServerRole> {
        if self.is_owner() {
            return Some(ServerRole::Owner);
        }
        self.shares
            .iter()
            .filter(|s| s.all_buckets)
            .map(|s| s.role)
            .max()
    }

    /// Check that this user may create or keep `draft` on the server. Used for
    /// new shares, edits (for both the old and the new version) and removals.
    ///
    /// Rules ported from s3-viewer's `canManageRole` / `canGrantBucketAccess`:
    /// a non-owner may only hand out a level strictly below their own, and
    /// bucket grants no wider than their own bucket access.
    ///
    /// # Errors
    /// Returns [`Error::Forbidden`] when the user lacks the authority, or
    /// [`Error::Validation`] when the draft is malformed.
    pub fn check_grant(&self, draft: &ShareInput) -> Result<()> {
        validate_share(draft)?;
        if !self.can_share() {
            return Err(Error::Forbidden(
                "You can't manage sharing on this server".into(),
            ));
        }
        if self.is_owner() {
            return Ok(());
        }
        let own = self.server_role().unwrap_or(ServerRole::Viewer);
        if draft.role >= own {
            return Err(Error::Forbidden(
                "You can only share at a level below your own".into(),
            ));
        }
        if draft.all_buckets {
            if self.all_buckets_role().is_none_or(|r| r < draft.role) {
                return Err(Error::Forbidden(
                    "You can't share every bucket on this server".into(),
                ));
            }
            return Ok(());
        }
        for grant in &draft.grants {
            let mine = self.bucket_access(&grant.bucket_name).ok_or_else(|| {
                Error::Forbidden(format!("You don't have access to {}", grant.bucket_name))
            })?;
            if mine.role < grant.role {
                return Err(Error::Forbidden(format!(
                    "You can't grant more than your own access to {}",
                    grant.bucket_name
                )));
            }
            if !folder_scope_covers(mine.folders(), grant.folders.as_deref()) {
                return Err(Error::Forbidden(format!(
                    "You can only grant folders you can reach in {}",
                    grant.bucket_name
                )));
            }
        }
        Ok(())
    }
}

/// Validate a share's shape and normalize its folder lists in place.
///
/// # Errors
/// Returns [`Error::Validation`] for an owner level, a grant above the share
/// level, a folder-limited manager grant, a duplicate bucket, or bad folders.
pub fn validate_share(draft: &ShareInput) -> Result<()> {
    if draft.role == ServerRole::Owner {
        return Err(Error::Validation(
            "A share can't make someone the owner".into(),
        ));
    }
    if draft.all_buckets && !draft.grants.is_empty() {
        return Err(Error::Validation(
            "A share for every bucket can't also list buckets".into(),
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    for g in &draft.grants {
        if !seen.insert(g.bucket_name.as_str()) {
            return Err(Error::Validation(format!(
                "{} is listed twice",
                g.bucket_name
            )));
        }
        if g.role > draft.role {
            return Err(Error::Validation(format!(
                "Access to {} can't be higher than the share itself",
                g.bucket_name
            )));
        }
        if let Some(folders) = &g.folders {
            if g.role >= ServerRole::Manager {
                return Err(Error::Validation(
                    "Managers always get whole buckets".into(),
                ));
            }
            validate_folders(folders)?;
        }
    }
    Ok(())
}

/// Return a copy of `draft` with every folder list normalized.
///
/// # Errors
/// Returns the same errors as [`validate_share`].
pub fn normalize_share(mut draft: ShareInput) -> Result<ShareInput> {
    validate_share(&draft)?;
    for g in &mut draft.grants {
        if let Some(f) = g.folders.take() {
            g.folders = Some(validate_folders(&f)?);
        }
    }
    Ok(draft)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests may unwrap")]
mod tests {
    use super::*;

    fn grant(bucket: &str, role: ServerRole, folders: Option<&[&str]>) -> BucketGrant {
        BucketGrant {
            bucket_name: bucket.into(),
            role,
            folders: folders.map(|f| f.iter().map(|s| (*s).to_owned()).collect()),
        }
    }

    fn ctx(perms: &[Permission], shares: Vec<ShareInput>) -> AccessContext {
        AccessContext {
            user_id: "u1".into(),
            permissions: perms.to_vec(),
            owner_id: "owner".into(),
            restricted_buckets: false,
            allowed_buckets: vec![],
            shares,
        }
    }

    fn share(role: ServerRole, all: bool, grants: Vec<BucketGrant>) -> ShareInput {
        ShareInput {
            role,
            all_buckets: all,
            grants,
        }
    }

    #[test]
    fn no_share_means_no_access() {
        let c = ctx(&[], vec![]);
        assert_eq!(c.server_role(), None);
        assert_eq!(c.bucket_access("b"), None);
    }

    #[test]
    fn manage_all_is_owner() {
        let c = ctx(&[Permission::ServerManageAll], vec![]);
        assert_eq!(c.server_role(), Some(ServerRole::Owner));
        assert_eq!(c.bucket_access("b").unwrap().role, ServerRole::Owner);
        assert!(c.can(ServerAction::DeleteServer));
    }

    #[test]
    fn highest_share_wins_for_server_role() {
        let c = ctx(
            &[],
            vec![
                share(ServerRole::Viewer, true, vec![]),
                share(ServerRole::Editor, false, vec![]),
            ],
        );
        assert_eq!(c.server_role(), Some(ServerRole::Editor));
    }

    #[test]
    fn bucket_access_merges_shares() {
        let c = ctx(
            &[],
            vec![
                share(
                    ServerRole::Editor,
                    false,
                    vec![grant("b", ServerRole::Viewer, Some(&["a/"]))],
                ),
                share(
                    ServerRole::Viewer,
                    false,
                    vec![grant("b", ServerRole::Viewer, Some(&["c/"]))],
                ),
            ],
        );
        let got = c.bucket_access("b").unwrap();
        assert_eq!(got.role, ServerRole::Viewer);
        assert_eq!(got.folders, Some(vec!["a/".to_owned(), "c/".to_owned()]));
        assert_eq!(c.bucket_access("other"), None);
    }

    #[test]
    fn higher_grant_dominates_folder_union() {
        let c = ctx(
            &[],
            vec![
                share(
                    ServerRole::Editor,
                    false,
                    vec![grant("b", ServerRole::Editor, Some(&["a/"]))],
                ),
                share(ServerRole::Viewer, true, vec![]),
            ],
        );
        let got = c.bucket_access("b").unwrap();
        assert_eq!(got.role, ServerRole::Editor);
        assert_eq!(got.folders, Some(vec!["a/".to_owned()]));
    }

    #[test]
    fn allow_list_applies_to_owner_too() {
        let mut c = ctx(&[Permission::ServerManageAll], vec![]);
        c.restricted_buckets = true;
        c.allowed_buckets = vec!["ok".into()];
        assert!(c.bucket_access("ok").is_some());
        assert!(c.bucket_access("no").is_none());
    }

    #[test]
    fn manager_needs_share_permission() {
        let shares = vec![share(ServerRole::Manager, true, vec![])];
        let without = ctx(&[], shares.clone());
        assert!(!without.can_share());
        let with = ctx(&[Permission::ServerShare], shares);
        assert!(with.can_share());
    }

    #[test]
    fn manager_grants_only_below_own_level() {
        let c = ctx(
            &[Permission::ServerShare],
            vec![share(ServerRole::Manager, true, vec![])],
        );
        assert!(c
            .check_grant(&share(ServerRole::Editor, true, vec![]))
            .is_ok());
        assert!(matches!(
            c.check_grant(&share(ServerRole::Manager, true, vec![])),
            Err(Error::Forbidden(_))
        ));
    }

    #[test]
    fn grants_must_fit_inside_own_folders() {
        let c = ctx(
            &[Permission::ServerShare],
            vec![share(
                ServerRole::Manager,
                false,
                vec![grant("b", ServerRole::Editor, Some(&["team/"]))],
            )],
        );
        let inside = share(
            ServerRole::Viewer,
            false,
            vec![grant("b", ServerRole::Viewer, Some(&["team/x/"]))],
        );
        let outside = share(
            ServerRole::Viewer,
            false,
            vec![grant("b", ServerRole::Viewer, Some(&["other/"]))],
        );
        let whole = share(
            ServerRole::Viewer,
            false,
            vec![grant("b", ServerRole::Viewer, None)],
        );
        assert!(c.check_grant(&inside).is_ok());
        assert!(c.check_grant(&outside).is_err());
        assert!(c.check_grant(&whole).is_err());
        let all = share(ServerRole::Viewer, true, vec![]);
        assert!(c.check_grant(&all).is_err());
    }

    #[test]
    fn owner_can_grant_manager_but_not_owner() {
        let mut c = ctx(&[], vec![]);
        c.owner_id = "u1".into();
        assert!(c
            .check_grant(&share(ServerRole::Manager, true, vec![]))
            .is_ok());
        assert!(matches!(
            c.check_grant(&share(ServerRole::Owner, true, vec![])),
            Err(Error::Validation(_))
        ));
    }

    #[test]
    fn share_shape_is_validated() {
        let over = share(
            ServerRole::Viewer,
            false,
            vec![grant("b", ServerRole::Editor, None)],
        );
        assert!(validate_share(&over).is_err());
        let limited_manager = share(
            ServerRole::Manager,
            false,
            vec![grant("b", ServerRole::Manager, Some(&["a/"]))],
        );
        assert!(validate_share(&limited_manager).is_err());
        let both = share(
            ServerRole::Viewer,
            true,
            vec![grant("b", ServerRole::Viewer, None)],
        );
        assert!(validate_share(&both).is_err());
        let dup = share(
            ServerRole::Viewer,
            false,
            vec![
                grant("b", ServerRole::Viewer, None),
                grant("b", ServerRole::Viewer, None),
            ],
        );
        assert!(validate_share(&dup).is_err());
    }
}
