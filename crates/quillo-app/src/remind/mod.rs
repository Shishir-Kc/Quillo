//! Reminders: a background worker that words and shows desktop notifications.
//!
//! The app decides *what* is due (quillo-core's reminder queue, checked every
//! few seconds) and hands each batch to this worker. The worker runs on its own
//! thread so a slow model never freezes the window: it asks the model (if
//! there is one) to word the reminder, falls back to plain text, and shows a
//! desktop notification.

pub mod ai;

use ai::{AiConfig, Backend};
use chrono::NaiveDateTime;
use quillo_core::{Reminder, reminder::plain_message};
use std::sync::mpsc::{self, Receiver, Sender};

/// Something the worker can do.
enum Job {
    /// Look for a model again (after a settings change).
    Detect(AiConfig),
    /// Word and show these reminders.
    Send(Vec<Reminder>, NaiveDateTime),
}

/// What the worker tells the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The model in use, for the settings menu.
    Backend(String),
    /// A notification went out: (title, body).
    Sent(String, String),
    /// The desktop refused the notification.
    Failed(String),
}

/// Shows a notification; the real one uses the desktop, tests use a fake.
pub type Show = Box<dyn Fn(&str, &str) -> Result<(), String> + Send>;

/// The desktop's notification, under the app name "Quillo".
pub fn desktop_show() -> Show {
    Box::new(|title, body| {
        notify_rust::Notification::new()
            .appname("Quillo")
            .summary(title)
            .body(body)
            .show()
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
}

/// The app's handle on the worker thread.
pub struct Notifier {
    jobs: Sender<Job>,
    events: Receiver<Event>,
}

impl Notifier {
    /// Start the worker. It looks for a model straight away.
    pub fn start(cfg: AiConfig, show: Show) -> Self {
        let (jobs, job_rx) = mpsc::channel::<Job>();
        let (event_tx, events) = mpsc::channel::<Event>();
        std::thread::Builder::new()
            .name("quillo-reminders".into())
            .spawn(move || worker(cfg, show, job_rx, event_tx))
            .expect("start the reminder thread");
        Notifier { jobs, events }
    }

    pub fn send(&self, reminders: Vec<Reminder>, now: NaiveDateTime) {
        if !reminders.is_empty() {
            let _ = self.jobs.send(Job::Send(reminders, now));
        }
    }

    pub fn redetect(&self, cfg: AiConfig) {
        let _ = self.jobs.send(Job::Detect(cfg));
    }

    /// Everything the worker reported since the last call.
    pub fn events(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }
}

fn worker(cfg: AiConfig, show: Show, jobs: Receiver<Job>, events: Sender<Event>) {
    let mut backend = ai::detect(&cfg);
    let _ = events.send(Event::Backend(backend.label()));
    for job in jobs {
        match job {
            Job::Detect(cfg) => {
                backend = ai::detect(&cfg);
                let _ = events.send(Event::Backend(backend.label()));
            }
            Job::Send(reminders, now) => {
                let (title, body) = compose(&backend, &reminders, now);
                let _ = events.send(match show(&title, &body) {
                    Ok(()) => Event::Sent(title, body),
                    Err(e) => Event::Failed(e),
                });
            }
        }
    }
}

/// The notification for a batch: the plain title, and the model's wording
/// for the body when it gives a usable answer, else the plain body.
pub fn compose(backend: &Backend, reminders: &[Reminder], now: NaiveDateTime) -> (String, String) {
    let (title, plain) = plain_message(reminders, now);
    if *backend == Backend::None {
        return (title, plain);
    }
    let worded = ai::ask(backend, &ai::prompt(reminders, now))
        .ok()
        .and_then(|raw| ai::clean_reply(&raw));
    (title, worded.unwrap_or(plain))
}

#[cfg(test)]
mod tests {
    use super::*;
    use quillo_core::{DueItem, ReminderKind, new_id};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    fn now() -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 12, 14)
            .unwrap()
            .and_hms_opt(17, 0, 0)
            .unwrap()
    }

    fn reminder() -> Reminder {
        Reminder {
            item: DueItem {
                block_id: new_id(),
                page_id: new_id(),
                page_title: "Standup".into(),
                text: "Send the deck".into(),
                due: now(),
            },
            kind: ReminderKind::Due,
        }
    }

    fn off() -> AiConfig {
        AiConfig {
            mode: ai::Mode::Off,
            ollama_host: "http://127.0.0.1:9".into(),
            ollama_model: None,
            opencode_bin: None,
            opencode_model: None,
        }
    }

    #[test]
    fn with_no_model_the_text_is_plain() {
        let (t, b) = compose(&Backend::None, &[reminder()], now());
        assert_eq!(t, "Due now");
        assert_eq!(b, "Send the deck (Standup, today 17:00)");
    }

    #[cfg(unix)]
    #[test]
    fn a_broken_model_falls_back_to_plain_text() {
        let backend = Backend::OpenCode {
            bin: "/nonexistent/opencode".into(),
            model: None,
        };
        let (_, b) = compose(&backend, &[reminder()], now());
        assert_eq!(b, "Send the deck (Standup, today 17:00)");
    }

    #[test]
    fn the_worker_shows_notifications_and_reports_back() {
        let shown = Arc::new(Mutex::new(Vec::new()));
        let log = shown.clone();
        let n = Notifier::start(
            off(),
            Box::new(move |t, b| {
                log.lock().unwrap().push((t.to_string(), b.to_string()));
                Ok(())
            }),
        );
        n.send(vec![reminder()], now());
        n.send(vec![], now()); // nothing to send: ignored
        let mut events = Vec::new();
        for _ in 0..50 {
            events.extend(n.events());
            if events.iter().any(|e| matches!(e, Event::Sent(..))) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(events[0], Event::Backend("None, plain reminders".into()));
        assert!(events.contains(&Event::Sent(
            "Due now".into(),
            "Send the deck (Standup, today 17:00)".into()
        )));
        assert_eq!(shown.lock().unwrap().len(), 1);
    }
}
