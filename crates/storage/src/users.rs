//! Users and roles.

use crate::entity::{roles, server_shares, servers, sessions, users};
use crate::{db_err, new_id, password, Store};
use domain::user::{ADMIN_ROLE_ID, USER_ROLE_ID};
use domain::{now_ms, Error, Permission, Result, RoleInfo, UserInfo};
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder,
    QuerySelect, Set, TransactionTrait,
};
use std::collections::HashMap;

/// Input for a new user.
#[derive(Debug, Clone)]
pub struct NewUser {
    /// Login name.
    pub username: String,
    /// Contact email.
    pub email: String,
    /// Display name.
    pub name: String,
    /// Plain password; hashed before it is stored.
    pub password: String,
    /// Role to hold.
    pub role_id: String,
}

/// Changes to a user; `None` leaves a field as it is.
#[derive(Debug, Clone, Default)]
pub struct UserPatch {
    /// New email.
    pub email: Option<String>,
    /// New display name.
    pub name: Option<String>,
    /// New role.
    pub role_id: Option<String>,
    /// Enable or disable.
    pub disabled: Option<bool>,
}

/// Input for a new or edited role.
#[derive(Debug, Clone)]
pub struct RoleDraft {
    /// Unique name.
    pub name: String,
    /// Free text.
    pub description: String,
    /// Permissions to grant.
    pub permissions: Vec<Permission>,
}

fn perm_strings(perms: &[Permission]) -> Vec<String> {
    let mut v: Vec<String> = perms.iter().map(|p| p.as_str().to_owned()).collect();
    v.sort();
    v.dedup();
    v
}

/// Permissions a role row grants. The admin role always holds all of them,
/// whatever its stored list says.
fn role_permissions(role: &roles::Model) -> Vec<Permission> {
    if role.id == ADMIN_ROLE_ID {
        Permission::ALL.to_vec()
    } else {
        Permission::parse_list(&role.permissions)
    }
}

fn user_info(u: users::Model, role: Option<&roles::Model>) -> UserInfo {
    UserInfo {
        id: u.id,
        username: u.username,
        email: u.email,
        name: u.name,
        role_id: u.role_id,
        role_name: role.map(|r| r.name.clone()).unwrap_or_default(),
        permissions: role.map(role_permissions).unwrap_or_default(),
        disabled: u.disabled,
        created_at: u.created_at,
    }
}

fn unique_violation(e: &sea_orm::DbErr) -> bool {
    let s = e.to_string();
    s.contains("duplicate key") || s.contains("unique constraint")
}

impl Store {
    pub(crate) async fn seed_defaults(&self, admin_password: &str) -> Result<()> {
        let now = now_ms();
        for (id, name, description) in [
            (
                ADMIN_ROLE_ID,
                "admin",
                "Full access to every server, user and role.",
            ),
            (USER_ROLE_ID, "user", "Default role for new users."),
        ] {
            if roles::Entity::find_by_id(id)
                .one(&self.conn)
                .await
                .map_err(db_err)?
                .is_none()
            {
                roles::ActiveModel {
                    id: Set(id.to_owned()),
                    name: Set(name.to_owned()),
                    description: Set(description.to_owned()),
                    builtin: Set(true),
                    permissions: Set(if id == ADMIN_ROLE_ID {
                        perm_strings(&Permission::ALL)
                    } else {
                        vec![]
                    }),
                    created_at: Set(now),
                    updated_at: Set(now),
                }
                .insert(&self.conn)
                .await
                .map_err(db_err)?;
            }
        }
        let count = users::Entity::find()
            .count(&self.conn)
            .await
            .map_err(db_err)?;
        if count == 0 {
            tracing::warn!(
                username = crate::DEFAULT_ADMIN_USERNAME,
                "no users found, creating the first admin; change its password after signing in"
            );
            self.insert_user(NewUser {
                username: crate::DEFAULT_ADMIN_USERNAME.to_owned(),
                email: String::new(),
                name: "Administrator".to_owned(),
                password: admin_password.to_owned(),
                role_id: ADMIN_ROLE_ID.to_owned(),
            })
            .await?;
        }
        Ok(())
    }

    async fn roles_by_id(&self) -> Result<HashMap<String, roles::Model>> {
        Ok(roles::Entity::find()
            .all(&self.conn)
            .await
            .map_err(db_err)?
            .into_iter()
            .map(|r| (r.id.clone(), r))
            .collect())
    }

