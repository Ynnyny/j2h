//! Argument parsing and the exit code of the `java2horizon` command.

use std::path::{Path, PathBuf};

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
        other => Err(Failure::Usage(format!("unknown command {other}"))),
    }
}

#[derive(Default)]
struct Args {
    positional: Vec<PathBuf>,
    deps: Vec<PathBuf>,
    out: Option<PathBuf>,
    cache: Option<PathBuf>,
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

fn parse(args: &[String], analyze_options: bool) -> Result<Args, Failure> {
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
            "--dep" => parsed.deps.push(PathBuf::from(value("--dep")?)),
            "--out" if analyze_options => parsed.out = Some(PathBuf::from(value("--out")?)),
            "--cache" if analyze_options => parsed.cache = Some(PathBuf::from(value("--cache")?)),
            "--resume" if analyze_options => parsed.resume = true,
            "--compact" if analyze_options => parsed.compact = true,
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
    let parsed = parse(args, false)?;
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
    let parsed = parse(args, true)?;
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
