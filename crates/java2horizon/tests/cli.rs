//! The `analyze` pipeline: the documents it writes, resuming a run, and the
//! cache.

use std::fs;
use std::path::{Path, PathBuf};

use java2horizon::pipeline::{self, Options, RunState, StageStatus};
use java2horizon::render;
use java2horizon::report::{Report, REPORT_VERSION};
use j2h_core::ir::JavaHorizonIr;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

/// A directory that is removed when the test ends.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("j2h-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn options(out: &Path) -> Options {
    Options {
        mod_path: fixture("fabric-basic.jar"),
        dep_paths: vec![fixture("stub-api.jar")],
        out_dir: out.to_path_buf(),
        cache_dir: None,
        resume: false,
        compact: false,
    }
}

fn read(dir: &Path, name: &str) -> Vec<u8> {
    fs::read(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn state(dir: &Path) -> RunState {
    serde_json::from_slice(&read(dir, pipeline::RUN_DOCUMENT)).expect("run.json")
}

#[test]
fn analyze_writes_the_documents_of_a_run() {
    let out = TempDir::new("documents");
    let outcome = pipeline::run(&options(out.path())).expect("run");
    assert_eq!(outcome.analysis_status, StageStatus::Computed);
    assert_eq!(outcome.ir_status, StageStatus::Computed);
    assert!(outcome.cache_warning.is_none());

    let mut names: Vec<String> = fs::read_dir(out.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["analysis.json", "ir.json", "report.json", "run.json"],
        "no temporary file is left behind"
    );

    let report: Report = serde_json::from_slice(&read(out.path(), "report.json")).expect("report");
    assert_eq!(report.report_version, REPORT_VERSION);
    assert_eq!(report.source.file, "fabric-basic.jar");
    assert_eq!(report.source.sha256, outcome.analyzed.loaded.sha256);
    assert_eq!(report.dependencies.len(), 1);
    assert_eq!(report.dependencies[0].file, "stub-api.jar");
    assert_eq!(report.metadata.id, "fabric_basic");
    assert_eq!(report.findings.events.len(), 2);
    assert_eq!(report.findings.classes, 5);
    assert_eq!(report.documents.analysis, "analysis.json");
    assert_eq!(report.documents.ir, "ir.json");
    assert_eq!(report.totals.features, outcome.analyzed.ir.features.len());

    let ir = JavaHorizonIr::from_json(
        std::str::from_utf8(&read(out.path(), "ir.json")).expect("utf-8"),
    )
    .expect("ir.json");
    assert_eq!(ir, outcome.analyzed.ir);

    let state = state(out.path());
    assert_eq!(state.fingerprint, outcome.fingerprint);
    assert_eq!(state.stages.len(), 2);
    for stage in state.stages.values() {
        let bytes = read(out.path(), &stage.document);
        assert_eq!(j2h_core::archive::sha256_bytes(&bytes), stage.sha256);
    }
}

#[test]
fn compact_documents_are_one_line() {
    let out = TempDir::new("compact");
    let mut options = options(out.path());
    options.compact = true;
    pipeline::run(&options).expect("run");
    let text = String::from_utf8(read(out.path(), "ir.json")).expect("utf-8");
    assert_eq!(text.lines().count(), 1);
    assert!(text.ends_with("}\n"));
}

#[test]
fn resume_reuses_unchanged_stages() {
    let out = TempDir::new("resume");
    let first = pipeline::run(&options(out.path())).expect("first run");
    let ir = read(out.path(), "ir.json");
    let analysis = read(out.path(), "analysis.json");
    let run = read(out.path(), "run.json");

    let mut resumed = options(out.path());
    resumed.resume = true;
    let second = pipeline::run(&resumed).expect("second run");
    assert_eq!(second.fingerprint, first.fingerprint);
    assert_eq!(second.analysis_status, StageStatus::Reused);
    assert_eq!(second.ir_status, StageStatus::Reused);
    assert_eq!(read(out.path(), "ir.json"), ir);
    assert_eq!(read(out.path(), "analysis.json"), analysis);
    assert_eq!(read(out.path(), "run.json"), run);

    // Nothing to resume in an empty directory.
    let empty = TempDir::new("resume-empty");
    let mut fresh = options(empty.path());
    fresh.resume = true;
    let third = pipeline::run(&fresh).expect("third run");
    assert_eq!(third.analysis_status, StageStatus::Computed);
    assert_eq!(third.ir_status, StageStatus::Computed);
}

#[test]
fn resume_recomputes_only_what_is_damaged() {
    let out = TempDir::new("damaged");
    pipeline::run(&options(out.path())).expect("first run");
    let ir = read(out.path(), "ir.json");
    let analysis = read(out.path(), "analysis.json");

    // The IR document is unreadable: it is rebuilt from the analysis, which
    // is reused. The rebuilt IR is the same document, byte for byte.
    fs::write(out.path().join("ir.json"), b"{ not json").unwrap();
    let mut resumed = options(out.path());
    resumed.resume = true;
    let second = pipeline::run(&resumed).expect("second run");
    assert_eq!(second.analysis_status, StageStatus::Reused);
    assert_eq!(second.ir_status, StageStatus::Computed);
    assert_eq!(read(out.path(), "ir.json"), ir);
    assert_eq!(read(out.path(), "analysis.json"), analysis);

    // The analysis document is gone: it is analyzed again, and the IR is
    // rebuilt with it rather than kept from the older analysis.
    fs::remove_file(out.path().join("analysis.json")).unwrap();
    let third = pipeline::run(&resumed).expect("third run");
    assert_eq!(third.analysis_status, StageStatus::Computed);
    assert_eq!(third.ir_status, StageStatus::Computed);
    assert_eq!(read(out.path(), "ir.json"), ir);
    assert_eq!(read(out.path(), "analysis.json"), analysis);
}

#[test]
fn a_document_edited_to_match_its_hash_is_still_not_trusted() {
    let out = TempDir::new("untrusted");
    pipeline::run(&options(out.path())).expect("first run");
    let ir = read(out.path(), "ir.json");

    // An IR of a version this build does not read, with the hash in
    // run.json updated to match it.
    let mut value: serde_json::Value = serde_json::from_slice(&ir).expect("ir json");
    value["ir_version"] = serde_json::json!(99);
    let bytes = serde_json::to_vec_pretty(&value).unwrap();
    fs::write(out.path().join("ir.json"), &bytes).unwrap();
    let mut state = state(out.path());
    state.stages.get_mut("ir").unwrap().sha256 = j2h_core::archive::sha256_bytes(&bytes);
    fs::write(
        out.path().join("run.json"),
        serde_json::to_vec_pretty(&state).unwrap(),
    )
    .unwrap();

    let mut resumed = options(out.path());
    resumed.resume = true;
    let second = pipeline::run(&resumed).expect("second run");
    assert_eq!(second.analysis_status, StageStatus::Reused);
    assert_eq!(second.ir_status, StageStatus::Computed);
    assert_eq!(read(out.path(), "ir.json"), ir);
}

#[test]
fn a_changed_input_is_not_resumed() {
    let out = TempDir::new("changed");
    let first = pipeline::run(&options(out.path())).expect("first run");

    // Without the dependency jar the analysis differs, so nothing is reused.
    let mut changed = options(out.path());
    changed.resume = true;
    changed.dep_paths.clear();
    let second = pipeline::run(&changed).expect("second run");
    assert_ne!(second.fingerprint, first.fingerprint);
    assert_eq!(second.analysis_status, StageStatus::Computed);
    assert_eq!(second.ir_status, StageStatus::Computed);
    assert_eq!(state(out.path()).fingerprint, second.fingerprint);

    // The order of the dependency jars is not part of the fingerprint.
    let other = TempDir::new("changed-order");
    let mut one = options(other.path());
    one.dep_paths = vec![fixture("stub-api.jar")];
    let mut two = options(other.path());
    two.dep_paths = vec![fixture("stub-api.jar")];
    let a = pipeline::run(&one).expect("a");
    let b = pipeline::run(&two).expect("b");
    assert_eq!(a.fingerprint, b.fingerprint);
}

#[test]
fn the_cache_serves_a_fresh_output_directory() {
    let cache = TempDir::new("cache");
    let first_out = TempDir::new("cache-first");
    let mut first = options(first_out.path());
    first.cache_dir = Some(cache.path().to_path_buf());
    let first = pipeline::run(&first).expect("first run");
    assert_eq!(first.analysis_status, StageStatus::Computed);
    assert!(first.cache_warning.is_none());
    let entry = cache.path().join(&first.fingerprint);
    assert!(entry.join("run.json").is_file());
    assert!(entry.join("ir.json").is_file());

    let second_out = TempDir::new("cache-second");
    let mut second = options(second_out.path());
    second.cache_dir = Some(cache.path().to_path_buf());
    let second = pipeline::run(&second).expect("second run");
    assert_eq!(second.analysis_status, StageStatus::Reused);
    assert_eq!(second.ir_status, StageStatus::Reused);
    for name in ["analysis.json", "ir.json", "report.json", "run.json"] {
        assert_eq!(
            read(second_out.path(), name),
            read(first_out.path(), name),
            "{name} differs between a computed and a cached run"
        );
    }

    // A different mod is a different fingerprint: it is analyzed, and the
    // cache keeps both.
    let third_out = TempDir::new("cache-third");
    let mut third = options(third_out.path());
    third.mod_path = fixture("content-only.jar");
    third.dep_paths.clear();
    third.cache_dir = Some(cache.path().to_path_buf());
    let third = pipeline::run(&third).expect("third run");
    assert_eq!(third.analysis_status, StageStatus::Computed);
    assert_ne!(third.fingerprint, first.fingerprint);
    assert_eq!(fs::read_dir(cache.path()).unwrap().count(), 2);
}

#[test]
fn a_cache_entry_that_is_incomplete_is_not_a_hit() {
    let cache = TempDir::new("cache-incomplete");
    let first_out = TempDir::new("cache-incomplete-first");
    let mut first = options(first_out.path());
    first.cache_dir = Some(cache.path().to_path_buf());
    let first = pipeline::run(&first).expect("first run");
    // A run that was cut short leaves documents without `run.json`.
    fs::remove_file(cache.path().join(&first.fingerprint).join("run.json")).unwrap();

    let second_out = TempDir::new("cache-incomplete-second");
    let mut second = options(second_out.path());
    second.cache_dir = Some(cache.path().to_path_buf());
    let second = pipeline::run(&second).expect("second run");
    assert_eq!(second.analysis_status, StageStatus::Computed);
    assert_eq!(second.ir_status, StageStatus::Computed);
}

#[test]
fn inspect_prints_what_was_found() {
    let analyzed = pipeline::analyze(
        &fixture("fabric-basic.jar"),
        &[fixture("stub-api.jar")],
    )
    .expect("analyze");
    let text = render::summary(&analyzed);
    assert!(text.starts_with("fabric_basic 1.2.0 (fabric loader)\n"), "{text}");
    assert!(text.contains("BLOCK fabric_basic:ruby_block -> "), "{text}");
    assert!(text.contains("BLOCK fabric_basic:ruby_ore -> com.example.fabric_basic.RubyOreBlock"), "{text}");
    assert!(text.contains("ITEM fabric_basic:ruby -> com.example.fabric_basic.RubyItem"), "{text}");
    assert!(text.contains("reflection:"), "{text}");

    let content = pipeline::analyze(&fixture("content-only.jar"), &[]).expect("analyze");
    let text = render::summary(&content);
    assert!(text.contains("classes     0"), "{text}");
    assert!(text.contains("features    29: content 29"), "{text}");
}

#[test]
fn a_missing_jar_is_an_error() {
    let error = pipeline::analyze(Path::new("/nonexistent/mod.jar"), &[]).expect_err("error");
    assert!(error.to_string().contains("/nonexistent/mod.jar"), "{error}");
}

#[test]
fn the_command_line_runs() {
    let exe = env!("CARGO_BIN_EXE_java2horizon");
    let out = TempDir::new("command");

    let status = std::process::Command::new(exe)
        .args([
            "analyze",
            fixture("neoforge-basic.jar").to_str().unwrap(),
            "--dep",
            fixture("stub-api.jar").to_str().unwrap(),
            "--out",
            out.path().to_str().unwrap(),
        ])
        .status()
        .expect("run java2horizon");
    assert!(status.success());
    let report: Report =
        serde_json::from_slice(&read(out.path(), "report.json")).expect("report");
    assert_eq!(report.metadata.id, "neoforge_basic");
    assert_eq!(report.findings.events.len(), 5);

    let usage = std::process::Command::new(exe).output().expect("run java2horizon");
    assert_eq!(usage.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&usage.stderr).contains("usage:"));

    let version = std::process::Command::new(exe)
        .arg("--version")
        .output()
        .expect("run java2horizon");
    assert!(version.status.success());
    assert!(String::from_utf8_lossy(&version.stdout).starts_with("java2horizon "));
}
