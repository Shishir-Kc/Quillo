//! App tests: the block keys and page actions on an in-memory database, plus
//! a few frames drawn with no window (simulated input, like Notefy's tests).

use super::blocks::Action;
use super::*;
use eframe::egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, vec2};
use quillo_core::{BlockKind, RichText};
use quillo_store::BlockPlace;

/// An app on an empty in-memory database with one empty page open.
fn app() -> Quillo {
    let mut app = Quillo::with_store(Store::in_memory().unwrap(), None);
    // throw the welcome pages away for a clean start
    for p in app.roots().iter().map(|p| p.id).collect::<Vec<_>>() {
        app.delete_page(p);
    }
    app.new_page(None);
    app
}

/// The open page's visible blocks as (depth, kind, text).
fn shape(app: &Quillo) -> Vec<(usize, &'static str, String)> {
    app.rows
        .iter()
        .map(|r| {
            let b = app.block(r.id).unwrap();
            (r.depth, b.content.kind(), b.content.plain_text())
        })
        .collect()
}

fn first(app: &Quillo) -> Id {
    app.rows[0].id
}

#[test]
fn first_start_makes_welcome_pages() {
    let app = Quillo::with_store(Store::in_memory().unwrap(), None);
    assert_eq!(app.roots().len(), 1);
    assert_eq!(app.current_path()[0].title, "Welcome to Quillo");
    assert!(app.rows.len() > 5);
}

#[test]
fn new_page_starts_with_one_empty_line() {
    let app = app();
    assert_eq!(shape(&app), [(0, "paragraph", String::new())]);
    assert!(app.focus_title);
}

#[test]
fn typing_saves_and_shortcuts_change_kind() {
    let mut app = app();
    let id = first(&app);
    app.apply(Action::Edited(id, "hello".into()));
    assert_eq!(app.store.block(id).unwrap().content.plain_text(), "hello");

    app.apply(Action::Edited(id, "## Notes".into()));
    assert_eq!(shape(&app), [(0, "heading", "Notes".to_string())]);
    assert_eq!(app.texts[&id], "Notes");
}

#[test]
fn divider_shortcut_continues_below() {
    let mut app = app();
    let id = first(&app);
    app.apply(Action::Edited(id, "---".into()));
    assert_eq!(
        shape(&app),
        [
            (0, "divider", String::new()),
            (0, "paragraph", String::new())
        ]
    );
    assert_eq!(app.focus.map(|f| f.0), Some(app.rows[1].id));
}

#[test]
fn enter_splits_and_lists_continue() {
    let mut app = app();
    let id = first(&app);
    app.apply(Action::Edited(id, "- one two".into()));
    app.apply(Action::Enter(id, 3)); // after "one"
    assert_eq!(
        shape(&app),
        [
            (0, "bulleted_list_item", "one".to_string()),
            (0, "bulleted_list_item", " two".to_string())
        ]
    );
    // Enter on an empty list item turns it back into text
    let second = app.rows[1].id;
    app.apply(Action::Edited(second, String::new()));
    app.apply(Action::Enter(second, 0));
    assert_eq!(shape(&app)[1], (0, "paragraph", String::new()));
}

#[test]
fn enter_counts_characters_not_bytes() {
    let mut app = app();
    let id = first(&app);
    app.apply(Action::Edited(id, "नमस्ते world".into()));
    let chars = "नमस्ते".chars().count();
    app.apply(Action::Enter(id, chars));
    assert_eq!(shape(&app)[0].2, "नमस्ते");
    assert_eq!(shape(&app)[1].2, " world");
}

#[test]
fn tab_nests_and_shift_tab_unnests() {
    let mut app = app();
    let a = first(&app);
    app.apply(Action::Edited(a, "- a".into()));
    app.apply(Action::Enter(a, 1));
    let b = app.rows[1].id;
    app.apply(Action::Edited(b, "b".into()));
    app.apply(Action::Indent(b));
    assert_eq!(shape(&app)[1], (1, "bulleted_list_item", "b".to_string()));
    // the first block has nothing above to nest under
    app.apply(Action::Indent(a));
    assert_eq!(shape(&app)[0].0, 0);
    app.apply(Action::Outdent(b));
    assert_eq!(shape(&app)[1].0, 0);
}

#[test]
fn backspace_at_start() {
    let mut app = app();
    let a = first(&app);
    app.apply(Action::Edited(a, "abc".into()));
    app.apply(Action::Enter(a, 3));
    let b = app.rows[1].id;
    app.apply(Action::Edited(b, "def".into()));
    // joins with the block above, cursor where they meet
    app.apply(Action::BackspaceAtStart(b));
    assert_eq!(shape(&app), [(0, "paragraph", "abcdef".to_string())]);
    assert_eq!(app.focus, Some((a, Caret::At(3))));
    // a heading turns back into text first
    app.apply(Action::TurnInto(a, BlockKind::Heading1));
    app.apply(Action::BackspaceAtStart(a));
    assert_eq!(shape(&app)[0].1, "paragraph");
}

#[test]
fn numbered_lists_count() {
    let mut app = app();
    let a = first(&app);
    app.apply(Action::Edited(a, "1. x".into()));
    app.apply(Action::Enter(a, 1));
    let b = app.rows[1].id;
    app.apply(Action::Edited(b, "y".into()));
    app.apply(Action::Enter(b, 1));
    let numbers: Vec<_> = app.rows.iter().map(|r| r.number).collect();
    assert_eq!(numbers, [Some(1), Some(2), Some(3)]);
}

