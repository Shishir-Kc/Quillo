//! Optional AI wording for reminders.
//!
//! Quillo never needs a model: without one, reminders use plain text. When a
//! model is around, it writes the reminder in a friendlier, shorter way, and
//! sums up a batch ("3 things from the standup are due").
//!
//! Where the model comes from, in order:
//!
//! 1. **Ollama on this machine** (`http://127.0.0.1:11434` unless
//!    `OLLAMA_HOST` says otherwise). Nothing leaves the computer.
//! 2. **OpenCode** (the `opencode` command). Quillo runs
//!    `opencode run --agent plan "<prompt>"`, so the reply comes from whichever
//!    provider and model you set up in OpenCode, and Quillo never sees an API
//!    key. The `plan` agent is OpenCode's read-only one, and it runs in an
//!    empty folder, so it has nothing to change.
//! 3. **None**: plain reminders.
//!
//! Settings (environment variables, all optional):
//!
//! - `QUILLO_AI`: `auto` (default), `ollama`, `opencode` or `off`
//! - `QUILLO_OLLAMA_MODEL`: which Ollama model (default: the first installed)
//! - `QUILLO_OPENCODE_MODEL`: passed to `opencode run --model`, like
//!   `anthropic/claude-sonnet-4-5`
//! - `QUILLO_OPENCODE_BIN`: path to `opencode` if it isn't on `PATH`

use quillo_core::{Reminder, ReminderKind, due::format_due};
use serde::Deserialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Which source to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Ollama if it runs, else OpenCode if installed, else none.
    Auto,
    Ollama,
    OpenCode,
    Off,
}

impl Mode {
    pub fn parse(s: &str) -> Mode {
        match s.trim().to_lowercase().as_str() {
            "ollama" | "local" => Mode::Ollama,
            "opencode" => Mode::OpenCode,
            "off" | "none" | "0" | "false" => Mode::Off,
            _ => Mode::Auto,
        }
    }
}

/// Where to look for models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiConfig {
    pub mode: Mode,
    /// Like `http://127.0.0.1:11434`.
    pub ollama_host: String,
    pub ollama_model: Option<String>,
    /// The `opencode` program, if found.
    pub opencode_bin: Option<PathBuf>,
    pub opencode_model: Option<String>,
}

impl AiConfig {
    /// Read the settings from the environment (see the module docs).
    pub fn from_env() -> Self {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        AiConfig {
            mode: var("QUILLO_AI").map_or(Mode::Auto, |v| Mode::parse(&v)),
            ollama_host: ollama_host(var("OLLAMA_HOST")),
            ollama_model: var("QUILLO_OLLAMA_MODEL"),
            opencode_bin: var("QUILLO_OPENCODE_BIN")
                .map(PathBuf::from)
                .or_else(|| find_on_path("opencode")),
            opencode_model: var("QUILLO_OPENCODE_MODEL"),
        }
    }
}

/// `OLLAMA_HOST` may be `0.0.0.0:11434`, `localhost`, or a full URL.
fn ollama_host(var: Option<String>) -> String {
    let Some(v) = var else {
        return "http://127.0.0.1:11434".into();
    };
    let v = v.trim().trim_end_matches('/');
    let v = v.replace("0.0.0.0", "127.0.0.1");
    let with_scheme = if v.starts_with("http://") || v.starts_with("https://") {
        v
    } else {
        format!("http://{v}")
    };
    // add the default port when none is given
    let after_scheme = with_scheme.split_once("://").map_or("", |(_, r)| r);
    if after_scheme.contains(':') {
        with_scheme
    } else {
        format!("{with_scheme}:11434")
    }
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let exe = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    std::env::split_paths(&path)
        .map(|dir| dir.join(&exe))
        .find(|p| p.is_file())
}

/// A model Quillo can ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Backend {
    Ollama { host: String, model: String },
    OpenCode { bin: PathBuf, model: Option<String> },
    None,
}

impl Backend {
    /// For the settings menu, like "Ollama (llama3.2)".
    pub fn label(&self) -> String {
        match self {
            Backend::Ollama { model, .. } => format!("Ollama ({model})"),
            Backend::OpenCode { model: Some(m), .. } => format!("OpenCode ({m})"),
            Backend::OpenCode { model: None, .. } => "OpenCode (its default model)".into(),
            Backend::None => "None, plain reminders".into(),
        }
    }
}

