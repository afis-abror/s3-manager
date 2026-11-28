//! Zip downloads of a selection of objects and folders, streamed while the
//! objects are read. Entries are stored without compression: most objects
//! people zip are already compressed, and storing keeps CPU flat.

use crate::error::{S3Error, S3Result};
use crate::objects::{base_name, Bucket};
use async_zip::base::write::ZipFileWriter;
use async_zip::{Compression, ZipEntryBuilder};
use bytes::Bytes;
use std::collections::{HashMap, HashSet};
use tokio_util::compat::{
    FuturesAsyncWriteCompatExt, TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt,
};
use tokio_util::io::ReaderStream;

/// One file in the zip.
#[derive(Debug, Clone)]
pub struct ArchiveEntry {
    /// Object key.
    pub key: String,
    /// Path inside the zip.
    pub name: String,
    /// Bytes.
    pub size: i64,
}

fn is_folder_key(key: &str) -> bool {
    key.ends_with('/')
}

fn parent_of(key: &str) -> &str {
    let trimmed = key.strip_suffix('/').unwrap_or(key);
    trimmed.rfind('/').map_or("", |i| &trimmed[..=i])
}

/// The deepest folder every selected key sits under; entry names start there.
#[must_use]
pub fn archive_root(keys: &[String]) -> String {
    let mut root = keys
        .first()
        .map(|k| parent_of(k).to_owned())
        .unwrap_or_default();
    for key in keys {
        let parent = parent_of(key);
        while !root.is_empty() && !parent.starts_with(root.as_str()) {
            let cut = root[..root.len() - 1].rfind('/').map_or(0, |i| i + 1);
            root.truncate(cut);
        }
    }
    root
}

/// `folder.zip` for one selected folder, else `bucket.zip`.
#[must_use]
pub fn archive_filename(bucket: &str, keys: &[String]) -> String {
    match keys {
        [only] if is_folder_key(only) => format!("{}.zip", base_name(only)),
        _ => format!("{bucket}.zip"),
    }
}

