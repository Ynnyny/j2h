//! Argument parsing and the exit code of the `java2horizon` command.

use std::fs;
use std::path::{Path, PathBuf};

use j2h_core::carry::{self, CarryCheck, EventsCheck, PorterOutput};
use j2h_core::ir::JavaHorizonIr;
use serde::Serialize;

use crate::pipeline::{self, Options};
use crate::render;

const USAGE: &str = "\
usage:
  java2horizon inspect <mod.jar> [dependency.jar ...] [--dep <jar>]...
      Print what the analyzer finds in a mod jar.

  java2horizon analyze <mod.jar> [dependency.jar ...] [--dep <jar>]...
                     [--out <dir>] [--cache <dir>] [--resume] [--compact]
      Analyze a mod jar and write report.json, ir.json and analysis.json.
      --out <dir>    where to write; default <jar name>.j2h
      --cache <dir>  keep runs by input fingerprint and reuse them
      --resume       reuse the stages of an earlier run in --out that are
                     still valid for these inputs
      --compact      write the documents on one line

  java2horizon check-carry <ir.json> <porter output dir> [--events <file>]
                          [--out <file>] [--compact]
      Check the porter's result against the IR: every content feature is
      carried, declared, left out with a reason, or reported as missing.
      <ir.json>            the IR that `analyze` wrote
      <porter output dir>  what `horizon-port-pack check <jar> <out>` wrote
      --events <file>      the table `horizon-port-pack events <jar>` printed,
                           to compare the IR's hook hints with the porter's
                           answers
      --out <file>         where to write the result as JSON; default: nowhere
      --compact            write the JSON on one line
      The exit code is 1 when a feature is missing or a hook answer differs.

  java2horizon --help | --version

Dependency jars are the loader APIs the mod compiles against (Fabric API,
NeoForge, ...). They are read only to resolve what the mod's own bytecode
leaves out, such as the type argument of an Event<T>.
";

enum Failure {
    /// The command line is wrong. Exit code 2.
    Usage(String),
    /// The run failed. Exit code 1.
    Failed(String),
}

/// Runs the command line and returns the process exit code.
pub fn main(args: &[String]) -> i32 {
    match run(args) {
        Ok(()) => 0,
        Err(Failure::Usage(message)) => {
            eprintln!("java2horizon: {message}\n\n{USAGE}");
            2
        }
        Err(Failure::Failed(message)) => {
            eprintln!("java2horizon: {message}");
            1
        }
    }
}

fn run(args: &[String]) -> Result<(), Failure> {
    let Some(command) = args.first() else {
        return Err(Failure::Usage("a command is required".to_owned()));
    };
    match command.as_str() {
        "-h" | "--help" | "help" => {
            print!("{USAGE}");
            Ok(())
        }
        "-V" | "--version" => {
            println!("java2horizon {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "inspect" => inspect(&args[1..]),
        "analyze" => analyze(&args[1..]),
        "check-carry" => check_carry(&args[1..]),
        other => Err(Failure::Usage(format!("unknown command {other}"))),
    }
}

#[derive(Default)]
struct Args {
    positional: Vec<PathBuf>,
    deps: Vec<PathBuf>,
    out: Option<PathBuf>,
    cache: Option<PathBuf>,
    events: Option<PathBuf>,
    resume: bool,
    compact: bool,
}

impl Args {
    /// The mod jar and the dependency jars, in that order.
    fn jars(&self) -> Result<(PathBuf, Vec<PathBuf>), Failure> {
        let Some(mod_path) = self.positional.first().cloned() else {
            return Err(Failure::Usage("a mod jar is required".to_owned()));
        };
        let mut deps = self.positional[1..].to_vec();
        deps.extend(self.deps.iter().cloned());
        Ok((mod_path, deps))
    }
}

fn parse(args: &[String], analyze_options: bool, carry_options: bool) -> Result<Args, Failure> {
    let mut parsed = Args::default();
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        // `--name=value` and `--name value` both work.
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value.to_owned())),
            _ => (arg, None),
        };
        let mut value = |name: &str| -> Result<String, Failure> {
            if let Some(value) = inline.clone() {
                return Ok(value);
            }
            index += 1;
            args.get(index)
                .cloned()
                .ok_or_else(|| Failure::Usage(format!("{name} needs a value")))
        };
        match name {
            "--dep" if !carry_options => parsed.deps.push(PathBuf::from(value("--dep")?)),
            "--out" if analyze_options || carry_options => {
                parsed.out = Some(PathBuf::from(value("--out")?))
            }
            "--cache" if analyze_options => parsed.cache = Some(PathBuf::from(value("--cache")?)),
            "--events" if carry_options => {
                parsed.events = Some(PathBuf::from(value("--events")?))
            }
            "--resume" if analyze_options => parsed.resume = true,
            "--compact" if analyze_options || carry_options => parsed.compact = true,
            option if option.starts_with('-') => {
                return Err(Failure::Usage(format!("unknown option {option}")));
            }
            _ => parsed.positional.push(PathBuf::from(arg)),
        }
        index += 1;
    }
    Ok(parsed)
}