    /// Find a user and their password hash by username, for sign-in.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn find_login(&self, username: &str) -> Result<Option<(UserInfo, String)>> {
        let Some(u) = users::Entity::find()
            .filter(users::Column::Username.eq(username))
            .one(&self.conn)
            .await
            .map_err(db_err)?
        else {
            return Ok(None);
        };
        let role = roles::Entity::find_by_id(&u.role_id)
            .one(&self.conn)
            .await
            .map_err(db_err)?;
        let hash = u.password.clone();
        Ok(Some((user_info(u, role.as_ref()), hash)))
    }

    /// Load one user.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn get_user(&self, id: &str) -> Result<Option<UserInfo>> {
        let Some(u) = users::Entity::find_by_id(id)
            .one(&self.conn)
            .await
            .map_err(db_err)?
        else {
            return Ok(None);
        };
        let role = roles::Entity::find_by_id(&u.role_id)
            .one(&self.conn)
            .await
            .map_err(db_err)?;
        Ok(Some(user_info(u, role.as_ref())))
    }

    /// Load a user's password hash.
    ///
    /// # Errors
    /// Returns [`Error::NotFound`] for an unknown user.
    pub async fn password_hash(&self, id: &str) -> Result<String> {
        users::Entity::find_by_id(id)
            .one(&self.conn)
            .await
            .map_err(db_err)?
            .map(|u| u.password)
            .ok_or_else(|| Error::NotFound("User not found".into()))
    }

    /// Every user, by username.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn list_users(&self) -> Result<Vec<UserInfo>> {
        let roles = self.roles_by_id().await?;
        let rows = users::Entity::find()
            .order_by_asc(users::Column::Username)
            .all(&self.conn)
            .await
            .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|u| {
                let r = roles.get(&u.role_id);
                user_info(u, r)
            })
            .collect())
    }

    /// Create a user.
    ///
    /// # Errors
    /// Returns [`Error::Validation`] for a bad username, password or role, and
    /// [`Error::AlreadyExists`] when the username is taken.
    pub async fn create_user(&self, new: NewUser) -> Result<UserInfo> {
        domain::user::validate_password(&new.password)?;
        self.insert_user(new).await
    }

    /// Insert without the password length check, so the bootstrap admin can
    /// start with the documented `admin` password.
    async fn insert_user(&self, new: NewUser) -> Result<UserInfo> {
        domain::user::validate_username(&new.username)?;
        if roles::Entity::find_by_id(&new.role_id)
            .one(&self.conn)
            .await
            .map_err(db_err)?
            .is_none()
        {
            return Err(Error::Validation("Unknown role".into()));
        }
        let now = now_ms();
        let id = new_id();
        let hash = password::hash_password(&new.password)?;
        users::ActiveModel {
            id: Set(id.clone()),
            username: Set(new.username),
            email: Set(new.email.trim().to_owned()),
            name: Set(new.name.trim().to_owned()),
            password: Set(hash),
            role_id: Set(new.role_id),
            disabled: Set(false),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&self.conn)
        .await
        .map_err(|e| {
            if unique_violation(&e) {
                Error::AlreadyExists("That username is taken".into())
            } else {
                db_err(e)
            }
        })?;
        self.get_user(&id)
            .await?
            .ok_or_else(|| Error::Storage("user vanished".into()))
    }

    /// Apply a patch to a user. Disabling revokes every session.
    ///
    /// # Errors
    /// Returns [`Error::NotFound`] for an unknown user, [`Error::Validation`]
    /// for an unknown role, or [`Error::Forbidden`] when the change would
    /// leave no enabled admin.
    pub async fn update_user(&self, id: &str, patch: UserPatch) -> Result<UserInfo> {
        let Some(u) = users::Entity::find_by_id(id)
            .one(&self.conn)
            .await
            .map_err(db_err)?
        else {
            return Err(Error::NotFound("User not found".into()));
        };
        if let Some(role_id) = &patch.role_id {
            if roles::Entity::find_by_id(role_id)
                .one(&self.conn)
                .await
                .map_err(db_err)?
                .is_none()
            {
                return Err(Error::Validation("Unknown role".into()));
            }
        }
        let loses_admin = u.role_id == ADMIN_ROLE_ID
            && !u.disabled
            && (patch.disabled == Some(true)
                || patch.role_id.as_deref().is_some_and(|r| r != ADMIN_ROLE_ID));
        if loses_admin && self.enabled_admin_count().await? <= 1 {
            return Err(Error::Forbidden(
                "At least one enabled admin must remain".into(),
            ));
        }
        let disabling = patch.disabled == Some(true) && !u.disabled;
        let mut am: users::ActiveModel = u.into();
        if let Some(v) = patch.email {
            am.email = Set(v.trim().to_owned());
        }
        if let Some(v) = patch.name {
            am.name = Set(v.trim().to_owned());
        }
        if let Some(v) = patch.role_id {
            am.role_id = Set(v);
        }
        if let Some(v) = patch.disabled {
            am.disabled = Set(v);
        }
        am.updated_at = Set(now_ms());
        am.update(&self.conn).await.map_err(db_err)?;
        if disabling {
            self.revoke_user_sessions(id, None).await?;
        }
        self.get_user(id)
            .await?
            .ok_or_else(|| Error::NotFound("User not found".into()))
    }

    async fn enabled_admin_count(&self) -> Result<u64> {
        users::Entity::find()
            .filter(users::Column::RoleId.eq(ADMIN_ROLE_ID))
            .filter(users::Column::Disabled.eq(false))
            .count(&self.conn)
            .await
            .map_err(db_err)
    }

    /// Replace a user's password and revoke their sessions, except `keep`.
    ///
    /// # Errors
    /// Returns [`Error::Validation`] for a bad password or
    /// [`Error::NotFound`] for an unknown user.
    pub async fn set_password(
        &self,
        id: &str,
        new_password: &str,
        keep: Option<&str>,
    ) -> Result<()> {
        domain::user::validate_password(new_password)?;
        let hash = password::hash_password(new_password)?;
        let res = users::Entity::update_many()
            .col_expr(users::Column::Password, Expr::value(hash))
            .col_expr(users::Column::UpdatedAt, Expr::value(now_ms()))
            .filter(users::Column::Id.eq(id))
            .exec(&self.conn)
            .await
            .map_err(db_err)?;
        if res.rows_affected == 0 {
            return Err(Error::NotFound("User not found".into()));
        }
        self.revoke_user_sessions(id, keep).await
    }

    /// Delete a user who owns no servers. Their shares go with them.
    ///
    /// # Errors
    /// Returns [`Error::Forbidden`] when they still own servers or are the last
    /// enabled admin, and [`Error::NotFound`] for an unknown user.
    pub async fn delete_user(&self, id: &str) -> Result<()> {
        let Some(u) = users::Entity::find_by_id(id)
            .one(&self.conn)
            .await
            .map_err(db_err)?
        else {
            return Err(Error::NotFound("User not found".into()));
        };
        let owned = servers::Entity::find()
            .filter(servers::Column::OwnerId.eq(id))
            .count(&self.conn)
            .await
            .map_err(db_err)?;
        if owned > 0 {
            return Err(Error::Forbidden(
                "This user owns servers. Transfer or delete them first, or disable the user."
                    .into(),
            ));
        }
        if u.role_id == ADMIN_ROLE_ID && !u.disabled && self.enabled_admin_count().await? <= 1 {
            return Err(Error::Forbidden(
                "At least one enabled admin must remain".into(),
            ));
        }
        let txn = self.conn.begin().await.map_err(db_err)?;
        server_shares::Entity::delete_many()
            .filter(server_shares::Column::SubjectType.eq("user"))
            .filter(server_shares::Column::SubjectId.eq(id))
            .exec(&txn)
            .await
            .map_err(db_err)?;
        sessions::Entity::delete_many()
            .filter(sessions::Column::UserId.eq(id))
            .exec(&txn)
            .await
            .map_err(db_err)?;
        users::Entity::delete_by_id(id)
            .exec(&txn)
            .await
            .map_err(db_err)?;
        txn.commit().await.map_err(db_err)
    }

    /// Every role with its user count.
    ///
    /// # Errors
    /// Returns [`Error::Storage`] on a database failure.
    pub async fn list_roles(&self) -> Result<Vec<RoleInfo>> {
        let rows = roles::Entity::find()
            .order_by_desc(roles::Column::Builtin)
            .order_by_asc(roles::Column::Name)
            .all(&self.conn)
            .await
            .map_err(db_err)?;
        let counts: Vec<(String, i64)> = users::Entity::find()
            .select_only()
            .column(users::Column::RoleId)
            .column_as(users::Column::Id.count(), "n")
            .group_by(users::Column::RoleId)
            .into_tuple()
            .all(&self.conn)
            .await
            .map_err(db_err)?;
        let counts: HashMap<String, i64> = counts.into_iter().collect();
        Ok(rows
            .into_iter()
            .map(|r| RoleInfo {
                permissions: role_permissions(&r),
                user_count: counts
                    .get(&r.id)
                    .copied()
                    .map_or(0, |n| u64::try_from(n).unwrap_or(0)),
                id: r.id,
                name: r.name,
                description: r.description,
                builtin: r.builtin,
            })
            .collect())
    }

    /// One role.
    ///
    /// # Errors
    /// Returns [`Error::NotFound`] for an unknown role.
    pub async fn get_role(&self, id: &str) -> Result<RoleInfo> {
        self.list_roles()
            .await?
            .into_iter()
            .find(|r| r.id == id)
            .ok_or_else(|| Error::NotFound("Role not found".into()))
    }

    fn check_role_name(name: &str) -> Result<String> {
        let n = name.trim();
        if n.is_empty() || n.len() > 64 {
            return Err(Error::Validation(
                "Role name must be 1 to 64 characters".into(),
            ));
        }
        Ok(n.to_owned())
    }

    /// Create a custom role.
    ///
    /// # Errors
    /// Returns [`Error::AlreadyExists`] when the name is taken.
    pub async fn create_role(&self, draft: RoleDraft) -> Result<RoleInfo> {
        let name = Self::check_role_name(&draft.name)?;
        let now = now_ms();
        let id = new_id();
        roles::ActiveModel {
            id: Set(id.clone()),
            name: Set(name),
            description: Set(draft.description.trim().to_owned()),
            builtin: Set(false),
            permissions: Set(perm_strings(&draft.permissions)),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&self.conn)
        .await
        .map_err(|e| {
            if unique_violation(&e) {
                Error::AlreadyExists("A role with that name exists".into())
            } else {
                db_err(e)
            }
        })?;
        self.get_role(&id).await
    }

    /// Edit a role. The admin role cannot change; the built-in user role keeps
    /// its name but its permissions may change.
    ///
    /// # Errors
    /// Returns [`Error::Forbidden`] for the admin role, [`Error::NotFound`] for
    /// an unknown role, and [`Error::AlreadyExists`] for a taken name.
    pub async fn update_role(&self, id: &str, draft: RoleDraft) -> Result<RoleInfo> {
        if id == ADMIN_ROLE_ID {
            return Err(Error::Forbidden("The admin role can't be changed".into()));
        }
        let Some(r) = roles::Entity::find_by_id(id)
            .one(&self.conn)
            .await
            .map_err(db_err)?
        else {
            return Err(Error::NotFound("Role not found".into()));
        };
        let name = if r.builtin {
            r.name.clone()
        } else {
            Self::check_role_name(&draft.name)?
        };
        let mut am: roles::ActiveModel = r.into();
        am.name = Set(name);
        am.description = Set(draft.description.trim().to_owned());
        am.permissions = Set(perm_strings(&draft.permissions));
        am.updated_at = Set(now_ms());
        am.update(&self.conn).await.map_err(|e| {
            if unique_violation(&e) {
                Error::AlreadyExists("A role with that name exists".into())
            } else {
                db_err(e)
            }
        })?;
        self.get_role(id).await
    }

    /// Delete a custom role nobody holds. Shares made to it go with it.
    ///
    /// # Errors
    /// Returns [`Error::Forbidden`] for a built-in role or one still in use.
    pub async fn delete_role(&self, id: &str) -> Result<()> {
        let Some(r) = roles::Entity::find_by_id(id)
            .one(&self.conn)
            .await
            .map_err(db_err)?
        else {
            return Err(Error::NotFound("Role not found".into()));
        };
        if r.builtin {
            return Err(Error::Forbidden("Built-in roles can't be deleted".into()));
        }
        let holders = users::Entity::find()
            .filter(users::Column::RoleId.eq(id))
            .count(&self.conn)
            .await
            .map_err(db_err)?;
        if holders > 0 {
            return Err(Error::Forbidden(
                "Move the users holding this role to another role first".into(),
            ));
        }
        let txn = self.conn.begin().await.map_err(db_err)?;
        server_shares::Entity::delete_many()
            .filter(server_shares::Column::SubjectType.eq("role"))
            .filter(server_shares::Column::SubjectId.eq(id))
            .exec(&txn)
            .await
            .map_err(db_err)?;
        roles::Entity::delete_by_id(id)
            .exec(&txn)
            .await
            .map_err(db_err)?;
        txn.commit().await.map_err(db_err)
    }
}
