//! The stages of an analysis run, and how a run is resumed or served from a
//! cache.
//!
//! A run has two stages that cost time: the bytecode analysis and the
//! building of the IR. Both are pure functions of the mod jar, the
//! dependency jars and the version of this tool, so their results are keyed
//! by a fingerprint of exactly those. `run.json` records the fingerprint and
//! the hash of each document written; a later run with the same fingerprint
//! reuses a stage whose document is still intact, and a cache directory
//! holds whole runs by fingerprint.
//!
//! Nothing in the cache or in an output directory is trusted: every
//! document is checked against the hash recorded for it, and the IR is read
//! through `JavaHorizonIr::from_json`, which refuses a version this build
//! does not know.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use j2h_core::analysis::{Analysis, Input};
use j2h_core::archive::{self, Limits};
use j2h_core::features;
use j2h_core::intake::{self, LoadedMod};
use j2h_core::ir::{Generator, JavaHorizonIr, IR_VERSION};
use serde::{Deserialize, Serialize};

use crate::report::{self, Report, SourceFile, REPORT_VERSION};

pub const ANALYSIS_DOCUMENT: &str = "analysis.json";
pub const IR_DOCUMENT: &str = "ir.json";
pub const REPORT_DOCUMENT: &str = "report.json";
pub const RUN_DOCUMENT: &str = "run.json";

const STAGE_ANALYSIS: &str = "analysis";
const STAGE_IR: &str = "ir";

/// What a run recorded about one stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageState {
    pub document: String,
    pub sha256: String,
}

/// `run.json`: enough to tell whether a later run can reuse what is on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunState {
    pub fingerprint: String,
    pub generator: Generator,
    pub stages: BTreeMap<String, StageState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageStatus {
    Computed,
    Reused,
}

impl StageStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Computed => "computed",
            Self::Reused => "reused",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub mod_path: PathBuf,
    pub dep_paths: Vec<PathBuf>,
    pub out_dir: PathBuf,
    /// Where whole runs are kept by fingerprint. Off when `None`.
    pub cache_dir: Option<PathBuf>,
    /// Reuse the stages of an earlier run in `out_dir` whose inputs are
    /// unchanged.
    pub resume: bool,
    /// Write documents on one line instead of indented.
    pub compact: bool,
}

/// The result of analyzing a mod, before anything is written.
#[derive(Debug)]
pub struct Analyzed {
    pub loaded: LoadedMod,
    pub source: SourceFile,
    pub dependencies: Vec<SourceFile>,
    pub analysis: Analysis,
    pub ir: JavaHorizonIr,
}

#[derive(Debug)]
pub struct Outcome {
    pub analyzed: Analyzed,
    pub report: Report,
    pub fingerprint: String,
    pub out_dir: PathBuf,
    pub analysis_status: StageStatus,
    pub ir_status: StageStatus,
    /// Why the cache could not be written, when it could not. The run's own
    /// documents were written all the same.
    pub cache_warning: Option<String>,
}

#[derive(Debug)]
pub enum PipelineError {
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    Intake {
        path: PathBuf,
        message: String,
    },
    Json {
        path: PathBuf,
        message: String,
    },
}

impl fmt::Display for PipelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Intake { path, message } => write!(f, "{}: {message}", path.display()),
            Self::Json { path, message } => write!(f, "{}: {message}", path.display()),
        }
    }
}

impl std::error::Error for PipelineError {}

