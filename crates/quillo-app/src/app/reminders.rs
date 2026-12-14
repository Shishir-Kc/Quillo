//! Reminders in the app: due dates on to-dos, the Upcoming list, and handing
//! what is due to the notification worker (`crate::remind`).

use super::Quillo;
use super::blocks::Action;
use crate::remind::{Act, Event, Notifier, ai};
use chrono::NaiveDateTime;
use quillo_core::{BlockContent, DueItem, Id, Reminder, ReminderKind, RepeatState, reminder};
use std::time::{Duration, Instant};

/// How often the queue is checked while the app is open.
pub(crate) const CHECK_EVERY: Duration = Duration::from_secs(15);

pub(crate) struct RemindState {
    /// The worker; `None` in tests and until the window starts it.
    pub notifier: Option<Notifier>,
    /// Desktop reminders on or off.
    pub enabled: bool,
    /// Once due, remind every minute until it is opened, snoozed or done.
    pub repeat: bool,
    /// Where the wording comes from (Auto, Ollama, OpenCode, Off).
    pub ai: ai::AiConfig,
    /// The model in use, as the worker last reported.
    pub ai_label: String,
    /// Unticked to-dos with due dates, soonest first.
    pub upcoming: Vec<DueItem>,
    /// Something changed: refresh the list on the next frame.
    pub dirty: bool,
    pub last_check: Option<Instant>,
    /// The desktop refused a notification (said once).
    pub told_failure: bool,
}

impl Default for RemindState {
    fn default() -> Self {
        let off = |name: &str| {
            std::env::var(name)
                .is_ok_and(|v| matches!(v.trim().to_lowercase().as_str(), "off" | "0" | "false"))
        };
        RemindState {
            notifier: None,
            enabled: !off("QUILLO_REMINDERS"),
            repeat: !off("QUILLO_REPEAT"),
            ai: ai::AiConfig::from_env(),
            ai_label: "Looking for a model".into(),
            upcoming: Vec::new(),
            dirty: true,
            last_check: None,
            told_failure: false,
        }
    }
}

/// Local time now, as reminders use it.
pub(crate) fn now() -> NaiveDateTime {
    chrono::Local::now().naive_local()
}

impl Quillo {
    /// Start the notification worker (the window calls this once). A button
    /// pressed on a notification wakes the window through `ctx`.
    pub(crate) fn start_reminders(&mut self, ctx: &eframe::egui::Context) {
        let n = Notifier::start(self.remind.ai.clone(), crate::remind::desktop_show());
        let ctx = ctx.clone();
        n.set_waker(std::sync::Arc::new(move || ctx.request_repaint()));
        self.remind.notifier = Some(n);
    }

    /// Run every frame: check the queue when it is time, and read what the
    /// worker reported. Returns the reminders handed to the worker.
    pub(crate) fn reminder_tick(&mut self, ctx: &eframe::egui::Context) -> Vec<Reminder> {
        let events = self
            .remind
            .notifier
            .as_ref()
            .map(|n| n.events())
            .unwrap_or_default();
        for e in events {
            match e {
                Event::Backend(label) => self.remind.ai_label = label,
                Event::Failed(why) if !self.remind.told_failure => {
                    self.remind.told_failure = true;
                    self.say(format!("Couldn't show a desktop notification: {why}"));
                }
                Event::Acted(act, items) => {
                    self.handle_act(act, &items, now());
                    if act == Act::Open {
                        // bring the window up from behind other windows
                        use eframe::egui::ViewportCommand;
                        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(ViewportCommand::Focus);
                    }
                }
                _ => {}
            }
        }
        let due = self
            .remind
            .last_check
            .is_none_or(|t| t.elapsed() >= CHECK_EVERY);
        let sent = if due || self.remind.dirty {
            self.check_reminders(now())
        } else {
            Vec::new()
        };
        ctx.request_repaint_after(CHECK_EVERY);
        sent
    }

