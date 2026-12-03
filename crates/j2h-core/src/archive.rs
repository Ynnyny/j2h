//! Module A (part 1): reading a mod archive without ever trusting it.
//!
//! A JAR is a ZIP whose entries are attacker-controlled: names can try to
//! escape the extraction root, declared sizes can lie, and a few kilobytes of
//! compressed zeros can inflate without end. Nothing here writes to disk, and
//! every read goes through a ceiling, so analysis of an untrusted mod cannot
//! exhaust memory or touch files outside the workspace.
//!
//! The limits mirror the ones Horizon documents for a content mod's files
//! (65,536 files, 16 MiB each, 512 MiB in all) so that a mod which fits j2h's
//! intake also fits the target package format.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Ceilings applied to every archive j2h opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Largest number of entries accepted.
    pub max_entries: usize,
    /// Largest single entry accepted, in bytes.
    pub max_entry: u64,
    /// Largest total of all entries read, in bytes.
    pub max_total: u64,
    /// Largest text entry (metadata, JSON) read as a string.
    pub max_text: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_entries: 65_536,
            max_entry: 16 << 20,
            max_total: 512 << 20,
            max_text: 16 << 20,
        }
    }
}

#[derive(Debug)]
pub enum ArchiveError {
    Io(std::io::Error),
    Zip(String),
    /// A path that could escape an extraction root or address a device.
    UnsafePath(String),
    TooManyEntries { found: usize, limit: usize },
    EntryTooLarge { name: String, limit: u64 },
    TotalTooLarge { limit: u64 },
    NotUtf8 { name: String },
    Missing { name: String },
}

impl std::fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "io error: {e}"),
            Self::Zip(e) => write!(f, "not a readable zip archive: {e}"),
            Self::UnsafePath(p) => write!(f, "unsafe entry path: {p:?}"),
            Self::TooManyEntries { found, limit } => {
                write!(f, "archive has {found} entries, the limit is {limit}")
            }
            Self::EntryTooLarge { name, limit } => {
                write!(f, "entry {name:?} is larger than the {limit} byte limit")
            }
            Self::TotalTooLarge { limit } => {
                write!(f, "archive content is larger than the {limit} byte limit")
            }
            Self::NotUtf8 { name } => write!(f, "entry {name:?} is not UTF-8 text"),
            Self::Missing { name } => write!(f, "entry {name:?} is not in the archive"),
        }
    }
}

impl std::error::Error for ArchiveError {}

impl From<std::io::Error> for ArchiveError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// Whether an archive path is safe to use as a relative path.
///
/// Refuses absolute paths, `..`, empty and `.` parts, backslashes, colons
/// (a Windows drive or an alternate data stream) and control characters.
pub fn is_safe_path(name: &str) -> bool {
    if name.is_empty() || name.starts_with('/') || name.contains(['\\', ':', '\0']) {
        return false;
    }
    if name.bytes().any(|b| b < 0x20) {
        return false;
    }
    let parts: Vec<&str> = name.split('/').collect();
    // A trailing slash is a directory entry: its last part is empty.
    let last = parts.len() - 1;
    parts
        .iter()
        .enumerate()
        .all(|(i, p)| !p.is_empty() && *p != "." && *p != ".." || (i == last && p.is_empty()))
        && !parts[..last].iter().any(|p| p.is_empty() || *p == "." || *p == "..")
}

/// One entry of an archive, as j2h inventories it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// The size the archive declares; a claim, never a guarantee.
    pub declared_size: u64,
    pub compressed_size: u64,
    pub is_dir: bool,
}

/// A read-only view of a mod archive with a spending budget.
pub struct Archive {
    path: PathBuf,
    zip: zip::ZipArchive<BufReader<File>>,
    limits: Limits,
    spent: u64,
}

