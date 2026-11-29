//! Global permissions held through a role, and per-server access levels.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// A global permission. Roles hold a set of these; the built-in `admin` role
/// holds all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Permission {
    /// Connect a new S3 server. The creator becomes its owner.
    #[serde(rename = "server.create")]
    ServerCreate,
    /// Share servers the user manages with other users or roles.
    #[serde(rename = "server.share")]
    ServerShare,
    /// Owner-level access to every server, shared or not.
    #[serde(rename = "server.manage_all")]
    ServerManageAll,
    /// Create, edit and disable users.
    #[serde(rename = "user.manage")]
    UserManage,
    /// Create, edit and delete custom roles.
    #[serde(rename = "role.manage")]
    RoleManage,
    /// Read the activity log of every server.
    #[serde(rename = "audit.view_all")]
    AuditViewAll,
    /// List and revoke the sessions of every user.
    #[serde(rename = "session.manage_all")]
    SessionManageAll,
}

impl Permission {
    /// Every permission, in display order.
    pub const ALL: [Permission; 7] = [
        Permission::ServerCreate,
        Permission::ServerShare,
        Permission::ServerManageAll,
        Permission::UserManage,
        Permission::RoleManage,
        Permission::AuditViewAll,
        Permission::SessionManageAll,
    ];

    /// The stable string stored in the database and sent to clients.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Permission::ServerCreate => "server.create",
            Permission::ServerShare => "server.share",
            Permission::ServerManageAll => "server.manage_all",
            Permission::UserManage => "user.manage",
            Permission::RoleManage => "role.manage",
            Permission::AuditViewAll => "audit.view_all",
            Permission::SessionManageAll => "session.manage_all",
        }
    }

    /// Parse a list of stored strings, dropping any this build does not know.
    #[must_use]
    pub fn parse_list<S: AsRef<str>>(values: &[S]) -> Vec<Permission> {
        let mut out: Vec<Permission> = values
            .iter()
            .filter_map(|v| v.as_ref().parse().ok())
            .collect();
        out.sort();
        out.dedup();
        out
    }
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Permission {
    type Err = crate::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Permission::ALL
            .into_iter()
            .find(|p| p.as_str() == s)
            .ok_or_else(|| crate::Error::Validation(format!("unknown permission: {s}")))
    }
}

/// Access level on one server or bucket. Levels are cumulative: each one holds
/// every action of the levels below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ServerRole {
    /// List, preview and download.
    Viewer,
    /// Viewer, plus upload, delete, rename, move, copy and create buckets.
    Editor,
    /// Editor, plus rename the server, remove buckets and manage shares.
    Manager,
    /// Everything, including deleting the server and replacing credentials.
    Owner,
}

impl ServerRole {
    /// Lowercase name stored in the database.
    #[must_use]
    pub const fn as_db(self) -> &'static str {
        match self {
            ServerRole::Viewer => "viewer",
            ServerRole::Editor => "editor",
            ServerRole::Manager => "manager",
            ServerRole::Owner => "owner",
        }
    }

    /// Parse the lowercase database name.
    ///
    /// # Errors
    /// Returns [`crate::Error::Validation`] for an unknown name.
    pub fn from_db(s: &str) -> crate::Result<Self> {
        match s {
            "viewer" => Ok(ServerRole::Viewer),
            "editor" => Ok(ServerRole::Editor),
            "manager" => Ok(ServerRole::Manager),
            "owner" => Ok(ServerRole::Owner),
            other => Err(crate::Error::Validation(format!(
                "unknown access level: {other}"
            ))),
        }
    }

    /// Whether this level includes `action`.
    #[must_use]
    pub fn allows(self, action: ServerAction) -> bool {
        self >= action.minimum()
    }
}

/// An action on a server or inside one of its buckets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerAction {
    /// See the server's buckets.
    ListBuckets,
    /// List objects in a bucket.
    ListObjects,
    /// Read object bytes or metadata.
    DownloadObject,
    /// Write objects: upload, copy, edit metadata, create folders.
    UploadObject,
    /// Remove objects, including the delete half of rename and move.
    DeleteObject,
    /// Create a bucket on the provider.
    CreateBucket,
    /// Take a bucket off the server's list.
    DeleteBucket,
    /// Rename the server.
    RenameServer,
    /// Add, change and remove shares.
    ManageShares,
    /// Delete the server.
    DeleteServer,
    /// Replace the stored credentials.
    UpdateCredentials,
    /// Delete a bucket and, optionally, everything in it from storage.
    DestroyBucket,
}

impl ServerAction {
    /// The lowest level that holds this action.
    #[must_use]
    pub const fn minimum(self) -> ServerRole {
        match self {
            ServerAction::ListBuckets
            | ServerAction::ListObjects
            | ServerAction::DownloadObject => ServerRole::Viewer,
            ServerAction::UploadObject
            | ServerAction::DeleteObject
            | ServerAction::CreateBucket => ServerRole::Editor,
            ServerAction::DeleteBucket
            | ServerAction::RenameServer
            | ServerAction::ManageShares => ServerRole::Manager,
            ServerAction::DeleteServer
            | ServerAction::UpdateCredentials
            | ServerAction::DestroyBucket => ServerRole::Owner,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests may unwrap")]
mod tests {
    use super::*;

    #[test]
    fn permission_round_trips_through_strings() {
        for p in Permission::ALL {
            assert_eq!(p.as_str().parse::<Permission>().unwrap(), p);
            let json = serde_json::to_string(&p).unwrap();
            assert_eq!(json, format!("\"{}\"", p.as_str()));
        }
    }

    #[test]
    fn parse_list_drops_unknown_and_duplicates() {
        let got = Permission::parse_list(&["user.manage", "nope", "server.create", "user.manage"]);
        assert_eq!(got, vec![Permission::ServerCreate, Permission::UserManage]);
    }

    #[test]
    fn levels_are_cumulative() {
        assert!(ServerRole::Viewer.allows(ServerAction::DownloadObject));
        assert!(!ServerRole::Viewer.allows(ServerAction::UploadObject));
        assert!(ServerRole::Editor.allows(ServerAction::CreateBucket));
        assert!(!ServerRole::Editor.allows(ServerAction::DeleteBucket));
        assert!(ServerRole::Manager.allows(ServerAction::ManageShares));
        assert!(!ServerRole::Manager.allows(ServerAction::DeleteServer));
        assert!(ServerRole::Owner.allows(ServerAction::UpdateCredentials));
        assert!(!ServerRole::Manager.allows(ServerAction::DestroyBucket));
    }

    #[test]
    fn role_wire_and_db_names() {
        assert_eq!(
            serde_json::to_string(&ServerRole::Manager).unwrap(),
            "\"MANAGER\""
        );
        assert_eq!(ServerRole::from_db("editor").unwrap(), ServerRole::Editor);
        assert!(ServerRole::from_db("admin").is_err());
    }
}