fn io_error(path: &Path) -> impl FnOnce(std::io::Error) -> PipelineError + '_ {
    move |source| PipelineError::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn intake_error(path: &Path) -> impl FnOnce(j2h_core::intake::IntakeError) -> PipelineError + '_ {
    move |e| PipelineError::Intake {
        path: path.to_path_buf(),
        message: e.to_string(),
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn file_size(path: &Path) -> Result<u64, PipelineError> {
    fs::metadata(path)
        .map(|m| m.len())
        .map_err(io_error(path))
}

fn source_file(path: &Path) -> Result<SourceFile, PipelineError> {
    Ok(SourceFile {
        file: file_name(path),
        sha256: archive::sha256_file(path).map_err(|e| PipelineError::Intake {
            path: path.to_path_buf(),
            message: e.to_string(),
        })?,
        size: file_size(path)?,
    })
}

fn read_dependencies(
    dep_paths: &[PathBuf],
    limits: Limits,
) -> Result<(Vec<intake::ClassEntry>, Vec<SourceFile>), PipelineError> {
    let mut classes = Vec::new();
    let mut files = Vec::new();
    for path in dep_paths {
        classes.extend(intake::read_classes(path, limits).map_err(intake_error(path))?);
        files.push(source_file(path)?);
    }
    // The order of the command line does not change a result.
    files.sort_by(|a, b| a.file.cmp(&b.file));
    Ok((classes, files))
}

/// The key of a run: everything its two stages depend on.
pub fn fingerprint(source: &SourceFile, dependencies: &[SourceFile]) -> String {
    let mut text = format!(
        "java2horizon {}\nir {IR_VERSION}\nreport {REPORT_VERSION}\nmod {}\n",
        env!("CARGO_PKG_VERSION"),
        source.sha256
    );
    let mut hashes: Vec<&str> = dependencies.iter().map(|d| d.sha256.as_str()).collect();
    hashes.sort_unstable();
    for hash in hashes {
        text.push_str(&format!("dep {hash}\n"));
    }
    archive::sha256_bytes(text.as_bytes())
}

/// Opens the mod and its dependencies and runs both stages.
pub fn analyze(mod_path: &Path, dep_paths: &[PathBuf]) -> Result<Analyzed, PipelineError> {
    let limits = Limits::default();
    let loaded = LoadedMod::open(mod_path, limits).map_err(intake_error(mod_path))?;
    let (dep_classes, dependencies) = read_dependencies(dep_paths, limits)?;
    let inputs: Vec<Input<'_>> = dep_classes
        .iter()
        .map(|c| Input {
            name: &c.path,
            bytes: &c.bytes,
        })
        .collect();
    let analysis = loaded.analyze(&inputs);
    let ir = features::build(&loaded, &analysis, report::generator(), limits);
    let source = SourceFile {
        file: file_name(mod_path),
        sha256: loaded.sha256.clone(),
        size: file_size(mod_path)?,
    };
    Ok(Analyzed {
        loaded,
        source,
        dependencies,
        analysis,
        ir,
    })
}

fn encode<T: Serialize>(value: &T, compact: bool, path: &Path) -> Result<Vec<u8>, PipelineError> {
    let mut bytes = if compact {
        serde_json::to_vec(value)
    } else {
        serde_json::to_vec_pretty(value)
    }
    .map_err(|e| PipelineError::Json {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// Writes a document through a temporary file, so a reader never sees half
/// of one.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), PipelineError> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!("{name}.tmp"));
    fs::write(&tmp, bytes).map_err(io_error(path))?;
    fs::rename(&tmp, path).map_err(io_error(path))
}

fn read_state(dir: &Path, fingerprint: &str) -> Option<RunState> {
    let bytes = fs::read(dir.join(RUN_DOCUMENT)).ok()?;
    let state: RunState = serde_json::from_slice(&bytes).ok()?;
    (state.fingerprint == fingerprint).then_some(state)
}

fn stage_bytes(dir: &Path, state: &RunState, stage: &str) -> Option<Vec<u8>> {
    let recorded = state.stages.get(stage)?;
    let bytes = fs::read(dir.join(&recorded.document)).ok()?;
    (archive::sha256_bytes(&bytes) == recorded.sha256).then_some(bytes)
}

fn load_analysis(dir: &Path, state: &RunState) -> Option<Analysis> {
    let mut analysis: Analysis = serde_json::from_slice(&stage_bytes(dir, state, STAGE_ANALYSIS)?).ok()?;
    analysis.reindex();
    Some(analysis)
}

fn load_ir(dir: &Path, state: &RunState) -> Option<JavaHorizonIr> {
    let bytes = stage_bytes(dir, state, STAGE_IR)?;
    JavaHorizonIr::from_json(std::str::from_utf8(&bytes).ok()?).ok()
}

/// Runs both stages and writes the documents of the run.
///
/// With `resume`, a stage whose document in `out_dir` still matches what
/// `run.json` recorded for the same fingerprint is not run again. With a
/// cache directory, a whole run with the same fingerprint is taken from it
/// when there is one, and the run is added to it when there is not.
pub fn run(options: &Options) -> Result<Outcome, PipelineError> {
    let limits = Limits::default();
    let loaded = LoadedMod::open(&options.mod_path, limits).map_err(intake_error(&options.mod_path))?;
    let (dep_classes, dependencies) = read_dependencies(&options.dep_paths, limits)?;
    let source = SourceFile {
        file: file_name(&options.mod_path),
        sha256: loaded.sha256.clone(),
        size: file_size(&options.mod_path)?,
    };
    let fingerprint = fingerprint(&source, &dependencies);

    let out_state = if options.resume {
        read_state(&options.out_dir, &fingerprint)
    } else {
        None
    };
    let cache_entry = options
        .cache_dir
        .as_ref()
        .map(|dir| dir.join(&fingerprint));
    let cached = cache_entry.as_deref().and_then(|dir| {
        let state = read_state(dir, &fingerprint)?;
        Some((load_analysis(dir, &state)?, load_ir(dir, &state)?))
    });

    let (mut analysis, mut ir) = match cached {
        Some((analysis, ir)) => (Some(analysis), Some(ir)),
        None => (
            out_state
                .as_ref()
                .and_then(|state| load_analysis(&options.out_dir, state)),
            out_state
                .as_ref()
                .and_then(|state| load_ir(&options.out_dir, state)),
        ),
    };
    let analysis_status = if analysis.is_some() {
        StageStatus::Reused
    } else {
        StageStatus::Computed
    };
    if analysis.is_none() {
        let inputs: Vec<Input<'_>> = dep_classes
            .iter()
            .map(|c| Input {
                name: &c.path,
                bytes: &c.bytes,
            })
            .collect();
        analysis = Some(loaded.analyze(&inputs));
        // A new analysis makes an IR built from another one stale.
        ir = None;
    }
    let ir_status = if ir.is_some() {
        StageStatus::Reused
    } else {
        StageStatus::Computed
    };
    let analysis = analysis.expect("analysis is set");
    let ir = ir.unwrap_or_else(|| {
        features::build(&loaded, &analysis, report::generator(), limits)
    });

    fs::create_dir_all(&options.out_dir).map_err(io_error(&options.out_dir))?;
    let analysis_path = options.out_dir.join(ANALYSIS_DOCUMENT);
    let ir_path = options.out_dir.join(IR_DOCUMENT);
    let report_path = options.out_dir.join(REPORT_DOCUMENT);
    let run_path = options.out_dir.join(RUN_DOCUMENT);

    let analysis_bytes = encode(&analysis, options.compact, &analysis_path)?;
    write_atomic(&analysis_path, &analysis_bytes)?;
    let ir_bytes = encode(&ir, options.compact, &ir_path)?;
    write_atomic(&ir_path, &ir_bytes)?;
    let report = Report::build(
        &loaded,
        source.clone(),
        dependencies.clone(),
        &analysis,
        &ir,
        report::Documents {
            analysis: ANALYSIS_DOCUMENT.to_owned(),
            ir: IR_DOCUMENT.to_owned(),
        },
    );
    let report_bytes = encode(&report, options.compact, &report_path)?;
    write_atomic(&report_path, &report_bytes)?;
    let state = RunState {
        fingerprint: fingerprint.clone(),
        generator: report::generator(),
        stages: BTreeMap::from([
            (
                STAGE_ANALYSIS.to_owned(),
                StageState {
                    document: ANALYSIS_DOCUMENT.to_owned(),
                    sha256: archive::sha256_bytes(&analysis_bytes),
                },
            ),
            (
                STAGE_IR.to_owned(),
                StageState {
                    document: IR_DOCUMENT.to_owned(),
                    sha256: archive::sha256_bytes(&ir_bytes),
                },
            ),
        ]),
    };
    let state_bytes = encode(&state, options.compact, &run_path)?;
    write_atomic(&run_path, &state_bytes)?;

    let cache_warning = cache_entry.and_then(|dir| {
        store(&dir, &analysis_bytes, &ir_bytes, &report_bytes, &state_bytes)
            .err()
            .map(|e| e.to_string())
    });

    Ok(Outcome {
        analyzed: Analyzed {
            loaded,
            source,
            dependencies,
            analysis,
            ir,
        },
        report,
        fingerprint,
        out_dir: options.out_dir.clone(),
        analysis_status,
        ir_status,
        cache_warning,
    })
}

/// Adds a run to the cache. `run.json` goes last: an entry without it is
/// not a hit.
fn store(
    dir: &Path,
    analysis: &[u8],
    ir: &[u8],
    report: &[u8],
    state: &[u8],
) -> Result<(), PipelineError> {
    fs::create_dir_all(dir).map_err(io_error(dir))?;
    write_atomic(&dir.join(ANALYSIS_DOCUMENT), analysis)?;
    write_atomic(&dir.join(IR_DOCUMENT), ir)?;
    write_atomic(&dir.join(REPORT_DOCUMENT), report)?;
    write_atomic(&dir.join(RUN_DOCUMENT), state)
}
