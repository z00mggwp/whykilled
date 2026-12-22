//! Reads what the kernel, systemd-oomd and earlyoom write when they end a program.

#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub name: String,
    pub kb: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Why {
    /// The whole computer had no memory left
    System,
    /// A group of programs reached its own limit: a container or a service
    Limit { group: String, limit_kb: Option<u64> },
    /// The program was only allowed to use some memory nodes or cores
    Part,
    /// systemd-oomd or earlyoom acted before the kernel had to
    Early { by: &'static str, text: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Kill {
    pub time: String,
    pub name: String,
    pub pid: Option<u32>,
    pub kb: Option<u64>,
    pub why: Why,
    /// The programs that used the most, grouped by name
    pub top: Vec<Task>,
}

#[derive(Default)]
struct Report {
    limit_kb: Option<u64>,
    group: Option<String>,
    part: bool,
    tasks: Vec<Task>,
    rss_column: Option<usize>,
}

pub fn parse(text: &str, page_kb: u64) -> Vec<Kill> {
    let mut kills: Vec<Kill> = Vec::new();
    let mut report = Report::default();
    for line in text.lines() {
        let (time, message) = split_time(line);
        if message.contains(" invoked oom-killer:") {
            report = Report::default();
        } else if let Some(rest) = after(message, "memory: usage ") {
            // "memory+swap: usage" is another line, and its limit is mostly not set
            if !message.contains("memory+swap") && !message.contains("kmem") {
                report.limit_kb = after(rest, "limit ").and_then(number);
            }
        } else if message.contains("pid  ]") && message.contains("total_vm") {
            // The columns differ between kernel versions, so count them
            let header = message.split_once(']').map_or("", |x| x.1);
            report.rss_column = header.split_whitespace().position(|c| c == "rss");
            report.tasks.clear();
        } else if let Some(rest) = after(message, "oom-kill:constraint=") {
            report.part = rest.starts_with("CONSTRAINT_CPUSET") || rest.starts_with("CONSTRAINT_MEMORY_POLICY");
            if rest.starts_with("CONSTRAINT_MEMCG") {
                let group = after(rest, "oom_memcg=").unwrap_or("");
                report.group = Some(group.split(',').next().unwrap_or("").to_string());
            }
        } else if let Some(at) = message.find("Killed process ") {
            let (pid, name, rest) = process(&message[at + 15..]);
            let used: Vec<u64> = ["anon-rss:", "file-rss:", "shmem-rss:"].iter().filter_map(|k| after(rest, k).and_then(number)).collect();
            let in_group = message.contains("Memory cgroup out of memory");
            let r = std::mem::take(&mut report);
            let why = if in_group || r.group.is_some() {
                Why::Limit { group: r.group.unwrap_or_default(), limit_kb: r.limit_kb }
            } else if r.part {
                Why::Part
            } else {
                Why::System
            };
            kills.push(Kill { time: time.to_string(), name, pid, kb: if used.is_empty() { None } else { Some(used.iter().sum()) }, why, top: group_by_name(r.tasks, page_kb) });
        } else if let Some(task) = report.rss_column.and_then(|c| task_row(message, c)) {
            report.tasks.push(task);
        } else if line.contains("systemd-oomd") && message.contains("Killed /") && message.contains(" due to ") {
            let rest = after(message, "Killed ").unwrap_or("");
            let (group, reason) = rest.split_once(" due to ").unwrap_or((rest, ""));
            kills.push(Kill {
                time: time.to_string(),
                name: group.rsplit('/').next().unwrap_or(group).to_string(),
                pid: None,
                kb: None,
                why: Why::Early { by: "systemd-oomd", text: reason.trim_end_matches('.').to_string() },
                top: Vec::new(),
            });
        } else if line.contains("earlyoom") && message.contains("sending SIG") && message.contains(" to process ") {
            let rest = after(message, " to process ").unwrap_or("");
            let name = rest.split('"').nth(1).unwrap_or("?").to_string();
            let kb = after(rest, "VmRSS ").and_then(number).map(|mib| mib * 1024);
            kills.push(Kill {
                time: time.to_string(),
                name,
                pid: number(rest).map(|n| n as u32),
                kb,
                why: Why::Early { by: "earlyoom", text: "little memory left".to_string() },
                top: Vec::new(),
            });
        }
    }
    kills
}

fn after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.find(key).map(|i| &text[i + key.len()..])
}

fn number(text: &str) -> Option<u64> {
    let digits: String = text.trim_start().chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// "1234 (my (odd) name) total-vm:..." or, in old kernels, "1234, UID 0, (name) total-vm:..."
fn process(text: &str) -> (Option<u32>, String, &str) {
    let pid = number(text).map(|n| n as u32);
    let end = text.find(" total-vm:").unwrap_or(text.len());
    let (head, rest) = text.split_at(end);
    let name = match (head.find('('), head.rfind(')')) {
        (Some(a), Some(b)) if a < b => head[a + 1..b].to_string(),
        _ => "?".to_string(),
    };
    (pid, name, rest)
}

/// A row of the task list: "[   1234]     0  1234    12345    12000 ... name"
fn task_row(message: &str, rss_column: usize) -> Option<Task> {
    let rest = message.trim_start().strip_prefix('[')?;
    let (pid, rest) = rest.split_once(']')?;
    pid.trim().parse::<u32>().ok()?;
    let columns: Vec<&str> = rest.split_whitespace().collect();
    let pages = columns.get(rss_column)?.parse().ok()?;
    // Everything after the numbers is the name, which can have spaces
    let first = columns.iter().position(|c| c.parse::<i64>().is_err())?;
    Some(Task { name: columns[first..].join(" "), kb: pages })
}

fn group_by_name(tasks: Vec<Task>, page_kb: u64) -> Vec<Task> {
    let mut groups: Vec<Task> = Vec::new();
    for t in tasks {
        let kb = t.kb * page_kb;
        match groups.iter_mut().find(|g| g.name == t.name) {
            Some(g) => g.kb += kb,
            None => groups.push(Task { name: t.name, kb }),
        }
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.kb));
    groups
}

