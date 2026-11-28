//! Folder limits on a bucket grant. `None` reaches the whole bucket; `Some`
//! reaches only keys that start with one of the listed folder prefixes.
//!
//! Ported from s3-viewer's `packages/shared/src/folder-scope.ts`.

use std::collections::BTreeSet;

/// The most folders one grant may list.
pub const MAX_GRANT_FOLDERS: usize = 20;

/// Message for a path the caller may not open because of `.` or `..`.
pub const DOT_SEGMENTS_MESSAGE: &str =
    "Paths with . or .. segments can only be opened by the server owner.";

fn is_dot_segment(segment: &str) -> bool {
    segment == "." || segment == ".."
}

fn segments(path: &str) -> impl Iterator<Item = &str> {
    path.split(['/', '\\'])
}

/// Whether any segment of `path` is `.` or `..`. Storage may resolve these and
/// escape a folder, or (path-style) the bucket.
#[must_use]
pub fn has_dot_segment(path: &str) -> bool {
    segments(path).any(is_dot_segment)
}

/// Like [`has_dot_segment`], but a trailing `.` is allowed because a listing
/// prefix such as `logs/2024.` is a partial name, not a segment.
#[must_use]
pub fn prefix_has_dot_segment(prefix: &str) -> bool {
    let parts: Vec<&str> = segments(prefix).collect();
    match parts.split_last() {
        Some((last, rest)) => *last == ".." || rest.iter().any(|s| is_dot_segment(s)),
        None => false,
    }
}

/// Sort, dedupe, and drop folders already covered by a shorter one.
#[must_use]
pub fn normalize_folders<S: AsRef<str>>(folders: &[S]) -> Vec<String> {
    let unique: BTreeSet<&str> = folders.iter().map(AsRef::as_ref).collect();
    unique
        .iter()
        .filter(|folder| {
            !unique
                .iter()
                .any(|other| other != *folder && folder.starts_with(*other))
        })
        .map(|s| (*s).to_owned())
        .collect()
}

fn under(scope: &[String], path: &str) -> bool {
    scope.iter().any(|folder| path.starts_with(folder.as_str()))
}

/// Whether an object key is reachable under `scope`.
#[must_use]
pub fn is_in_folder_scope(scope: Option<&[String]>, path: &str) -> bool {
    match scope {
        None => true,
        Some(s) => !has_dot_segment(path) && under(s, path),
    }
}

/// Whether a listing prefix is reachable under `scope`.
#[must_use]
pub fn is_prefix_in_folder_scope(scope: Option<&[String]>, prefix: &str) -> bool {
    match scope {
        None => true,
        Some(s) => !prefix_has_dot_segment(prefix) && under(s, prefix),
    }
}

/// Whether `outer` reaches everything `inner` reaches.
#[must_use]
pub fn folder_scope_covers(outer: Option<&[String]>, inner: Option<&[String]>) -> bool {
    match (outer, inner) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(o), Some(i)) => i.iter().all(|f| is_in_folder_scope(Some(o), f)),
    }
}

/// Union of two scopes; `None` (whole bucket) absorbs everything.
#[must_use]
pub fn union_scopes(a: Option<&[String]>, b: Option<&[String]>) -> Option<Vec<String>> {
    match (a, b) {
        (Some(x), Some(y)) => {
            let all: Vec<&String> = x.iter().chain(y.iter()).collect();
            Some(normalize_folders(&all))
        }
        _ => None,
    }
}

/// The next folder level under `prefix` that leads toward a folder in `scope`.
/// Used to show a navigable path to a user whose grant starts deeper down.
#[must_use]
pub fn folders_leading_to_scope(scope: &[String], prefix: &str) -> Vec<String> {
    let mut children = BTreeSet::new();
    for folder in scope {
        if folder == prefix || !folder.starts_with(prefix) {
            continue;
        }
        let rest = &folder[prefix.len()..];
        let end = rest.find('/').map_or(0, |i| i + 1);
        children.insert(format!("{prefix}{}", &rest[..end]));
    }
    children.into_iter().collect()
}

/// Validate a folder list for a new grant: non-empty, at most
/// [`MAX_GRANT_FOLDERS`], each ending in `/` with no dot segments.
///
/// # Errors
/// Returns [`crate::Error::Validation`] describing the first problem.
pub fn validate_folders(folders: &[String]) -> crate::Result<Vec<String>> {
    if folders.is_empty() {
        return Err(crate::Error::Validation(
            "Choose at least one folder".into(),
        ));
    }
    if folders.len() > MAX_GRANT_FOLDERS {
        return Err(crate::Error::Validation(format!(
            "A grant can list at most {MAX_GRANT_FOLDERS} folders"
        )));
    }
    for f in folders {
        if f.is_empty() || !f.ends_with('/') || f.starts_with('/') || has_dot_segment(f) {
            return Err(crate::Error::Validation(format!("Invalid folder: {f}")));
        }
    }
    Ok(normalize_folders(folders))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests may unwrap")]
mod tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn normalize_drops_nested_and_duplicates() {
        assert_eq!(
            normalize_folders(&["a/b/", "a/", "c/", "a/"]),
            v(&["a/", "c/"])
        );
    }

    #[test]
    fn scope_checks_prefix_and_dot_segments() {
        let scope = v(&["landing/"]);
        assert!(is_in_folder_scope(Some(&scope), "landing/index.html"));
        assert!(!is_in_folder_scope(Some(&scope), "secret/x"));
        assert!(!is_in_folder_scope(Some(&scope), "landing/../secret/x"));
        assert!(is_in_folder_scope(None, "anything/../x"));
    }

    #[test]
    fn prefix_allows_trailing_single_dot() {
        let scope = v(&["logs/"]);
        assert!(is_prefix_in_folder_scope(Some(&scope), "logs/2024."));
        assert!(!is_prefix_in_folder_scope(Some(&scope), "logs/.."));
        assert!(!is_prefix_in_folder_scope(Some(&scope), "logs/./x"));
    }

    #[test]
    fn covers_and_union() {
        let outer = v(&["a/"]);
        let inner = v(&["a/b/"]);
        assert!(folder_scope_covers(Some(&outer), Some(&inner)));
        assert!(!folder_scope_covers(Some(&inner), Some(&outer)));
        assert!(!folder_scope_covers(Some(&outer), None));
        assert!(folder_scope_covers(None, None));
        assert_eq!(union_scopes(Some(&outer), Some(&inner)), Some(v(&["a/"])));
        assert_eq!(union_scopes(None, Some(&inner)), None);
    }

    #[test]
    fn leading_folders_step_one_level() {
        let scope = v(&["a/b/c/", "a/d/", "x/"]);
        assert_eq!(folders_leading_to_scope(&scope, ""), v(&["a/", "x/"]));
        assert_eq!(folders_leading_to_scope(&scope, "a/"), v(&["a/b/", "a/d/"]));
        assert!(folders_leading_to_scope(&scope, "a/d/").is_empty());
    }

    #[test]
    fn validate_rejects_bad_folders() {
        assert!(validate_folders(&[]).is_err());
        assert!(validate_folders(&v(&["no-slash"])).is_err());
        assert!(validate_folders(&v(&["a/../"])).is_err());
        assert_eq!(validate_folders(&v(&["a/", "a/b/"])).unwrap(), v(&["a/"]));
    }
}