/// Find a model to use, as the module docs describe. Quick: Ollama gets
/// about a second to answer.
pub fn detect(cfg: &AiConfig) -> Backend {
    let try_ollama = || {
        ollama_models(&cfg.ollama_host).and_then(|models| {
            let model = match &cfg.ollama_model {
                Some(want) => models
                    .iter()
                    .find(|m| *m == want || m.split(':').next() == Some(want.as_str()))
                    .cloned()?,
                None => models.into_iter().next()?,
            };
            Some(Backend::Ollama {
                host: cfg.ollama_host.clone(),
                model,
            })
        })
    };
    let try_opencode = || {
        cfg.opencode_bin.as_ref().map(|bin| Backend::OpenCode {
            bin: bin.clone(),
            model: cfg.opencode_model.clone(),
        })
    };
    match cfg.mode {
        Mode::Off => None,
        Mode::Ollama => try_ollama(),
        Mode::OpenCode => try_opencode(),
        Mode::Auto => try_ollama().or_else(try_opencode),
    }
    .unwrap_or(Backend::None)
}

/// An HTTP client for this machine's Ollama: short timeouts, and no proxy
/// (a local model is never reached through one).
fn local_agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .proxy(None)
        .build()
        .into()
}

/// The models installed in Ollama, or `None` if it isn't running.
pub fn ollama_models(host: &str) -> Option<Vec<String>> {
    #[derive(Deserialize)]
    struct Tags {
        models: Vec<Model>,
    }
    #[derive(Deserialize)]
    struct Model {
        name: String,
    }
    let tags: Tags = local_agent(Duration::from_millis(1200))
        .get(format!("{host}/api/tags"))
        .call()
        .ok()?
        .body_mut()
        .read_json()
        .ok()?;
    Some(tags.models.into_iter().map(|m| m.name).collect())
}

/// How long a model may take before Quillo gives up and sends plain text.
pub const ASK_TIMEOUT: Duration = Duration::from_secs(60);

/// Ask the model; the raw reply, or why it failed.
pub fn ask(backend: &Backend, prompt: &str) -> Result<String, String> {
    match backend {
        Backend::None => Err("no model".into()),
        Backend::Ollama { host, model } => {
            #[derive(Deserialize)]
            struct Reply {
                response: String,
            }
            let body = serde_json::json!({
                "model": model,
                "prompt": prompt,
                "stream": false,
                "options": { "temperature": 0.3 },
            });
            let reply: Reply = local_agent(ASK_TIMEOUT)
                .post(format!("{host}/api/generate"))
                .send_json(&body)
                .map_err(|e| format!("Ollama: {e}"))?
                .body_mut()
                .read_json()
                .map_err(|e| format!("Ollama reply: {e}"))?;
            Ok(reply.response)
        }
        Backend::OpenCode { bin, model } => {
            run_opencode(bin, model.as_deref(), prompt, ASK_TIMEOUT)
        }
    }
}

