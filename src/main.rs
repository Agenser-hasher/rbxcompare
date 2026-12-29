use rbxcompare::{diff, place::Place, report};
use std::io::{self, BufWriter, IsTerminal, Write};
use std::process::ExitCode;

const HELP: &str = "\
Compare two Roblox place or model files (.rbxl or .rbxm).

Usage: rbxcompare [options] <old file> <new file>

Options:
  -s, --summary   Only list what changed, without values or script lines
  -a, --all       Also compare ids that Studio manages itself
      --no-color  Plain text output
  -h, --help      Show this help
  -V, --version   Show the version

Exit code: 0 if nothing changed, 1 if something did, 2 if there was a problem.";

fn main() -> ExitCode {
    match run() {
        Ok(same) => ExitCode::from(if same { 0 } else { 1 }),
        Err(message) => {
            eprintln!("rbxcompare: {message}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<bool, String> {
    let (mut summary, mut all, mut color) = (false, false, supports_color());
    let mut files = Vec::new();
    for argument in std::env::args_os().skip(1) {
        match argument.to_str() {
            Some("-h" | "--help") => {
                println!("{HELP}");
                return Ok(true);
            }
            Some("-V" | "--version") => {
                println!("rbxcompare {}", env!("CARGO_PKG_VERSION"));
                return Ok(true);
            }
            Some("-s" | "--summary") => summary = true,
            Some("-a" | "--all") => all = true,
            Some("--no-color") => color = false,
            Some(other) if other.starts_with('-') => {
                return Err(format!("unknown option {other}. Try --help"))
            }
            _ => files.push(argument),
        }
    }
    let [old, new] = files.as_slice() else {
        return Err("give me two files to compare. Try --help".into());
    };

    let open = |path: &std::ffi::OsString| {
        let name = path.to_string_lossy();
        let bytes = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
        Place::parse(&bytes).map_err(|e| format!("{name}: {e}"))
    };
    let (old, new) = (open(old)?, open(new)?);
    let diff = diff::compare(&old, &new, all);

    let mut report = report::Report {
        old: &old,
        new: &new,
        diff: &diff,
        options: report::Options { color, summary },
        out: BufWriter::new(io::stdout().lock()),
    };
    match report.print().and_then(|_| report.out.flush()) {
        // The reader went away, as with `rbxcompare a b | head`.
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e.to_string()),
        _ => Ok(diff.is_empty()),
    }
}

fn supports_color() -> bool {
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    // Old Windows consoles print color codes as text. Windows Terminal sets WT_SESSION.
    let terminal_ok = !cfg!(windows) || set("WT_SESSION") || set("TERM");
    io::stdout().is_terminal() && !set("NO_COLOR") && terminal_ok
}
