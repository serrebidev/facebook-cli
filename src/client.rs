use crate::proto::{self, ERR, EXIT, OUT};
use std::io::Write;
use std::time::{Duration, Instant};

fn connect() -> Result<crate::ipc::ClientStream, String> {
    if let Some(s) = crate::ipc::try_connect()? {
        return Ok(s);
    }
    let t = Instant::now();
    let mut last_spawn: Option<Instant> = None;
    while t.elapsed() < Duration::from_secs(15) {
        // a daemon that is still shutting down holds the lock and makes a new one exit: keep trying
        if last_spawn.is_none_or(|l| l.elapsed() > Duration::from_millis(1200)) {
            let _ = crate::ipc::spawn_daemon();
            last_spawn = Some(Instant::now());
        }
        if let Some(s) = crate::ipc::try_connect()? {
            return Ok(s);
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    Err(format!(
        "cannot start daemon (see {}/daemon.log)",
        crate::proto::state_dir().display()
    ))
}

/// `fb unlock -` (or no argument) takes the PIN from $FB_PIN or stdin, so it never shows in `ps`.
fn with_secret_from_env_or_stdin(mut argv: Vec<String>) -> Vec<String> {
    if argv.first().map(String::as_str) == Some("unlock") && argv.get(1).is_none_or(|a| a == "-") {
        let pin = std::env::var("FB_PIN").unwrap_or_else(|_| {
            let mut l = String::new();
            let _ = std::io::stdin().read_line(&mut l);
            l
        });
        argv.truncate(1);
        argv.push(pin.trim().to_string());
    }
    argv
}

pub fn run(argv: Vec<String>) -> i32 {
    let argv = with_secret_from_env_or_stdin(argv);
    if matches!(
        argv.first().map(String::as_str),
        Some("--version" | "-V" | "version")
    ) {
        println!("fb {}", env!("CARGO_PKG_VERSION"));
        return 0;
    }
    if matches!(
        argv.first().map(String::as_str),
        None | Some("help" | "-h" | "--help")
    ) {
        println!("{}", crate::help::HELP);
        return 0;
    }
    let mut s = match connect() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    let cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let token = crate::ipc::client_token();
    let no_auto_import = std::env::var("FB_NO_AUTO_IMPORT").as_deref() == Ok("1");
    let req = if argv.first().map(String::as_str) == Some("batch") {
        let mut lines: Vec<String> = argv[1..].to_vec();
        if lines.is_empty() || lines.iter().any(|l| l == "-") {
            lines.retain(|l| l != "-");
            let mut input = String::new();
            let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut input);
            lines.extend(
                input
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && !l.starts_with('#'))
                    .map(String::from),
            );
        }
        serde_json::json!({"batch": lines, "cwd": cwd, "token": token, "no_auto_import": no_auto_import})
    } else {
        serde_json::json!({"argv": argv, "cwd": cwd, "token": token, "no_auto_import": no_auto_import})
    };
    let req = req.to_string() + "\n";
    if s.write_all(req.as_bytes()).is_err() {
        eprintln!("daemon write failed");
        return 2;
    }
    // Read deadline matched to the daemon's own per-command limit (plus
    // slack for the answer to arrive): the daemon enforces that limit on
    // the work it runs, but a daemon wedged outside it — a dead socket, a
    // stuck eval — would otherwise leave this loop waiting forever. A
    // batch runs its lines back to back, each under its own limit, so for
    // a batch the deadline is on silence between frames instead of on the
    // whole answer.
    let batch = argv.first().map(String::as_str) == Some("batch");
    let window = Duration::from_secs(crate::cmd::command_limit(&argv) + 60);
    let mut deadline = Instant::now() + window;
    let stdout = std::io::stdout();
    let mut stdout = stdout.lock();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() || s.set_read_timeout(Some(remaining)).is_err() {
            eprintln!("daemon did not answer within {}s", window.as_secs());
            return 2;
        }
        match proto::read_frame(&mut s) {
            Ok((OUT, d)) => {
                if batch {
                    deadline = Instant::now() + window;
                }
                if stdout.write_all(&d).is_err() {
                    return 0;
                }
                let _ = stdout.flush();
            }
            Ok((ERR, d)) => {
                if batch {
                    deadline = Instant::now() + window;
                }
                let _ = std::io::stderr().write_all(&d);
            }
            Ok((EXIT, d)) => return d.first().copied().unwrap_or(0) as i32,
            Ok(_) => {}
            Err(e) => {
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) {
                    eprintln!("daemon did not answer within {}s", window.as_secs());
                } else {
                    eprintln!("daemon connection lost");
                }
                return 2;
            }
        }
    }
}