impl Archive {
    pub fn open(path: &Path, limits: Limits) -> Result<Self, ArchiveError> {
        let file = File::open(path)?;
        let mut zip = zip::ZipArchive::new(BufReader::new(file))
            .map_err(|e| ArchiveError::Zip(e.to_string()))?;
        if zip.len() > limits.max_entries {
            return Err(ArchiveError::TooManyEntries {
                found: zip.len(),
                limit: limits.max_entries,
            });
        }
        // The declared total is checked up front so a zip bomb is refused
        // before any entry is inflated.
        let mut declared: u64 = 0;
        for i in 0..zip.len() {
            let Ok(entry) = zip.by_index_raw(i) else {
                continue;
            };
            declared = declared.saturating_add(entry.size());
        }
        if declared > limits.max_total {
            return Err(ArchiveError::TotalTooLarge {
                limit: limits.max_total,
            });
        }
        Ok(Self {
            path: path.to_path_buf(),
            zip,
            limits,
            spent: 0,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// Every entry, in archive order. Unsafe paths are kept in the list with
    /// their names intact: the analyzer reports them, it never extracts them.
    pub fn entries(&mut self) -> Vec<Entry> {
        let mut out = Vec::with_capacity(self.zip.len());
        for i in 0..self.zip.len() {
            let Ok(e) = self.zip.by_index_raw(i) else {
                continue;
            };
            // A name the reader cannot decode is kept as an empty string and
            // reported by the caller through `unsafe_paths`, never extracted.
            let name = e.name().map(|n| n.into_owned()).unwrap_or_default();
            out.push(Entry {
                name,
                declared_size: e.size(),
                compressed_size: e.compressed_size(),
                is_dir: e.is_dir(),
            });
        }
        out
    }

    /// Entry names, without directory entries.
    pub fn file_names(&mut self) -> Vec<String> {
        self.entries()
            .into_iter()
            .filter(|e| !e.is_dir)
            .map(|e| e.name)
            .collect()
    }

    pub fn has(&mut self, name: &str) -> bool {
        self.zip.by_name(name).is_ok()
    }

    /// Reads one entry, refusing anything over `max` or over the remaining
    /// budget. The read is capped by `take`, so a lying declared size cannot
    /// make the process allocate without end.
    pub fn read(&mut self, name: &str, max: u64) -> Result<Vec<u8>, ArchiveError> {
        if !is_safe_path(name) {
            return Err(ArchiveError::UnsafePath(name.to_owned()));
        }
        let limit = max.min(self.limits.max_entry);
        let entry = self
            .zip
            .by_name(name)
            .map_err(|_| ArchiveError::Missing {
                name: name.to_owned(),
            })?;
        if entry.size() > limit {
            return Err(ArchiveError::EntryTooLarge {
                name: name.to_owned(),
                limit,
            });
        }
        let remaining = self.limits.max_total.saturating_sub(self.spent);
        let mut out = Vec::with_capacity(entry.size() as usize);
        entry
            .take(limit.saturating_add(1))
            .read_to_end(&mut out)
            .map_err(ArchiveError::Io)?;
        if out.len() as u64 > limit {
            return Err(ArchiveError::EntryTooLarge {
                name: name.to_owned(),
                limit,
            });
        }
        self.spent = self.spent.saturating_add(out.len() as u64);
        if self.spent > self.limits.max_total || out.len() as u64 > remaining {
            return Err(ArchiveError::TotalTooLarge {
                limit: self.limits.max_total,
            });
        }
        Ok(out)
    }

    /// Reads one entry as UTF-8 text, under the text ceiling.
    pub fn read_text(&mut self, name: &str) -> Result<String, ArchiveError> {
        let max = self.limits.max_text;
        let bytes = self.read(name, max)?;
        String::from_utf8(bytes).map_err(|_| ArchiveError::NotUtf8 {
            name: name.to_owned(),
        })
    }

    /// Reads one entry as text, treating a missing entry as `None`.
    pub fn read_text_opt(&mut self, name: &str) -> Result<Option<String>, ArchiveError> {
        if !self.has(name) {
            return Ok(None);
        }
        self.read_text(name).map(Some)
    }
}

/// The SHA-256 of a file, streamed so a large JAR never sits in memory twice.
pub fn sha256_file(path: &Path) -> Result<String, ArchiveError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex(&hasher.finalize())
}

pub fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

/// Names in `names` that are not safe, with a reason each.
pub fn unsafe_paths(names: &[String]) -> Vec<String> {
    let mut out: BTreeSet<String> = BTreeSet::new();
    for n in names {
        if !is_safe_path(n) {
            out.insert(n.clone());
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn safe_paths() {
        for ok in [
            "fabric.mod.json",
            "assets/mod/textures/block/a.png",
            "data/mod/recipe/x.json",
            "META-INF/mods.toml",
            "a/b/",
        ] {
            assert!(is_safe_path(ok), "{ok} should be safe");
        }
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "a/../../x",
            "a/./b",
            "a//b",
            "C:\\x",
            "a\\b",
            "a:b",
            "a\0b",
            "a/\u{1}b",
        ] {
            assert!(!is_safe_path(bad), "{bad:?} should be refused");
        }
    }

    fn zip_with(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in entries {
            w.start_file(*name, opts).unwrap();
            w.write_all(bytes).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    fn temp(name: &str, bytes: &[u8]) -> PathBuf {
        let p = std::env::temp_dir().join(format!("j2h-test-{}-{}", std::process::id(), name));
        std::fs::write(&p, bytes).unwrap();
        p
    }

    #[test]
    fn reads_entries_and_text() {
        let p = temp(
            "basic.zip",
            &zip_with(&[
                ("fabric.mod.json", b"{\"id\":\"x\"}"),
                ("a/b.bin", &[0u8; 1000]),
            ]),
        );
        let mut a = Archive::open(&p, Limits::default()).unwrap();
        assert_eq!(a.file_names(), vec!["fabric.mod.json", "a/b.bin"]);
        assert_eq!(a.read_text("fabric.mod.json").unwrap(), "{\"id\":\"x\"}");
        assert_eq!(a.read("a/b.bin", 4096).unwrap().len(), 1000);
        assert!(matches!(
            a.read_text("nope.json"),
            Err(ArchiveError::Missing { .. })
        ));
        assert!(a.read_text_opt("nope.json").unwrap().is_none());
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn refuses_oversized_entry_and_unsafe_read() {
        let p = temp("big.zip", &zip_with(&[("big.bin", &vec![7u8; 4096])]));
        let mut a = Archive::open(&p, Limits::default()).unwrap();
        assert!(matches!(
            a.read("big.bin", 100),
            Err(ArchiveError::EntryTooLarge { .. })
        ));
        assert!(matches!(
            a.read("../big.bin", 100),
            Err(ArchiveError::UnsafePath(_))
        ));
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn refuses_declared_total_over_budget() {
        let p = temp("bomb.zip", &zip_with(&[("zeros.bin", &vec![0u8; 200_000])]));
        let limits = Limits {
            max_total: 1000,
            ..Limits::default()
        };
        assert!(matches!(
            Archive::open(&p, limits),
            Err(ArchiveError::TotalTooLarge { .. })
        ));
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn refuses_non_zip() {
        let p = temp("notzip.zip", b"this is not a zip file at all");
        assert!(matches!(
            Archive::open(&p, Limits::default()),
            Err(ArchiveError::Zip(_))
        ));
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn hash_is_stable() {
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
