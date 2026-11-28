//! Users and roles as the API returns them.

use crate::Permission;
use serde::{Deserialize, Serialize};

/// A user account. The password hash never leaves the storage crate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserInfo {
    /// User id (UUID).
    pub id: String,
    /// Login name, unique.
    pub username: String,
    /// Contact email; informational only, no mail is sent.
    pub email: String,
    /// Display name.
    pub name: String,
    /// Id of the role the user holds.
    pub role_id: String,
    /// Name of that role.
    pub role_name: String,
    /// Permissions the role grants.
    pub permissions: Vec<Permission>,
    /// A disabled user cannot sign in and loses every session.
    pub disabled: bool,
    /// Creation time, epoch ms.
    pub created_at: i64,
}

impl UserInfo {
    /// Whether the user's role grants `p`.
    #[must_use]
    pub fn has(&self, p: Permission) -> bool {
        self.permissions.contains(&p)
    }
}

/// A role and the permissions it grants.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleInfo {
    /// Role id (UUID, or `admin` / `user` for the built-in roles).
    pub id: String,
    /// Unique name.
    pub name: String,
    /// Free-text description.
    pub description: String,
    /// Built-in roles cannot be deleted; `admin` cannot be edited either.
    pub builtin: bool,
    /// Permissions the role grants.
    pub permissions: Vec<Permission>,
    /// How many users hold the role.
    pub user_count: u64,
}

/// Id of the built-in role that holds every permission.
pub const ADMIN_ROLE_ID: &str = "admin";
/// Id of the built-in role new users get by default.
pub const USER_ROLE_ID: &str = "user";

/// Password length bounds.
pub const PASSWORD_MIN_LENGTH: usize = 8;
/// Password length bounds.
pub const PASSWORD_MAX_LENGTH: usize = 128;

/// Check a new password's length.
///
/// # Errors
/// Returns [`crate::Error::Validation`] when it is too short or too long.
pub fn validate_password(password: &str) -> crate::Result<()> {
    let n = password.chars().count();
    if !(PASSWORD_MIN_LENGTH..=PASSWORD_MAX_LENGTH).contains(&n) {
        return Err(crate::Error::Validation(format!(
            "Password must be {PASSWORD_MIN_LENGTH} to {PASSWORD_MAX_LENGTH} characters"
        )));
    }
    Ok(())
}

/// Check a username: 3 to 64 characters of letters, digits, `.`, `_` or `-`.
///
/// # Errors
/// Returns [`crate::Error::Validation`] when it does not match.
pub fn validate_username(username: &str) -> crate::Result<()> {
    let ok_len = (3..=64).contains(&username.len());
    let ok_chars = username
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if ok_len && ok_chars {
        Ok(())
    } else {
        Err(crate::Error::Validation(
            "Username must be 3 to 64 letters, digits, '.', '_' or '-'".into(),
        ))
    }
}
