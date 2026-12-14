//! Reminders: a background worker that words and shows desktop notifications.
//!
//! The app decides *what* is due (quillo-core's reminder queue, checked every
//! few seconds) and hands each batch to this worker. The worker runs on its own
//! thread so a slow model never freezes the window: it asks the model (if
//! there is one) to word the reminder, falls back to plain text, and shows a
//! desktop notification. The notification's buttons (Open, Snooze, Done)
//! come back to the app as [`Event::Acted`].

pub mod ai;

use ai::{AiConfig, Backend};
use chrono::NaiveDateTime;
use quillo_core::{DueItem, Reminder, ReminderKind, reminder::plain_message};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

/// Something the worker can do.
enum Job {
    /// Look for a model again (after a settings change).
    Detect(AiConfig),
    /// Word and show these reminders.
    Send(Vec<Reminder>, NaiveDateTime),
    /// Call this when a notification button is pressed, so the window wakes
    /// up and handles it at once.
    Waker(Waker),
}

/// Wakes the window (a repaint request).
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// A button on a reminder notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// Open the to-do's page (also a click on the notification itself).
    /// It stops the repeats: you have seen it.
    Open,
    /// Quiet for [`quillo_core::reminder::SNOOZE_MINUTES`].
    Snooze,
    /// Tick the to-do.
    Done,
}

impl Act {
    pub fn id(self) -> &'static str {
        match self {
            Act::Open => "open",
            Act::Snooze => "snooze",
            Act::Done => "done",
        }
    }

    pub fn label(self) -> String {
        match self {
            Act::Open => "Open".into(),
            Act::Snooze => format!("Snooze {} min", quillo_core::reminder::SNOOZE_MINUTES),
            Act::Done => "Done".into(),
        }
    }

    /// The action the desktop reported. "default" is a click on the
    /// notification itself; anything else (like a close) is no action.
    pub fn from_id(id: &str) -> Option<Act> {
        match id {
            "open" | "default" => Some(Act::Open),
            "snooze" => Some(Act::Snooze),
            "done" => Some(Act::Done),
            _ => None,
        }
    }
}

/// The buttons for a batch. Done ticks, so it is only offered for a single
/// to-do; a heads-up has nothing to snooze yet.
pub fn acts_for(reminders: &[Reminder]) -> Vec<Act> {
    let mut acts = vec![Act::Open];
    if reminders.iter().any(|r| r.kind != ReminderKind::HeadsUp) {
        acts.push(Act::Snooze);
    }
    if reminders.len() == 1 {
        acts.push(Act::Done);
    }
    acts
}

/// One notification to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub title: String,
    pub body: String,
    pub acts: Vec<Act>,
    /// A repeat: shown briefly, since the next one follows in a minute.
    pub repeat: bool,
}

/// Called once with the button that was pressed.
pub type OnAct = Box<dyn FnOnce(Act) + Send>;

/// Shows a notification; the real one uses the desktop, tests use a fake.
pub type Show = Box<dyn Fn(Note, OnAct) -> Result<(), String> + Send>;

/// What the worker tells the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The model in use, for the settings menu.
    Backend(String),
    /// A notification went out: (title, body).
    Sent(String, String),
    /// The desktop refused the notification.
    Failed(String),
    /// A notification button was pressed, for these to-dos.
    Acted(Act, Vec<DueItem>),
}

/// Most notifications at once that wait for a button press, each on its own
/// small thread. Past this, notifications go out without buttons.
const MAX_WAITING: usize = 20;

