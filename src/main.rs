mod log;

use log::{Kill, Task, Why};
use std::fmt::Write as _;
use std::io::{Read, Write as _};
use std::process::{Command, ExitCode};

const USAGE: &str = "Tells why Linux killed your program.

Usage: whykilled [NAME] [--since TIME] [--file FILE]

  whykilled                    the last 7 days
  whykilled python             only programs with \"python\" in the name
  whykilled --since \"1 hour ago\"
  whykilled --file kernel.log  a saved log, or - for standard input

Exit code: 0 nothing was killed, 1 something was, 2 the log could not be read.
";

fn main() -> ExitCode {
    let (code, out) = match run(std::env::args().skip(1).collect()) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("whykilled: {e}");
            return ExitCode::from(2);
        }
    };
    // A closed pipe, as in "whykilled | head", is not an error
    let _ = std::io::stdout().write_all(out.as_bytes());
    ExitCode::from(code)
}

fn run(args: Vec<String>) -> Result<(u8, String), String> {
    let (mut name, mut since, mut file) = (None, "7 days ago".to_string(), None);
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => return Ok((0, USAGE.to_string())),
            "-V" | "--version" => return Ok((0, format!("whykilled {}\n", env!("CARGO_PKG_VERSION")))),
            "--since" => since = args.next().ok_or("--since needs a time")?,
            "--file" => file = Some(args.next().ok_or("--file needs a file")?),
            _ if a.starts_with('-') => return Err(format!("unknown option {a}. See whykilled --help")),
            _ if name.is_some() => return Err("give one name".to_string()),
            _ => name = Some(a.to_lowercase()),
        }
    }
    let (text, page_kb) = match file {
        Some(f) => (read_file(&f)?, 4),
        None => (system_log(&since)?, page_kb()),
    };
    let mut kills = log::parse(&text, page_kb);
    if let Some(n) = &name {
        kills.retain(|k| k.name.to_lowercase().contains(n));
    }
    if kills.is_empty() {
        let mut out = "Nothing was killed for lack of memory in this log.\n".to_string();
        out += "Exit code 137 or \"Killed\" can also mean that somebody sent SIGKILL: \"kill -9\", \"docker kill\", or \"docker stop\" when a program does not end within 10 seconds.\n";
        return Ok((0, out));
    }
    let blocks: Vec<String> = kills.iter().map(explain).collect();
    Ok((1, blocks.join("\n")))
}

fn read_file(path: &str) -> Result<String, String> {
    let mut data = Vec::new();
    if path == "-" {
        std::io::stdin().read_to_end(&mut data).map_err(|e| e.to_string())?;
    } else {
        data = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    }
    Ok(String::from_utf8_lossy(&data).into_owned())
}

fn page_kb() -> u64 {
    let out = Command::new("getconf").arg("PAGESIZE").output();
    let size = out.ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<u64>().ok());
    size.map_or(4, |b| b / 1024)
}

/// The journal, or the messages of the kernel since the start where there is no journal.
fn system_log(since: &str) -> Result<String, String> {
    let journal = Command::new("journalctl")
        .args(["--no-pager", "-q", "-o", "short-iso", "--since", since])
        .args(["_TRANSPORT=kernel", "+", "_COMM=systemd-oomd", "+", "_COMM=earlyoom"])
        .output();
    let mut reason = String::new();
    match journal {
        Ok(o) if o.status.success() && !o.stdout.is_empty() => return Ok(String::from_utf8_lossy(&o.stdout).into_owned()),
        Ok(o) => reason = String::from_utf8_lossy(&o.stderr).trim().to_string(),
        Err(_) => {}
    }
    if reason.contains("parse timestamp") {
        return Err(format!("--since: {reason}"));
    }
    match Command::new("dmesg").arg("-T").output() {
        Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).into_owned()),
        _ => Err("cannot read the log of the kernel. Try it with sudo. In a container there is no such log: run it on the host".to_string()),
    }
}

fn size(kb: u64) -> String {
    let mb = kb as f64 / 1024.0;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else if mb >= 10.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{mb:.1} MB")
    }
}

enum Group {
    Container(String),
    Pod,
    Service(String),
    Other(String),
}

fn group_kind(path: &str) -> Group {
    let last = path.rsplit('/').next().unwrap_or("");
    if path.contains("kubepods") {
        return Group::Pod;
    }
    // docker-<id>.scope, libpod-<id>.scope, or /docker/<id> without systemd
    let id = last.trim_end_matches(".scope").rsplit('-').next().unwrap_or("");
    if id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Group::Container(id[..12].to_string());
    }
    if last.ends_with(".service") {
        return Group::Service(last.to_string());
    }
    Group::Other(path.to_string())
}