/// `opencode run --agent plan [--model M] "<prompt>"` in an empty folder,
/// stopped after `timeout`.
fn run_opencode(
    bin: &Path,
    model: Option<&str>,
    prompt: &str,
    timeout: Duration,
) -> Result<String, String> {
    let dir = std::env::temp_dir().join(format!("quillo-opencode-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("OpenCode folder: {e}"))?;
    let mut cmd = Command::new(bin);
    cmd.arg("run").arg("--agent").arg("plan");
    if let Some(m) = model {
        cmd.arg("--model").arg(m);
    }
    cmd.arg(prompt)
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().map_err(|e| format!("OpenCode: {e}"))?;
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let reader = std::thread::spawn(move || {
        let mut out = String::new();
        let _ = stdout.read_to_string(&mut out);
        out
    });
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err("OpenCode took too long".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let out = reader.join().unwrap_or_default();
    if status.success() {
        Ok(out)
    } else {
        Err(format!("OpenCode stopped with {status}"))
    }
}

/// The prompt for a batch of reminders.
pub fn prompt(reminders: &[Reminder], now: chrono::NaiveDateTime) -> String {
    let mut p = String::from(
        "You write desktop notifications for a to-do app called Quillo.\n\
         Write the body of ONE notification for the to-dos below.\n\
         Rules: plain text, at most 2 short sentences and 200 characters, \
         no emojis, no markdown, no quotes, no greeting, do not invent tasks. \
         If there are several, sum them up and name the most urgent first.\n\
         Reply with the notification text only.\n\nTo-dos:\n",
    );
    for r in reminders {
        let when = match r.kind {
            ReminderKind::HeadsUp => "due soon",
            ReminderKind::Due if r.item.due < now => "overdue",
            ReminderKind::Due => "due now",
            ReminderKind::Repeat => "still not done",
        };
        let text = if r.item.text.trim().is_empty() {
            "(no text)"
        } else {
            r.item.text.trim()
        };
        let page = if r.item.page_title.trim().is_empty() {
            "Untitled"
        } else {
            r.item.page_title.trim()
        };
        p.push_str(&format!(
            "- {text} [{when}, {}, page: {page}]\n",
            format_due(r.item.due, now)
        ));
    }
    p
}

/// Make a model's reply fit a notification: no terminal colors, no emojis or
/// markdown, no wrapping quotes, at most 240 characters. `None` if nothing
/// usable is left (then the plain text is used).
pub fn clean_reply(raw: &str) -> Option<String> {
    let no_ansi = strip_ansi(raw);
    // models sometimes "think" out loud first
    let text = match no_ansi.rfind("</think>") {
        Some(i) => &no_ansi[i + "</think>".len()..],
        None => &no_ansi,
    };
    let kept: String = text
        .chars()
        .filter(|&c| !is_emoji(c) && (!c.is_control() || c == '\n'))
        .map(|c| if matches!(c, '*' | '`' | '#') { ' ' } else { c })
        .collect();
    let joined = kept
        .lines()
        // a model often wraps each line in quotes
        .map(|l| {
            l.trim()
                .trim_matches(|c: char| c == '"' || c == '\'' || c.is_whitespace())
        })
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut squeezed = joined.split_whitespace().collect::<Vec<_>>().join(" ");
    // a dropped emoji can leave "deck !"
    for p in ["!", "?", ".", ",", ":", ";"] {
        squeezed = squeezed.replace(&format!(" {p}"), p);
    }
    let trimmed = squeezed
        .trim_matches(|c: char| c == '"' || c == '\'' || c.is_whitespace())
        .to_string();
    if trimmed.is_empty() {
        return None;
    }
    const MAX: usize = 240;
    if trimmed.chars().count() <= MAX {
        Some(trimmed)
    } else {
        let cut: String = trimmed.chars().take(MAX - 3).collect();
        Some(format!("{}...", cut.trim_end()))
    }
}

/// Emoji and pictograph ranges (plus the joiners and selectors they use).
pub fn is_emoji(c: char) -> bool {
    matches!(c as u32,
        0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0x2300..=0x23FF
        | 0xFE00..=0xFE0F | 0x200D | 0x20E3 | 0xE0000..=0xE007F)
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                // skip to the final byte of the escape
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use quillo_core::{DueItem, new_id};
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    fn reminder(text: &str) -> Reminder {
        let due = chrono::NaiveDate::from_ymd_opt(2026, 12, 14)
            .unwrap()
            .and_hms_opt(17, 0, 0)
            .unwrap();
        Reminder {
            item: DueItem {
                block_id: new_id(),
                page_id: new_id(),
                page_title: "Standup".into(),
                text: text.into(),
                due,
            },
            kind: ReminderKind::Due,
        }
    }

    #[test]
    fn host_forms() {
        assert_eq!(ollama_host(None), "http://127.0.0.1:11434");
        assert_eq!(
            ollama_host(Some("0.0.0.0:11434".into())),
            "http://127.0.0.1:11434"
        );
        assert_eq!(
            ollama_host(Some("localhost".into())),
            "http://localhost:11434"
        );
        assert_eq!(
            ollama_host(Some("http://box:9000/".into())),
            "http://box:9000"
        );
    }

    #[test]
    fn modes_parse() {
        assert_eq!(Mode::parse("OFF"), Mode::Off);
        assert_eq!(Mode::parse("opencode"), Mode::OpenCode);
        assert_eq!(Mode::parse("local"), Mode::Ollama);
        assert_eq!(Mode::parse("whatever"), Mode::Auto);
    }

    #[test]
    fn replies_are_cleaned() {
        let raw =
            "\u{1b}[1m\"Time to send the deck \u{1F680}!\"\u{1b}[0m\n\n**Standup** is waiting.";
        assert_eq!(
            clean_reply(raw).unwrap(),
            "Time to send the deck! Standup is waiting."
        );
        assert_eq!(
            clean_reply("<think>hmm</think>Do it now."),
            Some("Do it now.".into())
        );
        assert_eq!(clean_reply("  \u{2705} \n"), None);
        let long = "a".repeat(500);
        assert_eq!(clean_reply(&long).unwrap().chars().count(), 240);
    }

    #[test]
    fn prompt_lists_every_reminder_and_asks_for_no_emojis() {
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 14)
            .unwrap()
            .and_hms_opt(17, 5, 0)
            .unwrap();
        let p = prompt(&[reminder("Send the deck"), reminder("")], now);
        assert!(p.contains("- Send the deck [overdue, today 17:00, page: Standup]"));
        assert!(p.contains("(no text)"));
        assert!(p.contains("no emojis"));
    }

    #[test]
    fn off_means_none() {
        let cfg = AiConfig {
            mode: Mode::Off,
            ollama_host: "http://127.0.0.1:9".into(),
            ollama_model: None,
            opencode_bin: Some(PathBuf::from("/bin/true")),
            opencode_model: None,
        };
        assert_eq!(detect(&cfg), Backend::None);
    }

    #[test]
    fn no_ollama_falls_back_to_opencode_then_none() {
        // port 9 (discard) has nothing listening here
        let mut cfg = AiConfig {
            mode: Mode::Auto,
            ollama_host: "http://127.0.0.1:9".into(),
            ollama_model: None,
            opencode_bin: Some(PathBuf::from("/usr/local/bin/opencode")),
            opencode_model: Some("x/y".into()),
        };
        assert!(matches!(detect(&cfg), Backend::OpenCode { .. }));
        cfg.opencode_bin = None;
        assert_eq!(detect(&cfg), Backend::None);
    }

    /// A tiny stand-in for Ollama that answers `/api/tags` and
    /// `/api/generate` once each.
    fn fake_ollama() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(2) {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut len = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; len];
                reader.read_exact(&mut body).unwrap();
                let reply = if first.contains("/api/tags") {
                    r#"{"models":[{"name":"llama3.2:latest"},{"name":"qwen3:4b"}]}"#.to_string()
                } else {
                    let req: serde_json::Value = serde_json::from_slice(&body).unwrap();
                    assert_eq!(req["model"], "qwen3:4b");
                    assert_eq!(req["stream"], false);
                    r#"{"response":"Send the deck now, the standup is waiting."}"#.to_string()
                };
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                )
                .unwrap();
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn talks_to_ollama() {
        let host = fake_ollama();
        let cfg = AiConfig {
            mode: Mode::Auto,
            ollama_host: host.clone(),
            ollama_model: Some("qwen3".into()),
            opencode_bin: None,
            opencode_model: None,
        };
        let backend = detect(&cfg);
        assert_eq!(
            backend,
            Backend::Ollama {
                host,
                model: "qwen3:4b".into()
            }
        );
        assert_eq!(backend.label(), "Ollama (qwen3:4b)");
        let reply = ask(&backend, "hi").unwrap();
        assert_eq!(reply, "Send the deck now, the standup is waiting.");
    }

    #[cfg(unix)]
    fn fake_opencode(script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("quillo-fake-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("opencode");
        std::fs::write(&bin, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        bin
    }

    #[cfg(unix)]
    #[test]
    fn runs_opencode_read_only_with_the_model() {
        // the fake prints its arguments, so we can see how it was called
        let bin = fake_opencode(r#"printf '%s|' "$@"; echo"#);
        let backend = Backend::OpenCode {
            bin,
            model: Some("opencode/big-pickle".into()),
        };
        let out = ask(&backend, "say hi").unwrap();
        assert_eq!(
            out.trim(),
            "run|--agent|plan|--model|opencode/big-pickle|say hi|"
        );
    }

    #[cfg(unix)]
    #[test]
    fn opencode_failures_and_hangs_are_errors() {
        let failing = fake_opencode("exit 3");
        assert!(run_opencode(&failing, None, "x", Duration::from_secs(5)).is_err());
        let hanging = fake_opencode("sleep 30");
        let start = Instant::now();
        let r = run_opencode(&hanging, None, "x", Duration::from_millis(300));
        assert!(r.is_err());
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