#[test]
fn toggles_hide_children_until_open() {
    let mut app = app();
    let t = first(&app);
    app.apply(Action::TurnInto(t, BlockKind::Toggle)); // turning opens it
    app.apply(Action::AddChild(t));
    assert_eq!(app.rows.len(), 2);
    app.apply(Action::ToggleOpen(t));
    assert_eq!(app.rows.len(), 1);
}

#[test]
fn to_do_ticks() {
    let mut app = app();
    let a = first(&app);
    app.apply(Action::Edited(a, "[] milk".into()));
    app.apply(Action::ToggleCheck(a));
    assert!(matches!(
        app.store.block(a).unwrap().content,
        BlockContent::ToDo { checked: true, .. }
    ));
}

#[test]
fn delete_page_opens_another() {
    let mut app = app();
    let first_page = app.current.unwrap();
    app.new_page(Some(first_page));
    let child = app.current.unwrap();
    assert_eq!(app.current_path().len(), 2);
    app.delete_page(first_page);
    assert!(app.page(child).is_none());
    assert!(app.current.is_none() || app.current != Some(first_page));
}

#[test]
fn move_page_into_another() {
    let mut app = app();
    let a = app.current.unwrap();
    app.new_page(None);
    let b = app.current.unwrap();
    app.move_page(b, Some(a));
    assert_eq!(app.page(b).unwrap().parent_id, Some(a));
    assert!(app.expanded.contains(&a));
    // and a page can't go inside itself: the error is shown, nothing breaks
    app.move_page(a, Some(b));
    assert!(app.notice.is_some());
    assert_eq!(app.page(a).unwrap().parent_id, None);
}

// ------------------------------------------------------------ drawn frames

fn frame(app: &mut Quillo, ctx: &egui::Context, events: Vec<Event>) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100.0, 720.0))),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        egui::Panel::left("sidebar").show(ui, |ui| app.sidebar(ui));
        egui::CentralPanel::default().show(ui, |ui| app.editor(ui));
    });
    out.textures_delta.clear();
}

fn key(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn every_kind_draws_and_typing_reaches_the_block() {
    let mut app = app();
    let page = app.current.unwrap();
    for kind in BlockKind::ALL {
        let content = kind.with_text(RichText::plain(kind.label()));
        app.store
            .create_block(BlockPlace::end_of(page), content)
            .unwrap();
    }
    app.load_blocks();
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    crate::theme::apply_theme(&ctx);
    frame(&mut app, &ctx, vec![]);
    frame(&mut app, &ctx, vec![]);

    // focus the first (empty) line and type into it
    let a = first(&app);
    app.focus = Some((a, Caret::Start));
    frame(&mut app, &ctx, vec![]);
    frame(&mut app, &ctx, vec![Event::Text("Hi".into())]);
    assert_eq!(app.store.block(a).unwrap().content.plain_text(), "Hi");

    // Enter in the block splits it (handled before the text box sees it)
    frame(&mut app, &ctx, vec![key(Key::Enter)]);
    assert_eq!(shape(&app)[1], (0, "paragraph", String::new()));
    frame(&mut app, &ctx, vec![]);
    frame(&mut app, &ctx, vec![Event::Text("- ".into())]);
    assert_eq!(shape(&app)[1].1, "bulleted_list_item");
}

#[test]
fn ctrl_shift_n_makes_a_page_inside_the_open_one() {
    let mut app = app();
    let parent = app.current.unwrap();
    let ctx = egui::Context::default();
    let ctrl_shift_n = Event::Key {
        key: Key::N,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND | Modifiers::SHIFT,
    };
    let input = RawInput {
        events: vec![ctrl_shift_n],
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| app.shortcuts(ui.ctx()));
    out.textures_delta.clear();
    let child = app.current.unwrap();
    assert_ne!(child, parent);
    assert_eq!(app.page(child).unwrap().parent_id, Some(parent));
}

#[test]
fn a_blank_page_takes_a_template() {
    let mut app = app();
    assert!(app.page_is_blank());
    app.apply(Action::UseTemplate("meeting_notes"));
    let page = app.page(app.current.unwrap()).unwrap().clone();
    assert!(page.title.starts_with("Meeting notes "));
    assert_eq!(app.title_edit, page.title);
    assert!(!app.page_is_blank());
    let kinds: Vec<&str> = shape(&app).iter().map(|r| r.1).collect();
    assert!(kinds.contains(&"heading"));
    assert_eq!(*kinds.last().unwrap(), "to_do");
    // the cursor waits in the first empty block (Attendees is filled, Agenda's item is empty)
    let (focused, _) = app.focus.unwrap();
    assert!(app.block(focused).unwrap().content.plain_text().is_empty());
}

#[test]
fn new_page_from_a_template_goes_inside_the_parent() {
    let mut app = app();
    let parent = app.current.unwrap();
    app.new_from_template(Some(parent), "meeting_notes");
    let child = app.current.unwrap();
    assert_ne!(child, parent);
    assert_eq!(app.page(child).unwrap().parent_id, Some(parent));
    assert!(app.expanded.contains(&parent));
    assert!(!app.rows.is_empty());
    // an unknown key changes nothing
    app.new_from_template(None, "no_such_template");
    assert_eq!(app.current, Some(child));
}

#[test]
fn no_emojis_in_the_starting_pages() {
    let app = Quillo::with_store(Store::in_memory().unwrap(), None);
    let is_emoji = |c: char| ('\u{2600}'..='\u{27BF}').contains(&c) || c as u32 >= 0x1F000;
    for page in &app.pages {
        assert!(page.icon.is_none(), "{} has an icon", page.title);
        assert!(!page.title.chars().any(is_emoji), "{}", page.title);
        for b in app.store.blocks(page.id).unwrap() {
            let text = b.content.plain_text();
            assert!(!text.chars().any(is_emoji), "{text}");
        }
    }
}