fn explain(k: &Kill) -> String {
    let mut out = String::new();
    let time = if k.time.is_empty() { String::new() } else { format!("{}  ", k.time.replacen('T', " ", if k.time.starts_with(|c: char| c.is_ascii_digit()) { 1 } else { 0 })) };
    let pid = k.pid.map_or(String::new(), |p| format!(" ({p})"));
    let used = k.kb.map_or(String::new(), |kb| format!(". It used {}", size(kb)));
    let _ = writeln!(out, "{time}{}{pid} was killed{used}.", k.name);

    let biggest = k.top.first().filter(|t| t.name != k.name);
    match &k.why {
        Why::System => {
            let _ = writeln!(out, "  Why:   the whole computer had no memory left, and Linux ended one program to survive.");
            top(&mut out, &k.top);
            if let Some(b) = biggest {
                let _ = writeln!(out, "  Look:  {} used the most, so the program that died may not be the one with the problem.", b.name);
            }
            let _ = writeln!(out, "  Helps: a limit for the big one (docker run --memory, MemoryMax= in a service), swap, or more memory.");
        }
        Why::Limit { group, limit_kb } => {
            let limit = limit_kb.map_or("its memory limit".to_string(), |kb| format!("its limit of {}", size(kb)));
            let (what, helps) = match group_kind(group) {
                Group::Container(id) => {
                    (format!("the container {id} reached {limit}"), format!("docker ps -a --filter id={id} shows its name. Raise --memory, or mem_limit in the compose file."))
                }
                Group::Pod => (format!("a container of Kubernetes reached {limit}"), "kubectl describe pod shows \"OOMKilled\". Raise resources.limits.memory.".to_string()),
                Group::Service(name) => (format!("the service {name} reached {limit}"), format!("systemctl edit {name}, and raise MemoryMax=.")),
                Group::Other(path) => (format!("the group {path} reached {limit}"), "a higher limit for this group.".to_string()),
            };
            let _ = writeln!(out, "  Why:   {what}. More memory in the computer does not change that.");
            top(&mut out, &k.top);
            let _ = writeln!(out, "  Helps: {helps}");
            let _ = writeln!(out, "         If it grows again to any limit, the program leaks or needs a setting (Java: -XX:MaxRAMPercentage, Node.js: --max-old-space-size).");
        }
        Why::Part => {
            let _ = writeln!(out, "  Why:   the part of the memory that it may use was full (cpuset or NUMA policy).");
            top(&mut out, &k.top);
        }
        Why::Early { by, text } => {
            let _ = writeln!(out, "  Why:   {by} ended it before the computer stood still: {text}.");
            let _ = writeln!(out, "  Helps: fewer programs at the same time, swap, or more memory.");
        }
    }
    out
}

fn top(out: &mut String, tasks: &[Task]) {
    let list: Vec<String> = tasks.iter().filter(|t| t.kb > 0).take(4).map(|t| format!("{} {}", t.name, size(t.kb))).collect();
    if !list.is_empty() {
        let _ = writeln!(out, "  Used:  {}", list.join(", "));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(args: &[&str]) -> (u8, String) {
        run(args.iter().map(|s| s.to_string()).collect()).unwrap()
    }

    #[test]
    fn container_report() {
        let (code, out) = text(&["--file", "tests/container.log"]);
        assert_eq!(code, 1);
        for part in [
            "2026-12-22 05:12:01+0000  python3 (48213) was killed. It used 49 MB.",
            "the container 3f4e5a6b7c8d reached its limit of 50 MB",
            "python3 49 MB, sh 1.0 MB",
            "id=3f4e5a6b7c8d",
        ] {
            assert!(out.contains(part), "{part}\n{out}");
        }
    }

    #[test]
    fn system_report_names_the_big_one() {
        let (_, out) = text(&["--file", "tests/system.log", "MYSQL"]);
        assert!(out.contains("Web Content used the most"), "{out}");
        assert!(out.contains("Web Content 1.9 GB, mysqld 391 MB"), "{out}");
        assert_eq!(out.matches("was killed").count(), 1);
    }

    #[test]
    fn nothing_found() {
        let (code, out) = text(&["--file", "tests/system.log", "postgres"]);
        assert_eq!(code, 0);
        assert!(out.contains("docker stop"));
    }

    #[test]
    fn groups() {
        assert!(matches!(group_kind("/system.slice/nginx.service"), Group::Service(s) if s == "nginx.service"));
        assert!(matches!(group_kind("/kubepods.slice/kubepods-burstable.slice/x"), Group::Pod));
        assert!(matches!(group_kind(&format!("/docker/{}", "a".repeat(64))), Group::Container(_)));
        assert!(matches!(group_kind(""), Group::Other(_)));
    }

    #[test]
    fn wrong_use() {
        for args in [&["--nope"][..], &["a", "b"], &["--since"], &["--file", "tests/missing.log"]] {
            assert!(run(args.iter().map(|s| s.to_string()).collect()).is_err(), "{args:?}");
        }
    }
}
