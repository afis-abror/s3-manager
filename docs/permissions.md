# Permissions

Access has two layers: what a user's **role** lets them do across the
instance, and what **shares** let them do on a server. The rules are pure
functions in [`crates/domain/src/access.rs`](../crates/domain/src/access.rs),
tested case by case there.

## Roles and global permissions

Every user holds one role. A role is a named set of permissions:

| Permission | Allows |
|---|---|
| `server.create` | Connecting new S3 servers. The creator owns the server. |
| `server.share` | Sharing servers the user manages (owners can always share their own). |
| `server.manage_all` | Owner access to every server, shared or not. |
| `user.manage` | Creating, editing and disabling users, and resetting passwords. |
| `role.manage` | Creating, editing and deleting custom roles. |
| `audit.view_all` | Reading the activity log of every server. |
| `session.manage_all` | Listing and revoking everyone's sessions. |

Two roles are built in:

- `admin` holds every permission and cannot be edited or deleted.
- `user` starts with no permissions. Admins can change what it grants but
  cannot delete it. New users get it unless another role is chosen.

Admins create the rest. Two guards stop a role manager from raising their own
power: a role can only be given permissions the editor holds, and only a user
holding every permission can grant the `admin` role. The last enabled admin
cannot be disabled, demoted or deleted.

## Server levels

On one server a user has one of four levels. Each includes the ones below it.

| Level | Adds |
|---|---|
| `VIEWER` | list buckets and objects, preview, download, zip |
| `EDITOR` | upload, delete, rename, move, copy, edit metadata, create folders and buckets |
| `MANAGER` | rename the server, take buckets off its list, manage shares (with `server.share`) |
| `OWNER` | delete the server, replace its credentials, delete buckets from storage |

The owner is the user who connected the server. Holders of
`server.manage_all` count as owners everywhere.

## Shares

A share gives one **user** or every holder of one **role** a level on a
server. A user's level is the highest of the share made to them and the
share made to their role.

A share reaches buckets in one of two ways:

- **All buckets**: every bucket on the server, at the share's level.
- **Listed buckets**: only the buckets it names. Each grant has its own level
  (never above the share's) and can be limited to folders such as `team/`.
  Managers always get whole buckets.

When two shares reach the same bucket, the higher level wins; at equal
levels the folder lists are merged.

### Folder limits

A user limited to folders can open only keys that start with one of them.
Browsing above a folder shows only the path down to it. Keys with `.` or `..`
segments are refused for everyone below owner, because some storage providers
resolve them and would let a key escape its folder.

### Who may share what

- Owners may share at any level below owner.
- Managers also need `server.share`, may only give a level below their own,
  and may only grant buckets and folders they reach themselves.
- The same check runs on the old version of a share before it is changed or
  removed, so a manager cannot touch a share wider than their own access.

## Bucket list

Owners and users with an all-buckets share see what the credentials can list
(or the server's allow-list when it is restricted). Everyone else sees only
the buckets granted to them. A server can be restricted to an allow-list;
then even the owner reaches only those buckets.

## Removing and deleting buckets

- **Remove from server** (managers): only on a restricted server. It takes
  the bucket off the allow-list and drops its grants; storage is untouched.
  On an unrestricted server the list comes from storage, so there is nothing
  to remove it from.
- **Delete bucket** (owners, session under 24 hours old): deletes the bucket
  in storage, optionally after deleting every object, version and unfinished
  upload in it, then drops it from the allow-list and every grant.
- **Deleted elsewhere**: each bucket listing compares the allow-list and
  grants with storage and forgets buckets that storage says no longer exist.
  Access errors and outages never count as "deleted". The log records this as
  `bucket.missing` by `system`.

## Activity log

- Readers: anyone at or above the server's `view role` (default `MANAGER`),
  plus holders of `audit.view_all`. Readers below manager see rows in the
  buckets they reach and their own rows outside buckets.
- `credentials.update` rows are shown to owners only.
- Settings: anyone at or above the `manage role` (default `OWNER`). Changes
  that hide activity (turning the log off, shorter retention, logging less,
  changing who reads or manages it) are owner-only and need a session under
  24 hours old.