/// Takes the time off the line. Knows journalctl, dmesg and dmesg -T.
fn split_time(line: &str) -> (&str, &str) {
    let trimmed = line.trim_start();
    if let Some(rest) = trimmed.strip_prefix('[') {
        // "[  123.456] text" or "[Tue Dec 22 05:12:01 2026] text", but not "[   1234]     0 ..."
        if let Some((stamp, message)) = rest.split_once(']') {
            if stamp.contains(':') || stamp.contains('.') {
                return (stamp.trim(), message.strip_prefix(' ').unwrap_or(message));
            }
        }
        return ("", trimmed);
    }
    // "2026-12-22T05:12:01+0000 host kernel: text" or "Dec 22 05:12:01 host kernel: text"
    for key in [" kernel: ", "]: "] {
        if let Some(i) = line.find(key) {
            let head = &line[..i];
            let words: Vec<&str> = head.split_whitespace().collect();
            let end = if words.first().is_some_and(|w| w.contains('T')) { 1 } else { 3 };
            let mut at = 0;
            for word in words.iter().take(end) {
                at = head[at..].find(word).map_or(at, |x| at + x + word.len());
            }
            return (&head[..at], &line[i + key.len()..]);
        }
    }
    ("", line)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTAINER: &str = include_str!("../tests/container.log");
    const SYSTEM: &str = include_str!("../tests/system.log");

    #[test]
    fn container() {
        let kills = parse(CONTAINER, 4);
        assert_eq!(kills.len(), 1);
        let k = &kills[0];
        assert_eq!((k.name.as_str(), k.pid, k.kb), ("python3", Some(48213), Some(50112)));
        assert_eq!(k.time, "2026-12-22T05:12:01+0000");
        let Why::Limit { group, limit_kb } = &k.why else { panic!("{:?}", k.why) };
        assert_eq!(*limit_kb, Some(51200));
        assert!(group.starts_with("/system.slice/docker-3f4e"));
        assert_eq!(k.top, [Task { name: "python3".into(), kb: 50112 }, Task { name: "sh".into(), kb: 1024 }]);
    }

    #[test]
    fn whole_computer_with_dmesg_and_an_older_kernel() {
        let kills = parse(SYSTEM, 4);
        assert_eq!(kills.len(), 2);
        assert_eq!(kills[0].why, Why::System);
        assert_eq!((kills[0].name.as_str(), kills[0].time.as_str()), ("mysqld", "Tue Dec 22 03:00:09 2026"));
        // Two rows of the same program count together, and a name can have spaces
        assert_eq!(kills[0].top[0], Task { name: "Web Content".into(), kb: 4 * (300_000 + 200_000) });
        assert_eq!(kills[0].top[1].name, "mysqld");
        // The second kill has no task list, and must not get the one of the first
        assert_eq!((kills[1].name.as_str(), kills[1].top.len()), ("odd) (name", 0));
    }

    #[test]
    fn helpers_that_act_early() {
        let text = "2026-12-22T05:00:00+0000 pc systemd-oomd[812]: Killed /user.slice/user-1000.slice/app-firefox.scope due to memory pressure for /user.slice being 62.1% > 50.00% for > 20s with reclaim activity\n\
            Dec 22 05:01:00 pc earlyoom[700]: sending SIGTERM to process 4321 uid 1000 \"chrome\": badness 903, VmRSS 2048 MiB\n";
        let kills = parse(text, 4);
        assert_eq!(kills.len(), 2);
        assert_eq!(kills[0].name, "app-firefox.scope");
        assert!(matches!(&kills[0].why, Why::Early { by: "systemd-oomd", text } if text.contains("62.1%")));
        assert_eq!((kills[1].name.as_str(), kills[1].pid, kills[1].kb), ("chrome", Some(4321), Some(2_097_152)));
        assert_eq!(kills[1].time, "Dec 22 05:01:00");
    }

    #[test]
    fn nothing_and_noise() {
        assert!(parse("", 4).is_empty());
        assert!(parse("[    0.000000] Linux version 6.12\n[1] x\n]: \n[", 4).is_empty());
        let old = "Dec  2 05:12:01 host kernel: Killed process 77, UID 0, (java) total-vm:9kB, anon-rss:8kB, file-rss:1kB\n";
        let k = &parse(old, 4)[0];
        assert_eq!((k.name.as_str(), k.kb, k.time.as_str()), ("java", Some(9), "Dec  2 05:12:01"));
    }
}