    /// Refresh the Upcoming list and send whatever is due at `now`. Each
    /// reminder is marked sent first, so it never goes out twice.
    pub(crate) fn check_reminders(&mut self, now: NaiveDateTime) -> Vec<Reminder> {
        self.remind.dirty = false;
        self.remind.last_check = Some(Instant::now());
        let items = match self.store.due_items() {
            Ok(items) => items,
            Err(e) => {
                self.say(e.to_string());
                return Vec::new();
            }
        };
        self.remind.upcoming = reminder::upcoming(&items);
        if !self.remind.enabled {
            return Vec::new();
        }
        let store = &self.store;
        let mut batch = reminder::due_reminders(&items, now, |b, d, k| {
            store.reminder_sent(b, d, k).unwrap_or(true)
        });
        if self.remind.repeat {
            let repeats = reminder::repeat_reminders(
                &items,
                now,
                &batch,
                |b, d| {
                    store
                        .reminder_sent(b, d, ReminderKind::Due)
                        .unwrap_or(false)
                },
                |b, d| {
                    store.repeat_state(b, d).unwrap_or(RepeatState {
                        stopped: true,
                        ..Default::default()
                    })
                },
            );
            batch.extend(repeats);
            batch.sort_by_key(|r| r.item.due);
        }
        for r in &batch {
            let (b, d) = (r.item.block_id, r.item.due);
            if r.kind != ReminderKind::Repeat {
                let res = self.store.mark_reminder_sent(b, d, r.kind);
                self.ok(res);
            }
            if r.kind != ReminderKind::HeadsUp {
                // the next repeat counts a minute from here
                let res = self.store.mark_reminded(b, d, now);
                self.ok(res);
            }
        }
        if let Some(n) = &self.remind.notifier {
            n.send(batch.clone(), now);
        }
        batch
    }

    /// Set or clear a to-do's due date.
    pub(crate) fn set_due(&mut self, id: Id, due: Option<NaiveDateTime>) {
        let Some(b) = self.block(id).cloned() else {
            return;
        };
        if let BlockContent::ToDo { text, checked, .. } = b.content {
            self.save_content(id, BlockContent::ToDo { text, checked, due });
        }
        self.remind.dirty = true;
    }

    /// A notification button: Open stops the repeats and shows the to-do,
    /// Snooze keeps it quiet for a while, Done ticks it.
    pub(crate) fn handle_act(&mut self, act: Act, items: &[DueItem], now: NaiveDateTime) {
        for item in items {
            let (b, d) = (item.block_id, item.due);
            match act {
                Act::Open => {
                    let res = self.store.stop_repeating(b, d);
                    self.ok(res);
                }
                Act::Snooze => {
                    let until = now + chrono::Duration::minutes(reminder::SNOOZE_MINUTES);
                    let res = self.store.snooze_reminder(b, d, until);
                    self.ok(res);
                }
                Act::Done => self.tick_to_do(b),
            }
        }
        if act == Act::Open
            && let Some(first) = items.first()
        {
            self.open_page(first.page_id);
            self.focus = Some((first.block_id, super::Caret::End));
        }
        self.remind.dirty = true;
    }

    /// Tick a to-do, wherever it is (its page may not be open).
    fn tick_to_do(&mut self, id: Id) {
        let Ok(block) = self.store.block(id) else {
            return;
        };
        if let BlockContent::ToDo { text, due, .. } = block.content {
            let content = BlockContent::ToDo {
                text,
                checked: true,
                due,
            };
            if self.block(id).is_some() {
                self.save_content(id, content);
            } else {
                let res = self.store.update_block(id, content);
                self.ok(res);
            }
        }
    }

    /// Snooze or stop a due to-do from its due date box in the window.
    pub(crate) fn quiet_due(&mut self, id: Id, stop: bool) {
        let Some(BlockContent::ToDo { due: Some(due), .. }) =
            self.block(id).map(|b| b.content.clone())
        else {
            return;
        };
        let res = if stop {
            self.store.stop_repeating(id, due)
        } else {
            let until = now() + chrono::Duration::minutes(reminder::SNOOZE_MINUTES);
            self.store.snooze_reminder(id, due, until)
        };
        self.ok(res);
        self.remind.dirty = true;
    }

    /// Change where the wording comes from, and look again.
    pub(crate) fn set_ai_mode(&mut self, mode: ai::Mode) {
        self.remind.ai.mode = mode;
        self.remind.ai_label = "Looking for a model".into();
        if let Some(n) = &self.remind.notifier {
            n.redetect(self.remind.ai.clone());
        }
    }
}

/// The action for a due date typed in the to-do's date box.
pub(crate) fn due_action(id: Id, typed: &str, now: NaiveDateTime) -> Option<Action> {
    if typed.trim().is_empty() {
        return Some(Action::SetDue(id, None));
    }
    quillo_core::due::parse_due(typed, now).map(|d| Action::SetDue(id, Some(d)))
}