/// Make a key safe as a zip path: printable, no empty or `.` segments, and no
/// `..` that climbs above the root. `None` when nothing is left.
#[must_use]
pub fn normalize_entry_name(name: &str) -> Option<String> {
    let printable: String = name
        .chars()
        .map(|c| {
            if (c as u32) < 32 || c as u32 == 127 {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut segments: Vec<&str> = Vec::new();
    for (i, raw) in printable.split(['/', '\\']).enumerate() {
        let seg = if i == 0 { strip_drive(raw) } else { raw };
        match seg {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            s => segments.push(s),
        }
    }
    if segments.is_empty() {
        None
    } else {
        Some(segments.join("/"))
    }
}

/// Drop leading `C:`-style drive prefixes, which extractors would honour.
fn strip_drive(mut seg: &str) -> &str {
    while let Some(i) = seg.find(':') {
        let head = &seg[..i];
        if head.is_empty() || !head.chars().all(|c| c.is_alphanumeric() || c == '_') {
            break;
        }
        seg = &seg[i + 1..];
    }
    seg
}

fn entry_name(key: &str, root: &str) -> String {
    normalize_entry_name(key.strip_prefix(root).unwrap_or(key))
        .or_else(|| normalize_entry_name(base_name(key)))
        .unwrap_or_else(|| "file".to_owned())
}

/// Suffix names that collide case-insensitively, since macOS and Windows
/// extract that way and would overwrite one file with another.
fn distinct(name: String, used: &mut HashSet<String>, next: &mut HashMap<String, u32>) -> String {
    let folded = name.to_lowercase();
    let mut candidate = name.clone();
    let mut n = next.get(&folded).copied().unwrap_or(2);
    while used.contains(&candidate.to_lowercase()) {
        candidate = format!("{name}.{n}");
        n += 1;
    }
    next.insert(folded, n);
    used.insert(candidate.to_lowercase());
    candidate
}

/// Expand the selection into files. `allowed` filters keys the caller may
/// read (folder scope). Fails when limits are exceeded.
///
/// # Errors
/// Returns [`S3Error::TooLarge`] past `max_objects` or `max_bytes`, or the
/// classified provider error.
pub async fn collect_entries(
    bucket: &Bucket,
    keys: &[String],
    allowed: impl Fn(&str) -> bool,
    max_objects: usize,
    max_bytes: u64,
) -> S3Result<Vec<ArchiveEntry>> {
    let root = archive_root(keys);
    let mut seen = HashSet::new();
    let mut files: Vec<(String, i64)> = Vec::new();
    for key in keys {
        if is_folder_key(key) {
            let mut token = None;
            loop {
                let page = bucket.list_keys(key, token).await?;
                for o in page.objects {
                    if !is_folder_key(&o.key) && allowed(&o.key) && seen.insert(o.key.clone()) {
                        files.push((o.key, o.size.unwrap_or(0)));
                    }
                }
                if files.len() > max_objects {
                    return Err(S3Error::TooLarge(format!(
                        "A zip can hold at most {max_objects} files"
                    )));
                }
                match page.next_token {
                    Some(t) => token = Some(t),
                    None => break,
                }
            }
        } else if allowed(key) && seen.insert(key.clone()) {
            let head = bucket.settings(key).await?;
            files.push((key.clone(), head.content_length));
        }
    }
    if files.len() > max_objects {
        return Err(S3Error::TooLarge(format!(
            "A zip can hold at most {max_objects} files"
        )));
    }
    let total: u64 = files
        .iter()
        .map(|(_, s)| u64::try_from(*s).unwrap_or(0))
        .sum();
    if total > max_bytes {
        return Err(S3Error::TooLarge(format!(
            "A zip can hold at most {:.1} GiB",
            max_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
        )));
    }
    let mut used = HashSet::new();
    let mut next = HashMap::new();
    Ok(files
        .into_iter()
        .map(|(key, size)| {
            let name = distinct(entry_name(&key, &root), &mut used, &mut next);
            ArchiveEntry { key, name, size }
        })
        .collect())
}

/// Stream a zip of `entries`. Bytes flow as objects are read; a read error
/// ends the stream early, which the browser reports as a failed download.
#[must_use]
pub fn stream_zip(
    bucket: Bucket,
    entries: Vec<ArchiveEntry>,
) -> ReaderStream<tokio::io::DuplexStream> {
    let (reader, writer) = tokio::io::duplex(256 * 1024);
    tokio::spawn(async move {
        if let Err(e) = write_zip(&bucket, entries, writer).await {
            tracing::warn!(error = %e, bucket = bucket.name(), "zip stream stopped");
        }
    });
    ReaderStream::new(reader)
}

async fn write_zip(
    bucket: &Bucket,
    entries: Vec<ArchiveEntry>,
    out: tokio::io::DuplexStream,
) -> Result<(), String> {
    let mut zip = ZipFileWriter::new(out.compat_write());
    for e in entries {
        let (body, _) = bucket
            .get_stream(&e.key)
            .await
            .map_err(|err| err.to_string())?;
        let builder = ZipEntryBuilder::new(e.name.clone().into(), Compression::Stored);
        let mut entry = zip
            .write_entry_stream(builder)
            .await
            .map_err(|err| err.to_string())?;
        let mut src = body.into_async_read().compat();
        futures_util::io::copy(&mut src, &mut entry)
            .await
            .map_err(|err| err.to_string())?;
        entry.close().await.map_err(|err| err.to_string())?;
    }
    let mut inner = zip.close().await.map_err(|e| e.to_string())?.compat_write();
    tokio::io::AsyncWriteExt::shutdown(&mut inner)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Bytes type the zip stream yields.
pub type ZipChunk = Result<Bytes, std::io::Error>;

#[cfg(test)]
mod tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn root_is_common_parent() {
        assert_eq!(archive_root(&v(&["a/b/c.txt", "a/b/d/"])), "a/b/");
        assert_eq!(archive_root(&v(&["a/b/c.txt", "a/x.txt"])), "a/");
        assert_eq!(archive_root(&v(&["a/b/", "c.txt"])), "");
        assert_eq!(archive_root(&v(&["photos/"])), "");
    }

    #[test]
    fn file_names() {
        assert_eq!(archive_filename("bkt", &v(&["photos/2024/"])), "2024.zip");
        assert_eq!(archive_filename("bkt", &v(&["a.txt", "b.txt"])), "bkt.zip");
    }

    #[test]
    fn entry_names_are_safe() {
        assert_eq!(normalize_entry_name("a//b/./c"), Some("a/b/c".to_owned()));
        assert_eq!(normalize_entry_name("../x"), None);
        assert_eq!(normalize_entry_name("a/../b"), Some("b".to_owned()));
        assert_eq!(normalize_entry_name("C:/x"), Some("x".to_owned()));
        assert_eq!(normalize_entry_name("a\u{1}b"), Some("a_b".to_owned()));
    }

    #[test]
    fn collisions_get_suffixes() {
        let mut used = HashSet::new();
        let mut next = HashMap::new();
        assert_eq!(distinct("A.txt".into(), &mut used, &mut next), "A.txt");
        assert_eq!(distinct("a.txt".into(), &mut used, &mut next), "a.txt.2");
        assert_eq!(distinct("a.txt".into(), &mut used, &mut next), "a.txt.3");
    }
}
