use super::*;
use quillo_core::{HeadingLevel, RichText};

fn store() -> Store {
    Store::in_memory().unwrap()
}

fn page(s: &mut Store, title: &str, parent: Option<Id>) -> Page {
    s.create_page(NewPage {
        parent_id: parent,
        title: title.into(),
        ..Default::default()
    })
    .unwrap()
}

fn para(text: &str) -> BlockContent {
    BlockContent::Paragraph {
        text: RichText::plain(text),
    }
}

fn titles(pages: &[Page]) -> Vec<&str> {
    pages.iter().map(|p| p.title.as_str()).collect()
}

fn texts(s: &Store, page: Id, parent: Option<Id>) -> Vec<String> {
    let mut list: Vec<Block> = s
        .blocks(page)
        .unwrap()
        .into_iter()
        .filter(|b| b.parent_block_id == parent)
        .collect();
    list.sort_by_key(|b| b.position);
    // positions are always 0, 1, 2… with no gaps
    for (i, b) in list.iter().enumerate() {
        assert_eq!(b.position, i as i64);
    }
    list.iter().map(|b| b.content.plain_text()).collect()
}

#[test]
fn file_database_reopens_with_data() {
    let path = std::env::temp_dir().join(format!("quillo-test-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let id = {
        let mut s = Store::open(&path).unwrap();
        page(&mut s, "Kept", None).id
    };
    let s = Store::open(&path).unwrap();
    assert_eq!(s.page(id).unwrap().title, "Kept");
    drop(s);
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
    }
}