impl Quillo {
    /// The bell in the sidebar's top row: reminders on or off, and where the
    /// wording comes from.
    pub(crate) fn reminder_button(&mut self, ui: &mut eframe::egui::Ui) {
        use eframe::egui;
        let p = self.pal();
        let tip = if self.remind.enabled {
            "Reminders are on"
        } else {
            "Reminders are off"
        };
        let bell = super::widgets::icon_button(ui, crate::icon::BELL, tip, self.remind.enabled);
        let mut mode = self.remind.ai.mode;
        egui::Popup::menu(&bell)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(250.0);
                ui.spacing_mut().item_spacing.y = 4.0;
                if ui
                    .checkbox(&mut self.remind.enabled, "Desktop reminders for to-dos")
                    .changed()
                {
                    self.remind.dirty = true;
                }
                ui.label(
                    egui::RichText::new("10 minutes before, and when it's due")
                        .size(12.0)
                        .color(p.muted),
                );
                ui.add_enabled_ui(self.remind.enabled, |ui| {
                    if ui
                        .checkbox(&mut self.remind.repeat, "Keep reminding every minute")
                        .changed()
                    {
                        self.remind.dirty = true;
                    }
                });
                ui.label(
                    egui::RichText::new("Until you open it, snooze it or tick it")
                        .size(12.0)
                        .color(p.muted),
                );
                ui.separator();
                ui.label(egui::RichText::new("Wording").size(12.0).color(p.muted));
                for (m, name) in [
                    (ai::Mode::Auto, "Ollama, else OpenCode"),
                    (ai::Mode::Ollama, "Ollama only"),
                    (ai::Mode::OpenCode, "OpenCode only"),
                    (ai::Mode::Off, "Plain, no model"),
                ] {
                    ui.radio_value(&mut mode, m, name);
                }
                ui.label(
                    egui::RichText::new(format!("Using: {}", self.remind.ai_label))
                        .size(12.0)
                        .color(p.muted),
                );
            });
        if mode != self.remind.ai.mode {
            self.set_ai_mode(mode);
        }
    }

    /// The to-dos with a due date, soonest first, above the database row.
    /// Clicking one opens its page with the caret in it.
    pub(crate) fn upcoming_list(&mut self, ui: &mut eframe::egui::Ui) {
        use eframe::egui;
        let p = self.pal();
        let now = now();
        let mut open = None;
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Upcoming").size(12.0).color(p.muted));
        ui.add_space(2.0);
        let total = self.remind.upcoming.len();
        for item in self.remind.upcoming.iter().take(5) {
            let late = item.due < now;
            let when = quillo_core::due::format_due(item.due, now);
            let text = if item.text.trim().is_empty() {
                "Untitled to-do"
            } else {
                item.text.trim()
            };
            let w = ui.available_width();
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 24.0), egui::Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(rect, 4.0, p.surface);
            }
            let painter = ui.painter().with_clip_rect(rect);
            let when_g = painter.layout_no_wrap(
                when,
                egui::FontId::proportional(12.0),
                if late { p.task[0] } else { p.muted },
            );
            let when_x = rect.right() - 6.0 - when_g.size().x;
            painter.galley(
                egui::pos2(when_x, rect.center().y - when_g.size().y / 2.0),
                when_g,
                p.muted,
            );
            let text_g = painter.layout(
                text.to_string(),
                egui::FontId::proportional(13.5),
                p.text,
                f32::INFINITY,
            );
            painter
                .with_clip_rect(rect.with_max_x(when_x - 8.0))
                .galley(
                    egui::pos2(rect.left() + 6.0, rect.center().y - text_g.size().y / 2.0),
                    text_g,
                    p.text,
                );
            let resp = resp.on_hover_text(format!("{} ({})", text, item.page_title));
            if resp.clicked() {
                open = Some((item.page_id, item.block_id));
            }
        }
        if total > 5 {
            ui.label(
                egui::RichText::new(format!("and {} more", total - 5))
                    .size(12.0)
                    .color(p.muted),
            );
        }
        ui.add_space(6.0);
        if let Some((page, block)) = open {
            self.open_page(page);
            self.focus = Some((block, super::Caret::End));
        }
    }
}
