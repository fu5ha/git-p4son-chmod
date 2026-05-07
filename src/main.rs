use clap::{value_parser, Arg, ArgAction, Command};
use git2::Repository;
use std::collections::HashSet;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Debug)]
struct Options {
    repo_path: PathBuf,
    writable: bool,
    dry_run: bool,
    verbose: bool,
}

#[derive(Default)]
struct Summary {
    tracked: usize,
    changed: usize,
    already_matching: usize,
    missing: usize,
    failed: usize,
}

fn main() -> ExitCode {
    match run() {
        Ok(summary) => {
            println!(
                "tracked: {}, changed: {}, already matching: {}, missing: {}, failed: {}",
                summary.tracked,
                summary.changed,
                summary.already_matching,
                summary.missing,
                summary.failed
            );

            if summary.failed == 0 {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<Summary, String> {
    let options = parse_args();
    let repo = Repository::discover(&options.repo_path)
        .map_err(|err| format!("failed to discover git repository: {err}"))?;
    let workdir = repo
        .workdir()
        .ok_or_else(|| "repository is bare; no working tree to change permissions".to_string())?
        .to_path_buf();

    let index = repo
        .index()
        .map_err(|err| format!("failed to read git index: {err}"))?;

    let mut paths = HashSet::new();
    for entry in index.iter() {
        // Conflict entries can duplicate the same path. Deduplicate so each working-tree
        // file is considered once.
        paths.insert(PathBuf::from(String::from_utf8_lossy(&entry.path).into_owned()));
    }

    let mut summary = Summary {
        tracked: paths.len(),
        ..Summary::default()
    };

    for relative_path in paths {
        let full_path = workdir.join(&relative_path);

        let metadata = match fs::metadata(&full_path) {
            Ok(metadata) => metadata,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                summary.missing += 1;
                if options.verbose {
                    println!("missing: {}", display_relative(&relative_path));
                }
                continue;
            }
            Err(err) => {
                summary.failed += 1;
                eprintln!("failed to stat {}: {err}", display_relative(&relative_path));
                continue;
            }
        };

        if metadata.is_dir() {
            // Git should not normally track directories, but skip defensively.
            continue;
        }

        let mut permissions = metadata.permissions();
        if permissions_are_writable(&permissions) == options.writable {
            summary.already_matching += 1;
            if options.verbose {
                println!(
                    "already {}: {}",
                    target_state_name(options.writable),
                    display_relative(&relative_path)
                );
            }
            continue;
        }

        summary.changed += 1;
        if options.dry_run {
            println!(
                "would make {}: {}",
                target_state_name(options.writable),
                display_relative(&relative_path)
            );
            continue;
        }

        set_writable(&mut permissions, options.writable);
        if let Err(err) = fs::set_permissions(&full_path, permissions) {
            summary.failed += 1;
            summary.changed -= 1;
            eprintln!(
                "failed to make {} {}: {err}",
                target_state_name(options.writable),
                display_relative(&relative_path)
            );
        } else if options.verbose {
            println!(
                "made {}: {}",
                target_state_name(options.writable),
                display_relative(&relative_path)
            );
        }
    }

    Ok(summary)
}

fn parse_args() -> Options {
    let matches = Command::new("git-p4son-chmod")
        .about("Make git-tracked working-tree files writable or readonly")
        .after_help("Mode flags:\n  +w, +write      Make files writable (default)\n  -w, -write      Make files readonly")
        .arg(
            Arg::new("repo")
                .long("repo")
                .value_name("PATH")
                .value_parser(value_parser!(PathBuf))
                .help("Repository or path inside a repository; defaults to current directory"),
        )
        .arg(
            Arg::new("writable")
                .long("writable")
                .action(ArgAction::SetTrue)
                .hide(true),
        )
        .arg(
            Arg::new("readonly")
                .long("readonly")
                .action(ArgAction::SetTrue)
                .conflicts_with("writable")
                .hide(true),
        )
        .arg(
            Arg::new("dry_run")
                .short('n')
                .long("dry-run")
                .action(ArgAction::SetTrue)
                .help("Print files that would be changed without modifying them"),
        )
        .arg(
            Arg::new("verbose")
                .short('v')
                .long("verbose")
                .action(ArgAction::SetTrue)
                .help("Print per-file status"),
        )
        .get_matches_from(normalized_args());

    let repo_path = matches
        .get_one::<PathBuf>("repo")
        .cloned()
        .unwrap_or_else(|| PathBuf::from("."));

    Options {
        repo_path,
        writable: !matches.get_flag("readonly"),
        dry_run: matches.get_flag("dry_run"),
        verbose: matches.get_flag("verbose"),
    }
}

fn normalized_args() -> impl Iterator<Item = OsString> {
    env::args_os().map(|arg| match arg.to_string_lossy().as_ref() {
        "+w" | "+write" => OsString::from("--writable"),
        "-w" | "-write" => OsString::from("--readonly"),
        _ => arg,
    })
}

fn display_relative(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

fn permissions_are_writable(permissions: &fs::Permissions) -> bool {
    !permissions.readonly()
}

fn target_state_name(writable: bool) -> &'static str {
    if writable {
        "writable"
    } else {
        "readonly"
    }
}

#[cfg(windows)]
fn set_writable(permissions: &mut fs::Permissions, writable: bool) {
    permissions.set_readonly(!writable);
}

#[cfg(unix)]
fn set_writable(permissions: &mut fs::Permissions, writable: bool) {
    use std::os::unix::fs::PermissionsExt;

    let mode = permissions.mode();
    if writable {
        permissions.set_mode(mode | 0o200);
    } else {
        permissions.set_mode(mode & !0o222);
    }
}

#[cfg(not(any(windows, unix)))]
fn set_writable(permissions: &mut fs::Permissions, writable: bool) {
    permissions.set_readonly(!writable);
}