fn inspect(args: &[String]) -> Result<(), Failure> {
    let parsed = parse(args, false, false)?;
    let (mod_path, deps) = parsed.jars()?;
    let analyzed =
        pipeline::analyze(&mod_path, &deps).map_err(|e| Failure::Failed(e.to_string()))?;
    print!("{}", render::summary(&analyzed));
    Ok(())
}

/// `<name>.j2h` beside the working directory: `mods/foo.jar` gives `foo.j2h`.
fn default_out(mod_path: &Path) -> PathBuf {
    let stem = mod_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "mod".to_owned());
    PathBuf::from(format!("{stem}.j2h"))
}

fn analyze(args: &[String]) -> Result<(), Failure> {
    let parsed = parse(args, true, false)?;
    let (mod_path, deps) = parsed.jars()?;
    let out_dir = parsed.out.unwrap_or_else(|| default_out(&mod_path));
    let outcome = pipeline::run(&Options {
        mod_path,
        dep_paths: deps,
        out_dir,
        cache_dir: parsed.cache,
        resume: parsed.resume,
        compact: parsed.compact,
    })
    .map_err(|e| Failure::Failed(e.to_string()))?;

    let totals = &outcome.report.totals;
    println!(
        "{}: {} features ({})",
        outcome.analyzed.source.file,
        totals.features,
        totals
            .by_route
            .iter()
            .map(|(route, count)| format!("{route} {count}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!("  analysis: {}", outcome.analysis_status.as_str());
    println!("  ir:       {}", outcome.ir_status.as_str());
    println!(
        "  wrote {}",
        outcome
            .out_dir
            .join(pipeline::REPORT_DOCUMENT)
            .display()
    );
    if let Some(warning) = &outcome.cache_warning {
        eprintln!("java2horizon: the run was not added to the cache: {warning}");
    }
    Ok(())
}

/// The JSON `check-carry --out` writes.
#[derive(Serialize)]
struct CarryDocument {
    document: &'static str,
    version: u32,
    carry: CarryCheck,
    #[serde(skip_serializing_if = "Option::is_none")]
    events: Option<EventsCheck>,
}

fn read_text(path: &Path) -> Result<String, Failure> {
    fs::read_to_string(path).map_err(|e| Failure::Failed(format!("{}: {e}", path.display())))
}

fn check_carry(args: &[String]) -> Result<(), Failure> {
    let parsed = parse(args, false, true)?;
    let [ir_path, porter_dir] = parsed.positional.as_slice() else {
        return Err(Failure::Usage(
            "an IR file and a porter output directory are required".to_owned(),
        ));
    };
    let ir = JavaHorizonIr::from_json(&read_text(ir_path)?)
        .map_err(|e| Failure::Failed(format!("{}: {e}", ir_path.display())))?;
    let porter = PorterOutput::read(porter_dir).map_err(|e| Failure::Failed(e.to_string()))?;
    let carry = carry::check(&ir, &porter);
    let events = match &parsed.events {
        Some(path) => Some(carry::check_events(&ir, &carry::parse_events(&read_text(path)?))),
        None => None,
    };

    print!("{}", render::carry(&carry));
    if let Some(events) = &events {
        print!("{}", render::events(events));
    }
    if let Some(path) = &parsed.out {
        let document = CarryDocument {
            document: "carry-check",
            version: 1,
            carry: carry.clone(),
            events: events.clone(),
        };
        let mut bytes = if parsed.compact {
            serde_json::to_vec(&document)
        } else {
            serde_json::to_vec_pretty(&document)
        }
        .map_err(|e| Failure::Failed(format!("{}: {e}", path.display())))?;
        bytes.push(b'\n');
        fs::write(path, bytes).map_err(|e| Failure::Failed(format!("{}: {e}", path.display())))?;
    }

    let differ = events.as_ref().map_or(0, |e| e.differ);
    if carry.totals.missing > 0 || differ > 0 {
        return Err(Failure::Failed(format!(
            "{} content features are missing from the porter's result and {differ} hook answers differ",
            carry.totals.missing
        )));
    }
    Ok(())
}