/// The desktop's notification, under the app name "Quillo". On Linux and the
/// BSDs it carries the buttons; elsewhere the desktop shows text only.
pub fn desktop_show() -> Show {
    let waiting = Arc::new(AtomicUsize::new(0));
    Box::new(move |note: Note, on_act: OnAct| {
        let mut n = notify_rust::Notification::new();
        n.appname("Quillo").summary(&note.title).body(&note.body);
        if note.repeat {
            n.timeout(notify_rust::Timeout::Milliseconds(50_000));
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let with_buttons = waiting.load(Ordering::SeqCst) < MAX_WAITING;
            if with_buttons {
                for a in &note.acts {
                    n.action(a.id(), &a.label());
                }
            }
            let handle = n.show().map_err(|e| e.to_string())?;
            if with_buttons {
                let waiting = waiting.clone();
                waiting.fetch_add(1, Ordering::SeqCst);
                std::thread::Builder::new()
                    .name("quillo-notification".into())
                    .spawn(move || {
                        handle.wait_for_action(|id| {
                            if let Some(a) = Act::from_id(id) {
                                on_act(a);
                            }
                        });
                        waiting.fetch_sub(1, Ordering::SeqCst);
                    })
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        }
        #[cfg(not(all(unix, not(target_os = "macos"))))]
        {
            let _ = (&waiting, on_act);
            n.show().map(|_| ()).map_err(|e| e.to_string())
        }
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

    pub fn set_waker(&self, waker: Waker) {
        let _ = self.jobs.send(Job::Waker(waker));
    }

    /// Everything the worker reported since the last call.
    pub fn events(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }
}

fn worker(cfg: AiConfig, show: Show, jobs: Receiver<Job>, events: Sender<Event>) {
    let mut backend = ai::detect(&cfg);
    let mut waker: Waker = Arc::new(|| {});
    let _ = events.send(Event::Backend(backend.label()));
    for job in jobs {
        match job {
            Job::Detect(cfg) => {
                backend = ai::detect(&cfg);
                let _ = events.send(Event::Backend(backend.label()));
            }
            Job::Waker(w) => waker = w,
            Job::Send(reminders, now) => {
                let (title, body) = compose(&backend, &reminders, now);
                let note = Note {
                    title: title.clone(),
                    body: body.clone(),
                    acts: acts_for(&reminders),
                    repeat: reminders.iter().all(|r| r.kind == ReminderKind::Repeat),
                };
                let items: Vec<DueItem> = reminders.into_iter().map(|r| r.item).collect();
                let (tx, wake) = (events.clone(), waker.clone());
                let on_act: OnAct = Box::new(move |act| {
                    let _ = tx.send(Event::Acted(act, items));
                    wake();
                });
                let _ = events.send(match show(note, on_act) {
                    Ok(()) => Event::Sent(title, body),
                    Err(e) => Event::Failed(e),
                });
            }
        }
    }
}

/// The notification for a batch: the plain title, and the model's wording
/// for the body when it gives a usable answer, else the plain body. Repeats
/// stay plain: asking a model every minute would be slow and wasteful.
pub fn compose(backend: &Backend, reminders: &[Reminder], now: NaiveDateTime) -> (String, String) {
    let (title, plain) = plain_message(reminders, now);
    let only_repeats = reminders.iter().all(|r| r.kind == ReminderKind::Repeat);
    if *backend == Backend::None || only_repeats {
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
    use quillo_core::new_id;
    use std::sync::Mutex;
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
            Box::new(move |note: Note, on_act: OnAct| {
                log.lock().unwrap().push((note.title, note.body));
                on_act(Act::Snooze); // as if the button was pressed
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
        for _ in 0..50 {
            events.extend(n.events());
            if events.iter().any(|e| matches!(e, Event::Acted(..))) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let acted = events.iter().find_map(|e| match e {
            Event::Acted(a, items) => Some((*a, items.clone())),
            _ => None,
        });
        let (act, items) = acted.expect("the button press came back");
        assert_eq!(act, Act::Snooze);
        assert_eq!(items[0].text, "Send the deck");
    }

    #[test]
    fn buttons_fit_the_batch() {
        let due = reminder();
        let mut early = reminder();
        early.kind = ReminderKind::HeadsUp;
        assert_eq!(
            acts_for(std::slice::from_ref(&due)),
            vec![Act::Open, Act::Snooze, Act::Done]
        );
        assert_eq!(acts_for(&[early]), vec![Act::Open, Act::Done]);
        assert_eq!(acts_for(&[due.clone(), due]), vec![Act::Open, Act::Snooze]);
        assert_eq!(Act::from_id("default"), Some(Act::Open));
        assert_eq!(Act::from_id("__closed"), None);
        for a in [Act::Open, Act::Snooze, Act::Done] {
            assert_eq!(Act::from_id(a.id()), Some(a));
        }
    }

    #[test]
    fn repeats_are_never_sent_to_a_model() {
        // a model that would fail loudly if it were asked
        let backend = Backend::OpenCode {
            bin: "/nonexistent/opencode".into(),
            model: None,
        };
        let mut r = reminder();
        r.kind = ReminderKind::Repeat;
        let (t, b) = compose(&backend, &[r], now());
        assert_eq!(t, "Still due");
        assert_eq!(b, "Send the deck (Standup, today 17:00)");
    }
}