#[test]
fn pages_are_ordered_and_insertable() {
    let mut s = store();
    page(&mut s, "a", None);
    page(&mut s, "c", None);
    s.create_page(NewPage {
        title: "b".into(),
        position: Some(1),
        ..Default::default()
    })
    .unwrap();
    // asking for a position far past the end means "at the end"
    s.create_page(NewPage {
        title: "d".into(),
        position: Some(99),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(titles(&s.subpages(None).unwrap()), ["a", "b", "c", "d"]);
}

#[test]
fn nested_pages_and_path() {
    let mut s = store();
    let school = page(&mut s, "School", None);
    let ai = page(&mut s, "AI", Some(school.id));
    let week = page(&mut s, "Week 1", Some(ai.id));
    assert_eq!(titles(&s.subpages(Some(school.id)).unwrap()), ["AI"]);
    assert_eq!(
        titles(&s.page_path(week.id).unwrap()),
        ["School", "AI", "Week 1"]
    );
    let detail = s.page_detail(ai.id).unwrap();
    assert_eq!(titles(&detail.subpages), ["Week 1"]);
}

#[test]
fn parent_must_exist() {
    let mut s = store();
    let err = s
        .create_page(NewPage {
            parent_id: Some(new_id()),
            ..Default::default()
        })
        .unwrap_err();
    assert!(matches!(err, StoreError::NotFound { what: "page", .. }));
}

#[test]
fn rename_and_icon() {
    let mut s = store();
    let p = page(&mut s, "Old", None);
    assert_eq!(s.rename_page(p.id, "New").unwrap().title, "New");
    assert_eq!(
        s.set_page_icon(p.id, Some("MOD")).unwrap().icon.as_deref(),
        Some("MOD")
    );
    assert!(matches!(
        s.rename_page(new_id(), "x"),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn move_page_between_parents() {
    let mut s = store();
    let a = page(&mut s, "a", None);
    let b = page(&mut s, "b", None);
    let c = page(&mut s, "c", None);
    s.move_page(b.id, Some(a.id), None).unwrap();
    assert_eq!(titles(&s.subpages(None).unwrap()), ["a", "c"]);
    assert_eq!(titles(&s.subpages(Some(a.id)).unwrap()), ["b"]);
    // reorder at the top level
    s.move_page(c.id, None, Some(0)).unwrap();
    assert_eq!(titles(&s.subpages(None).unwrap()), ["c", "a"]);
    // and back out to the top level, in the middle
    s.move_page(b.id, None, Some(1)).unwrap();
    assert_eq!(titles(&s.subpages(None).unwrap()), ["c", "b", "a"]);
    let positions: Vec<i64> = s
        .subpages(None)
        .unwrap()
        .iter()
        .map(|p| p.position)
        .collect();
    assert_eq!(positions, [0, 1, 2]);
}

#[test]
fn page_cannot_move_into_itself() {
    let mut s = store();
    let a = page(&mut s, "a", None);
    let b = page(&mut s, "b", Some(a.id));
    assert!(matches!(
        s.move_page(a.id, Some(a.id), None),
        Err(StoreError::BadMove(_))
    ));
    assert!(matches!(
        s.move_page(a.id, Some(b.id), None),
        Err(StoreError::BadMove(_))
    ));
    // nothing changed
    assert_eq!(s.page(a.id).unwrap().parent_id, None);
}

#[test]
fn delete_page_takes_everything_inside() {
    let mut s = store();
    let a = page(&mut s, "a", None);
    let b = page(&mut s, "b", None);
    let child = page(&mut s, "child", Some(a.id));
    let blk = s
        .create_block(BlockPlace::end_of(child.id), para("x"))
        .unwrap();
    s.delete_page(a.id).unwrap();
    assert!(s.page(child.id).is_err());
    assert!(s.block(blk.id).is_err());
    assert_eq!(s.page(b.id).unwrap().position, 0); // gap closed
}

#[test]
fn blocks_insert_in_order() {
    let mut s = store();
    let p = page(&mut s, "p", None);
    s.create_block(BlockPlace::end_of(p.id), para("one"))
        .unwrap();
    s.create_block(BlockPlace::end_of(p.id), para("three"))
        .unwrap();
    s.create_block(
        BlockPlace {
            position: Some(1),
            ..BlockPlace::end_of(p.id)
        },
        para("two"),
    )
    .unwrap();
    assert_eq!(texts(&s, p.id, None), ["one", "two", "three"]);
}

#[test]
fn nested_blocks_make_a_tree() {
    let mut s = store();
    let p = page(&mut s, "p", None);
    let toggle = s
        .create_block(
            BlockPlace::end_of(p.id),
            BlockContent::Toggle {
                text: RichText::plain("More"),
            },
        )
        .unwrap();
    let inside = BlockPlace {
        parent_block_id: Some(toggle.id),
        ..BlockPlace::end_of(p.id)
    };
    s.create_block(inside, para("hidden 1")).unwrap();
    s.create_block(inside, para("hidden 2")).unwrap();
    let tree = s.block_tree(p.id).unwrap();
    assert_eq!(tree.len(), 1);
    assert_eq!(tree[0].children.len(), 2);
    assert_eq!(tree[0].children[1].block.content.plain_text(), "hidden 2");
}

#[test]
fn some_blocks_cannot_hold_children() {
    let mut s = store();
    let p = page(&mut s, "p", None);
    let div = s
        .create_block(BlockPlace::end_of(p.id), BlockContent::Divider)
        .unwrap();
    let err = s
        .create_block(
            BlockPlace {
                parent_block_id: Some(div.id),
                ..BlockPlace::end_of(p.id)
            },
            para("x"),
        )
        .unwrap_err();
    assert!(matches!(
        err,
        StoreError::Invalid(CoreError::CannotHaveChildren { kind: "divider" })
    ));
}

#[test]
fn turn_into_checks_children() {
    let mut s = store();
    let p = page(&mut s, "p", None);
    let item = s
        .create_block(
            BlockPlace::end_of(p.id),
            BlockContent::BulletedListItem {
                text: RichText::plain("item"),
            },
        )
        .unwrap();
    // a block with no children can turn into anything
    let h = BlockContent::Heading {
        level: HeadingLevel::new(1).unwrap(),
        text: RichText::plain("item"),
    };
    assert_eq!(
        s.update_block(item.id, h).unwrap().content.kind(),
        "heading"
    );
    // turn it back and give it a child; now it cannot become a divider
    let li = BlockContent::BulletedListItem {
        text: RichText::plain("item"),
    };
    s.update_block(item.id, li).unwrap();
    s.create_block(
        BlockPlace {
            parent_block_id: Some(item.id),
            ..BlockPlace::end_of(p.id)
        },
        para("sub"),
    )
    .unwrap();
    assert!(s.update_block(item.id, BlockContent::Divider).is_err());
}

#[test]
fn move_block_indent_and_outdent() {
    let mut s = store();
    let p = page(&mut s, "p", None);
    let a = s.create_block(BlockPlace::end_of(p.id), para("a")).unwrap();
    let b = s.create_block(BlockPlace::end_of(p.id), para("b")).unwrap();
    s.create_block(BlockPlace::end_of(p.id), para("c")).unwrap();
    // indent b under a (what Tab does)
    let under_a = BlockPlace {
        parent_block_id: Some(a.id),
        ..BlockPlace::end_of(p.id)
    };
    s.move_block(b.id, under_a).unwrap();
    assert_eq!(texts(&s, p.id, None), ["a", "c"]);
    assert_eq!(texts(&s, p.id, Some(a.id)), ["b"]);
    // outdent it back right after a (what Shift+Tab does)
    s.move_block(
        b.id,
        BlockPlace {
            position: Some(1),
            ..BlockPlace::end_of(p.id)
        },
    )
    .unwrap();
    assert_eq!(texts(&s, p.id, None), ["a", "b", "c"]);
}

#[test]
fn block_cannot_move_inside_itself() {
    let mut s = store();
    let p = page(&mut s, "p", None);
    let a = s.create_block(BlockPlace::end_of(p.id), para("a")).unwrap();
    let b = s
        .create_block(
            BlockPlace {
                parent_block_id: Some(a.id),
                ..BlockPlace::end_of(p.id)
            },
            para("b"),
        )
        .unwrap();
    let into_b = BlockPlace {
        parent_block_id: Some(b.id),
        ..BlockPlace::end_of(p.id)
    };
    assert!(matches!(
        s.move_block(a.id, into_b),
        Err(StoreError::BadMove(_))
    ));
}

#[test]
fn move_block_to_another_page_takes_children() {
    let mut s = store();
    let p1 = page(&mut s, "p1", None);
    let p2 = page(&mut s, "p2", None);
    let a = s
        .create_block(BlockPlace::end_of(p1.id), para("a"))
        .unwrap();
    let child = s
        .create_block(
            BlockPlace {
                parent_block_id: Some(a.id),
                ..BlockPlace::end_of(p1.id)
            },
            para("child"),
        )
        .unwrap();
    s.move_block(a.id, BlockPlace::end_of(p2.id)).unwrap();
    assert!(s.blocks(p1.id).unwrap().is_empty());
    assert_eq!(s.block(child.id).unwrap().page_id, p2.id);
    assert_eq!(s.block_tree(p2.id).unwrap()[0].children.len(), 1);
}

#[test]
fn delete_block_closes_gap_and_takes_children() {
    let mut s = store();
    let p = page(&mut s, "p", None);
    let a = s.create_block(BlockPlace::end_of(p.id), para("a")).unwrap();
    s.create_block(BlockPlace::end_of(p.id), para("b")).unwrap();
    let child = s
        .create_block(
            BlockPlace {
                parent_block_id: Some(a.id),
                ..BlockPlace::end_of(p.id)
            },
            para("child"),
        )
        .unwrap();
    s.delete_block(a.id).unwrap();
    assert!(s.block(child.id).is_err());
    assert_eq!(texts(&s, p.id, None), ["b"]);
}

#[test]
fn templates_fill_a_page_and_keep_a_typed_title() {
    use quillo_core::template::{TemplateContext, meeting_notes};
    let ctx = TemplateContext {
        date: "2026-12-14".into(),
        time: "09:30".into(),
    };
    let t = meeting_notes(&ctx);
    let mut s = Store::in_memory().unwrap();

    // a new page from the template gets its title and every block
    let parent = s.create_page(NewPage::default()).unwrap();
    let page = s.create_page_from_template(Some(parent.id), &t).unwrap();
    assert_eq!(page.title, "Meeting notes 2026-12-14");
    assert_eq!(page.parent_id, Some(parent.id));
    let blocks = s.blocks(page.id).unwrap();
    assert_eq!(blocks.len(), t.all_blocks().len());
    assert_eq!(blocks[0].content.plain_text(), "Date: 2026-12-14");
    assert_eq!(blocks.last().unwrap().content.kind(), "to_do");
    let positions: Vec<i64> = blocks.iter().map(|b| b.position).collect();
    assert_eq!(positions, (0..blocks.len() as i64).collect::<Vec<_>>());

    // on a page with a typed title, the title stays and old blocks go
    let mine = s
        .create_page(NewPage {
            title: "Standup".into(),
            ..Default::default()
        })
        .unwrap();
    s.create_block(
        BlockPlace::end_of(mine.id),
        quillo_core::BlockKind::Paragraph.empty(),
    )
    .unwrap();
    let after = s.apply_template(mine.id, &t).unwrap();
    assert_eq!(after.title, "Standup");
    assert_eq!(s.blocks(mine.id).unwrap().len(), t.all_blocks().len());
}

#[test]
fn template_children_are_nested() {
    use quillo_core::{BlockKind, Template, TemplateBlock};
    let t = Template {
        key: "test",
        name: "Test",
        description: "",
        title: "T".into(),
        blocks: vec![
            TemplateBlock::text(BlockKind::Toggle, "More")
                .with_children(vec![TemplateBlock::text(BlockKind::Paragraph, "inside")]),
        ],
    };
    let mut s = Store::in_memory().unwrap();
    let page = s.create_page_from_template(None, &t).unwrap();
    let tree = s.block_tree(page.id).unwrap();
    assert_eq!(tree.len(), 1);
    assert_eq!(tree[0].children[0].block.content.plain_text(), "inside");
}

#[test]
fn due_items_and_sent_reminders() {
    use chrono::NaiveDate;
    use quillo_core::ReminderKind;
    let due = NaiveDate::from_ymd_opt(2026, 12, 14)
        .unwrap()
        .and_hms_opt(17, 0, 0)
        .unwrap();
    let mut s = store();
    let p = page(&mut s, "Standup", None);
    let todo = |text: &str, checked: bool, due| BlockContent::ToDo {
        text: RichText::plain(text),
        checked,
        due,
    };
    let open = s
        .create_block(
            BlockPlace::end_of(p.id),
            todo("Send the deck", false, Some(due)),
        )
        .unwrap();
    s.create_block(
        BlockPlace::end_of(p.id),
        todo("done already", true, Some(due)),
    )
    .unwrap();
    s.create_block(BlockPlace::end_of(p.id), todo("no date", false, None))
        .unwrap();

    let items = s.due_items().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].text, "Send the deck");
    assert_eq!(items[0].page_title, "Standup");
    assert_eq!(items[0].due, due);

    assert!(!s.reminder_sent(open.id, due, ReminderKind::Due).unwrap());
    s.mark_reminder_sent(open.id, due, ReminderKind::Due)
        .unwrap();
    s.mark_reminder_sent(open.id, due, ReminderKind::Due)
        .unwrap(); // twice is fine
    assert!(s.reminder_sent(open.id, due, ReminderKind::Due).unwrap());
    assert!(
        !s.reminder_sent(open.id, due, ReminderKind::HeadsUp)
            .unwrap()
    );
    // a new due time is a new reminder
    let later = due + chrono::Duration::hours(1);
    assert!(!s.reminder_sent(open.id, later, ReminderKind::Due).unwrap());
    // deleting the block forgets its reminders
    s.delete_block(open.id).unwrap();
    assert!(s.due_items().unwrap().is_empty());
}

#[test]
fn version_1_files_are_upgraded() {
    let dir = std::env::temp_dir().join(format!("quillo-v1-{}", quillo_core::new_id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("old.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(include_str!("schema.sql")).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
    }
    let s = Store::open(&path).unwrap();
    assert!(s.due_items().unwrap().is_empty());
    let v: i64 = s
        .conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(v, 3);
    drop(s);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn repeating_reminders_remember_snooze_and_stop() {
    use chrono::NaiveDate;
    use quillo_core::RepeatState;
    let at = |h, m| {
        NaiveDate::from_ymd_opt(2026, 12, 14)
            .unwrap()
            .and_hms_opt(h, m, 0)
            .unwrap()
    };
    let mut s = store();
    let p = page(&mut s, "Standup", None);
    let b = s
        .create_block(
            BlockPlace::end_of(p.id),
            BlockContent::ToDo {
                text: RichText::plain("Send the deck"),
                checked: false,
                due: Some(at(17, 0)),
            },
        )
        .unwrap();
    let due = at(17, 0);
    assert_eq!(s.repeat_state(b.id, due).unwrap(), RepeatState::default());
    s.mark_reminded(b.id, due, at(17, 0)).unwrap();
    s.mark_reminded(b.id, due, at(17, 1)).unwrap();
    s.snooze_reminder(b.id, due, at(17, 11)).unwrap();
    assert_eq!(
        s.repeat_state(b.id, due).unwrap(),
        RepeatState {
            last_at: Some(at(17, 1)),
            quiet_until: Some(at(17, 11)),
            stopped: false
        }
    );
    s.stop_repeating(b.id, due).unwrap();
    assert!(s.repeat_state(b.id, due).unwrap().stopped);
    // a new due time starts fresh
    assert_eq!(
        s.repeat_state(b.id, at(18, 0)).unwrap(),
        RepeatState::default()
    );
    // and deleting the block takes its rows with it
    s.delete_block(b.id).unwrap();
    assert_eq!(s.repeat_state(b.id, due).unwrap(), RepeatState::default());
}
