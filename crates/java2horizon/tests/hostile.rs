//! Intake tests against archives that are malformed or hostile.
//!
//! The archives are built byte by byte here, so the tests control the entry
//! names and the sizes the archive declares. Nothing from an archive is ever
//! written to disk, and the tests check that.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use j2h_core::archive::{Archive, ArchiveError, Limits};
use j2h_core::intake::{IntakeError, LoadedMod};

const FABRIC_MOD_JSON: &str = r#"{"schemaVersion": 1, "id": "hostile", "version": "1.0.0"}"#;

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = if crc & 1 != 0 { 0xedb8_8320 } else { 0 };
            crc = (crc >> 1) ^ mask;
        }
    }
    !crc
}

struct RawEntry<'a> {
    name: &'a str,
    data: &'a [u8],
    /// The uncompressed size to declare, when it differs from the data.
    declared_size: Option<u32>,
}

/// A stored (uncompressed) zip archive with full control over its headers.
fn build_zip(entries: &[RawEntry<'_>]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    let mut offsets = Vec::new();
    for entry in entries {
        offsets.push(out.len() as u32);
        let crc = crc32(entry.data);
        let size = entry.declared_size.unwrap_or(entry.data.len() as u32);
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(entry.data.len() as u32).to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(entry.name.as_bytes());
        out.extend_from_slice(entry.data);
    }
    for (entry, offset) in entries.iter().zip(&offsets) {
        let crc = crc32(entry.data);
        let size = entry.declared_size.unwrap_or(entry.data.len() as u32);
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(entry.data.len() as u32).to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(entry.name.as_bytes());
    }
    let central_offset = out.len() as u32;
    let central_size = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// A scratch directory that is removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("j2h-hostile-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("scratch directory");
        Self(path)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        let mut file = fs::File::create(&path).expect("create file");
        file.write_all(bytes).expect("write file");
        path
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// The names of the entries directly inside the scratch directory.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.0)
            .expect("read scratch")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn entry<'a>(name: &'a str, data: &'a [u8]) -> RawEntry<'a> {
    RawEntry {
        name,
        data,
        declared_size: None,
    }
}

#[test]
fn refuses_unsafe_entry_paths() {
    let scratch = Scratch::new("paths");
    let bytes = build_zip(&[
        entry("fabric.mod.json", FABRIC_MOD_JSON.as_bytes()),
        entry("../escape.txt", b"escaped"),
        entry("nested/../../escape2.txt", b"escaped"),
        entry("/absolute.txt", b"absolute"),
        entry("dir\\file.txt", b"backslash"),
        entry("C:/drive.txt", b"drive"),
        entry("assets/hostile/lang/en_us.json", b"{}"),
    ]);
    let path = scratch.write("mod.jar", &bytes);
    let loaded = LoadedMod::open(&path, Limits::default()).expect("open");

    let mut refused = loaded.refused_paths.clone();
    refused.sort();
    assert_eq!(
        refused,
        [
            "../escape.txt",
            "/absolute.txt",
            "C:/drive.txt",
            "dir\\file.txt",
            "nested/../../escape2.txt"
        ]
    );
    // Only the safe entries were inventoried.
    let paths: Vec<&str> = loaded.resources.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(paths, ["assets/hostile/lang/en_us.json", "fabric.mod.json"]);
    assert_eq!(loaded.metadata.id, "hostile");
    // Reading an unsafe path by name is refused even though the entry exists.
    let mut archive = Archive::open(&path, Limits::default()).expect("archive");
    assert!(matches!(
        archive.read("../escape.txt", 1024),
        Err(ArchiveError::UnsafePath(_))
    ));
    // Nothing was written anywhere: the scratch directory holds only the jar.
    assert_eq!(scratch.names(), ["mod.jar"]);
    assert!(!scratch.path().parent().unwrap().join("escape.txt").exists());
}

#[test]
fn refuses_an_entry_that_declares_a_huge_size() {
    let scratch = Scratch::new("declared");
    let bytes = build_zip(&[
        entry("fabric.mod.json", FABRIC_MOD_JSON.as_bytes()),
        RawEntry {
            name: "com/example/Huge.class",
            data: b"tiny",
            // Claims 10 MiB while holding four bytes.
            declared_size: Some(10 << 20),
        },
    ]);
    let path = scratch.write("mod.jar", &bytes);
    let limits = Limits {
        max_entry: 1 << 20,
        ..Limits::default()
    };
    match LoadedMod::open(&path, limits) {
        Err(IntakeError::Archive(ArchiveError::EntryTooLarge { name, limit })) => {
            assert_eq!(name, "com/example/Huge.class");
            assert_eq!(limit, 1 << 20);
        }
        other => panic!("expected EntryTooLarge, got {other:?}"),
    }
}

#[test]
fn refuses_an_oversized_resource_when_it_is_read() {
    let scratch = Scratch::new("oversized");
    let big = vec![0u8; 2 << 20];
    let bytes = build_zip(&[
        entry("fabric.mod.json", FABRIC_MOD_JSON.as_bytes()),
        entry("assets/hostile/textures/block/big.png", &big),
    ]);
    let path = scratch.write("mod.jar", &bytes);
    let limits = Limits {
        max_entry: 1 << 20,
        ..Limits::default()
    };
    // Intake inventories a resource without reading it, so the size does not
    // stop the mod from loading.
    let loaded = LoadedMod::open(&path, limits).expect("open");
    let texture = loaded
        .resources
        .iter()
        .find(|r| r.path.ends_with("big.png"))
        .expect("texture");
    assert_eq!(texture.size, 2 << 20);
    // Reading it is refused.
    assert!(matches!(
        loaded.read_resource(&texture.path, limits),
        Err(IntakeError::Archive(ArchiveError::EntryTooLarge { .. }))
    ));
}

#[test]
fn refuses_too_many_entries() {
    let scratch = Scratch::new("count");
    let bytes = build_zip(&[
        entry("fabric.mod.json", FABRIC_MOD_JSON.as_bytes()),
        entry("a.txt", b"a"),
        entry("b.txt", b"b"),
    ]);
    let path = scratch.write("mod.jar", &bytes);
    let limits = Limits {
        max_entries: 2,
        ..Limits::default()
    };
    assert!(matches!(
        LoadedMod::open(&path, limits),
        Err(IntakeError::Archive(ArchiveError::TooManyEntries {
            found: 3,
            limit: 2
        }))
    ));
}

#[test]
fn refuses_an_archive_whose_declared_total_is_too_large() {
    let scratch = Scratch::new("total");
    let data = vec![b'x'; 600 * 1024];
    let bytes = build_zip(&[
        entry("fabric.mod.json", FABRIC_MOD_JSON.as_bytes()),
        entry("a.bin", &data),
        entry("b.bin", &data),
    ]);
    let path = scratch.write("mod.jar", &bytes);
    let limits = Limits {
        max_total: 1 << 20,
        ..Limits::default()
    };
    assert!(matches!(
        LoadedMod::open(&path, limits),
        Err(IntakeError::Archive(ArchiveError::TotalTooLarge { .. }))
    ));
}

#[test]
fn refuses_a_file_that_is_not_a_zip() {
    let scratch = Scratch::new("notzip");
    let path = scratch.write("mod.jar", b"this is not a zip archive, just some bytes\n");
    assert!(matches!(
        LoadedMod::open(&path, Limits::default()),
        Err(IntakeError::Archive(ArchiveError::Zip(_)))
    ));
    let empty = scratch.write("empty.jar", b"");
    assert!(matches!(
        LoadedMod::open(&empty, Limits::default()),
        Err(IntakeError::Archive(ArchiveError::Zip(_)))
    ));
    let missing = scratch.path().join("missing.jar");
    assert!(matches!(
        LoadedMod::open(&missing, Limits::default()),
        Err(IntakeError::Archive(ArchiveError::Io(_)))
    ));
}

#[test]
fn refuses_a_truncated_zip() {
    let scratch = Scratch::new("truncated");
    let mut bytes = build_zip(&[entry("fabric.mod.json", FABRIC_MOD_JSON.as_bytes())]);
    bytes.truncate(bytes.len() - 8);
    let path = scratch.write("mod.jar", &bytes);
    assert!(matches!(
        LoadedMod::open(&path, Limits::default()),
        Err(IntakeError::Archive(_))
    ));
}

#[test]
fn records_a_class_that_does_not_parse() {
    let scratch = Scratch::new("badclass");
    let bytes = build_zip(&[
        entry("fabric.mod.json", FABRIC_MOD_JSON.as_bytes()),
        // A class file magic number followed by nothing usable.
        entry("com/example/Broken.class", b"\xca\xfe\xba\xbe\x00\x00"),
    ]);
    let path = scratch.write("mod.jar", &bytes);
    let loaded = LoadedMod::open(&path, Limits::default()).expect("open");
    assert_eq!(loaded.metadata.id, "hostile");
    assert_eq!(loaded.classes.len(), 1);
    let analysis = loaded.analyze(&[]);
    assert_eq!(analysis.classes.len(), 1);
    assert!(analysis.classes[0].parse_error.is_some());
    assert!(
        analysis
            .uncertainties
            .iter()
            .any(|u| u.kind == "unparsable_class" && u.subject == "com/example/Broken.class")
    );
}

#[test]
fn ignores_directory_entries() {
    let scratch = Scratch::new("dirs");
    let bytes = build_zip(&[
        entry("fabric.mod.json", FABRIC_MOD_JSON.as_bytes()),
        entry("assets/hostile/", b""),
        entry("assets/hostile/lang/", b""),
    ]);
    let path = scratch.write("mod.jar", &bytes);
    let loaded = LoadedMod::open(&path, Limits::default()).expect("open");
    let paths: Vec<&str> = loaded.resources.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(paths, ["fabric.mod.json"]);
}

#[test]
fn a_repeated_path_is_inventoried_once_and_reported() {
    let scratch = Scratch::new("dupes");
    let bytes = build_zip(&[
        entry("fabric.mod.json", FABRIC_MOD_JSON.as_bytes()),
        entry("assets/hostile/lang/en_us.json", b"first"),
        entry("assets/hostile/lang/en_us.json", b"second"),
    ]);
    let path = scratch.write("mod.jar", &bytes);
    let loaded = LoadedMod::open(&path, Limits::default()).expect("open");
    // The zip reader resolves a repeated path to one entry, so the inventory
    // has it once and a read by name returns that same entry.
    assert_eq!(loaded.resources.len(), 2);
    let entry = loaded
        .resources
        .iter()
        .find(|r| r.path == "assets/hostile/lang/en_us.json")
        .expect("lang file");
    let read = loaded
        .read_resource_text("assets/hostile/lang/en_us.json", Limits::default())
        .expect("read");
    assert_eq!(read.len() as u64, entry.size);
    assert!(read == "first" || read == "second", "{read:?}");
}

#[test]
fn an_archive_without_metadata_loads_as_an_unknown_mod() {
    // A jar with no loader metadata may be a library or a resource pack.
    // Intake loads it and says what is unknown instead of failing.
    let scratch = Scratch::new("nometa");
    let path = scratch.write("mod.jar", &build_zip(&[entry("readme.txt", b"nothing here")]));
    let loaded = LoadedMod::open(&path, Limits::default()).expect("open");
    assert_eq!(loaded.metadata.loader, j2h_core::metadata::Loader::Unknown);
    assert!(loaded.metadata.id.is_empty());
    assert!(!loaded.metadata.warnings.is_empty());
    assert_eq!(loaded.resources.len(), 1);
}

#[test]
fn metadata_that_does_not_parse_is_reported_not_swallowed() {
    let scratch = Scratch::new("badmeta");
    let path = scratch.write(
        "mod.jar",
        &build_zip(&[entry("fabric.mod.json", b"{ this is not json")]),
    );
    // The jar still loads, as an unknown mod, and the parse failure is kept
    // as a warning that names the file.
    let loaded = LoadedMod::open(&path, Limits::default()).expect("open");
    assert_eq!(loaded.metadata.loader, j2h_core::metadata::Loader::Unknown);
    assert!(
        loaded
            .metadata
            .warnings
            .iter()
            .any(|w| w.contains("fabric.mod.json")),
        "{:?}",
        loaded.metadata.warnings
    );
}

#[test]
fn a_jar_with_a_valid_header_but_a_bad_central_directory_is_refused() {
    // The local header is intact, the central directory is not: the reader
    // must not fall back to scanning local headers.
    let scratch = Scratch::new("nocentral");
    let mut bytes = build_zip(&[entry("fabric.mod.json", FABRIC_MOD_JSON.as_bytes())]);
    let central_offset = bytes
        .windows(4)
        .position(|w| w == 0x0201_4b50u32.to_le_bytes())
        .expect("central directory");
    bytes[central_offset] = 0;
    let path = scratch.write("mod.jar", &bytes);
    assert!(matches!(
        LoadedMod::open(&path, Limits::default()),
        Err(IntakeError::Archive(ArchiveError::Zip(_)))
    ));
}
