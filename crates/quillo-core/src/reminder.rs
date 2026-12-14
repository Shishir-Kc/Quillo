//! The reminder queue: which to-dos need a notification right now.
//!
//! This is pure logic. The store lists the to-dos that have due dates and
//! remembers which reminders went out; the app asks [`due_reminders`] what to
//! send, sends it, and marks it sent. Because "sent" is remembered, closing
//! and reopening Quillo never repeats a reminder.

use crate::Id;
use chrono::{Duration, NaiveDateTime};

/// A heads-up goes out this many minutes before a to-do is due.
pub const HEADS_UP_MINUTES: i64 = 10;

/// An unticked to-do with a due date, and the page it is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueItem {
    pub block_id: Id,
    pub page_id: Id,
    pub page_title: String,
    pub text: String,
    pub due: NaiveDateTime,
}

/// Which reminder: the early heads-up, or "it is due now".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReminderKind {
    HeadsUp,
    Due,
}

impl ReminderKind {
    /// How it is stored ("heads_up" or "due").
    pub fn as_str(self) -> &'static str {
        match self {
            ReminderKind::HeadsUp => "heads_up",
            ReminderKind::Due => "due",
        }
    }
}

/// One reminder to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    pub item: DueItem,
    pub kind: ReminderKind,
}

/// The reminders to send now. `sent(block, due, kind)` says whether that one
/// already went out. Each to-do gets at most a heads-up (in the last
/// [`HEADS_UP_MINUTES`]) and a due reminder (once the time has come). A
/// to-do that is already due gets no heads-up. Sorted by due time.
pub fn due_reminders(
    items: &[DueItem],
    now: NaiveDateTime,
    sent: impl Fn(Id, NaiveDateTime, ReminderKind) -> bool,
) -> Vec<Reminder> {
    let mut out: Vec<Reminder> = items
        .iter()
        .filter_map(|item| {
            let kind = if item.due <= now {
                ReminderKind::Due
            } else if item.due - now <= Duration::minutes(HEADS_UP_MINUTES) {
                ReminderKind::HeadsUp
            } else {
                return None;
            };
            if sent(item.block_id, item.due, kind) {
                return None;
            }
            Some(Reminder {
                item: item.clone(),
                kind,
            })
        })
        .collect();
    out.sort_by_key(|r| r.item.due);
    out
}

/// The to-dos coming up, for the Upcoming list: overdue first, then by time.
pub fn upcoming(items: &[DueItem]) -> Vec<DueItem> {
    let mut out = items.to_vec();
    out.sort_by_key(|i| i.due);
    out
}

/// A plain notification for a batch of reminders, used when no model is
/// available (and as the fallback when one fails): `(title, body)`.
pub fn plain_message(reminders: &[Reminder], now: NaiveDateTime) -> (String, String) {
    let line = |r: &Reminder| {
        let text = if r.item.text.trim().is_empty() {
            "Untitled to-do"
        } else {
            r.item.text.trim()
        };
        format!(
            "{text} ({}, {})",
            page_name(&r.item.page_title),
            crate::due::format_due(r.item.due, now)
        )
    };
    match reminders {
        [] => (String::new(), String::new()),
        [one] => {
            let title = match one.kind {
                ReminderKind::Due if one.item.due + Duration::minutes(1) < now => "Overdue",
                ReminderKind::Due => "Due now",
                ReminderKind::HeadsUp => "Coming up",
            };
            (title.to_string(), line(one))
        }
        many => {
            let due = many.iter().filter(|r| r.kind == ReminderKind::Due).count();
            let title = if due == many.len() {
                format!("{} to-dos are due", many.len())
            } else {
                format!("{} to-dos need you soon", many.len())
            };
            let body: Vec<String> = many.iter().take(5).map(line).collect();
            let more = many.len().saturating_sub(5);
            let mut body = body.join("\n");
            if more > 0 {
                body.push_str(&format!("\nand {more} more"));
            }
            (title, body)
        }
    }
}

fn page_name(title: &str) -> &str {
    if title.trim().is_empty() {
        "Untitled"
    } else {
        title.trim()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::new_id;
    use chrono::NaiveDate;

    fn t(h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 14)
            .unwrap()
            .and_hms_opt(h, m, 0)
            .unwrap()
    }

    fn item(text: &str, due: NaiveDateTime) -> DueItem {
        DueItem {
            block_id: new_id(),
            page_id: new_id(),
            page_title: "Meeting notes".into(),
            text: text.into(),
            due,
        }
    }

    #[test]
    fn picks_heads_up_and_due() {
        let now = t(10, 0);
        let items = vec![
            item("later", t(12, 0)),
            item("soon", t(10, 5)),
            item("now", t(10, 0)),
            item("late", t(8, 0)),
        ];
        let r = due_reminders(&items, now, |_, _, _| false);
        let got: Vec<(&str, ReminderKind)> =
            r.iter().map(|r| (r.item.text.as_str(), r.kind)).collect();
        assert_eq!(
            got,
            vec![
                ("late", ReminderKind::Due),
                ("now", ReminderKind::Due),
                ("soon", ReminderKind::HeadsUp),
            ]
        );
    }

    #[test]
    fn sent_reminders_are_not_repeated() {
        let now = t(10, 0);
        let soon = item("soon", t(10, 5));
        let items = vec![soon.clone()];
        let sent = |b: Id, _: NaiveDateTime, k: ReminderKind| {
            b == soon.block_id && k == ReminderKind::HeadsUp
        };
        assert!(due_reminders(&items, now, sent).is_empty());
        // once it is due, the due reminder still comes
        let r = due_reminders(&items, t(10, 5), sent);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].kind, ReminderKind::Due);
    }

    #[test]
    fn plain_messages_read_well() {
        let now = t(10, 0);
        let one = Reminder {
            item: item("Send the deck", t(10, 0)),
            kind: ReminderKind::Due,
        };
        let (title, body) = plain_message(std::slice::from_ref(&one), now);
        assert_eq!(title, "Due now");
        assert_eq!(body, "Send the deck (Meeting notes, today 10:00)");

        let late = Reminder {
            item: item("", t(8, 0)),
            kind: ReminderKind::Due,
        };
        assert_eq!(plain_message(std::slice::from_ref(&late), now).0, "Overdue");
        assert!(
            plain_message(std::slice::from_ref(&late), now)
                .1
                .starts_with("Untitled to-do")
        );

        let many: Vec<Reminder> = (0..7).map(|_| one.clone()).collect();
        let (title, body) = plain_message(&many, now);
        assert_eq!(title, "7 to-dos are due");
        assert!(body.ends_with("and 2 more"));
    }
}
