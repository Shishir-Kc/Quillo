//! The pages made on the very first start, so the app opens on something
//! that shows how it works.

use quillo_core::{BlockContent, BlockKind, RichText};
use quillo_store::{BlockPlace, NewPage, Store, StoreResult};

pub(crate) fn create(store: &mut Store) -> StoreResult<()> {
    let welcome = store.create_page(NewPage {
        title: "Welcome to Quillo".into(),
        ..Default::default()
    })?;
    let at = BlockPlace::end_of(welcome.id);
    let add = |store: &mut Store, kind: BlockKind, text: &str| {
        store.create_block(at, kind.with_text(RichText::plain(text)))
    };
    add(
        store,
        BlockKind::Paragraph,
        "Quillo is a page-and-block notes app. Everything you type is saved as you go.",
    )?;
    add(store, BlockKind::Heading2, "Blocks")?;
    add(
        store,
        BlockKind::BulletedList,
        "Start a line with # for a heading, - for a list, [] for a to-do, > for a toggle, \" for a quote, ``` for code, --- for a divider.",
    )?;
    add(
        store,
        BlockKind::BulletedList,
        "Enter makes a new block, Tab nests it, Shift+Tab moves it back out.",
    )?;
    add(
        store,
        BlockKind::BulletedList,
        "Hover a block for + (add below) and the grip (turn into, delete).",
    )?;
    add(store, BlockKind::ToDo, "Tick me")?;
    let toggle = add(store, BlockKind::Toggle, "Click the arrow to open me")?;
    store.create_block(
        BlockPlace {
            parent_block_id: Some(toggle.id),
            ..at
        },
        BlockKind::Paragraph.with_text(RichText::plain("Hidden until the toggle opens.")),
    )?;
    store.create_block(at, BlockContent::Divider)?;
    add(store, BlockKind::Heading2, "Pages")?;
    add(
        store,
        BlockKind::Paragraph,
        "Pages nest inside pages. Drag a page onto another in the sidebar, or press Ctrl+Shift+N for a page inside this one.",
    )?;
    add(store, BlockKind::Heading2, "Templates")?;
    add(
        store,
        BlockKind::Paragraph,
        "Start meeting notes and other ready-made pages from the template button at the top of the sidebar, or pick one on any blank page.",
    )?;
    add(store, BlockKind::Heading2, "Reminders")?;
    add(
        store,
        BlockKind::Paragraph,
        "Give a to-do a due date with the clock at the end of its line: type tomorrow 9am, fri 5pm or in 2h. Quillo reminds you 10 minutes before and when it's due. The bell at the top of the sidebar turns reminders off or picks a model to word them.",
    )?;
    store.create_block(
        at,
        BlockContent::Code {
            code: "fn main() {\n    println!(\"hello, Quillo\");\n}".into(),
            language: Some("rust".into()),
        },
    )?;
    add(
        store,
        BlockKind::Quote,
        "Looks like Notefy, works like Notion.",
    )?;

    let nested = store.create_page(NewPage {
        parent_id: Some(welcome.id),
        title: "A page inside a page".into(),
        ..Default::default()
    })?;
    store.create_block(
        BlockPlace::end_of(nested.id),
        BlockKind::Paragraph.with_text(RichText::plain("Find me in the sidebar under Welcome.")),
    )?;
    Ok(())
}
