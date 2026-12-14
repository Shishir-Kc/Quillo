//! # quillo-store
//!
//! Keeps Quillo's pages and blocks in one local SQLite file, like Notefy keeps
//! notes in a folder. Every change is saved straight away, inside a
//! transaction, so a crash never leaves half a move behind.
//!
//! ## Ordering
//!
//! Siblings (pages with the same parent, or blocks with the same parent on the
//! same page) are numbered 0, 1, 2… by `position`. Inserting at position 1
//! pushes the old 1, 2… down by one; removing closes the gap. Positions are
//! always clamped into range, so asking for position 99 means "at the end".

mod error;

pub use error::{StoreError, StoreResult};

use chrono::{DateTime, Utc};
use quillo_core::{
    Block, BlockContent, BlockNode, CoreError, DueItem, Id, Page, PageDetail, ReminderKind,
    RepeatState, Template, TemplateBlock, new_id, page::validate_title,
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use std::path::Path;

/// The schema version this code writes. Bump it and add a step to
/// `migrate` when the tables change.
const SCHEMA_VERSION: i64 = 3;

/// What to create a page with.
#[derive(Debug, Clone, Default)]
pub struct NewPage {
    /// The page to put it in, or `None` for the top level.
    pub parent_id: Option<Id>,
    pub title: String,
    pub icon: Option<String>,
    /// Where among its siblings; `None` puts it at the end.
    pub position: Option<i64>,
}

/// Where to put a block: on which page, under which block, at which position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockPlace {
    pub page_id: Id,
    /// The block to nest under, or `None` to sit directly on the page.
    pub parent_block_id: Option<Id>,
    /// Where among its siblings; `None` puts it at the end.
    pub position: Option<i64>,
}

impl BlockPlace {
    /// At the end of the page, not nested.
    pub fn end_of(page_id: Id) -> Self {
        Self {
            page_id,
            parent_block_id: None,
            position: None,
        }
    }
}

/// An open Quillo database.
pub struct Store {
    conn: Connection,
}

impl Store {
    /// Open (or create) the database file at `path`.
    pub fn open(path: impl AsRef<Path>) -> StoreResult<Self> {
        let conn = Connection::open(path)?;
        // WAL keeps writes fast and safe; NORMAL sync is the usual pairing.
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        Self::setup(conn)
    }

    /// A database that lives only in memory. Used by tests.
    pub fn in_memory() -> StoreResult<Self> {
        Self::setup(Connection::open_in_memory()?)
    }

    fn setup(conn: Connection) -> StoreResult<Self> {
        // SQLite leaves foreign keys (and so ON DELETE CASCADE) off unless asked.
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let mut store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    /// Bring the tables up to `SCHEMA_VERSION`. SQLite's `user_version`
    /// remembers which version the file is at.
    fn migrate(&mut self) -> StoreResult<()> {
        let version: i64 = self
            .conn
            .pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(StoreError::TooNew(version));
        }
        let tx = self.conn.transaction()?;
        if version < 1 {
            tx.execute_batch(include_str!("schema.sql"))?;
        }
        if version < 2 {
            tx.execute_batch(include_str!("schema_v2.sql"))?;
        }
        if version < 3 {
            tx.execute_batch(include_str!("schema_v3.sql"))?;
        }
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        tx.commit()?;
        Ok(())
    }

    // ----------------------------------------------------------------- pages

    /// Make a new page.
    pub fn create_page(&mut self, new: NewPage) -> StoreResult<Page> {
        validate_title(&new.title)?;
        let tx = self.conn.transaction()?;
        if let Some(parent) = new.parent_id {
            get_page(&tx, parent)?; // must exist
        }
        let position = insert_slot_page(&tx, new.parent_id, None, new.position)?;
        let now = Utc::now();
        let page = Page {
            id: new_id(),
            parent_id: new.parent_id,
            title: new.title,
            icon: new.icon,
            position,
            created_at: now,
            updated_at: now,
        };
        tx.execute(
            "INSERT INTO pages (id, parent_id, title, icon, position, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                page.id.to_string(),
                page.parent_id.map(|p| p.to_string()),
                page.title,
                page.icon,
                page.position,
                ts(now),
                ts(now),
            ],
        )?;
        tx.commit()?;
        Ok(page)
    }

    /// One page by id.
    pub fn page(&self, id: Id) -> StoreResult<Page> {
        get_page(&self.conn, id)
    }

    /// Every page, siblings in order. The sidebar builds its tree from this.
    pub fn all_pages(&self) -> StoreResult<Vec<Page>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {PAGE_COLS} FROM pages ORDER BY parent_id, position"
        ))?;
        let rows = stmt.query_map([], page_row)?;
        rows.map(|r| r?).collect()
    }

    /// The pages directly inside `parent` (`None` = top level), in order.
    pub fn subpages(&self, parent: Option<Id>) -> StoreResult<Vec<Page>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {PAGE_COLS} FROM pages WHERE parent_id IS ?1 ORDER BY position"
        ))?;
        let rows = stmt.query_map([parent.map(|p| p.to_string())], page_row)?;
        rows.map(|r| r?).collect()
    }

    /// The pages above `id`, top level first, ending with the page itself.
    /// This is the breadcrumb shown above a page.
    pub fn page_path(&self, id: Id) -> StoreResult<Vec<Page>> {
        let mut path = vec![self.page(id)?];
        while let Some(parent) = path.last().and_then(|p| p.parent_id) {
            path.push(self.page(parent)?);
        }
        path.reverse();
        Ok(path)
    }

    /// Change a page's title.
    pub fn rename_page(&mut self, id: Id, title: &str) -> StoreResult<Page> {
        validate_title(title)?;
        let n = self.conn.execute(
            "UPDATE pages SET title = ?2, updated_at = ?3 WHERE id = ?1",
            params![id.to_string(), title, ts(Utc::now())],
        )?;
        if n == 0 {
            return Err(not_found("page", id));
        }
        self.page(id)
    }

    /// Change or clear a page's icon text.
    pub fn set_page_icon(&mut self, id: Id, icon: Option<&str>) -> StoreResult<Page> {
        let n = self.conn.execute(
            "UPDATE pages SET icon = ?2, updated_at = ?3 WHERE id = ?1",
            params![id.to_string(), icon, ts(Utc::now())],
        )?;
        if n == 0 {
            return Err(not_found("page", id));
        }
        self.page(id)
    }

    /// Move a page into `parent` (`None` = top level) at `position`
    /// (`None` = at the end). Its subpages and blocks come with it.
    pub fn move_page(
        &mut self,
        id: Id,
        parent: Option<Id>,
        position: Option<i64>,
    ) -> StoreResult<Page> {
        let tx = self.conn.transaction()?;
        let page = get_page(&tx, id)?;
        if let Some(target) = parent {
            get_page(&tx, target)?;
            if page_chain(&tx, target)?.contains(&id) {
                return Err(StoreError::BadMove(
                    "a page cannot be moved inside itself or one of its subpages".into(),
                ));
            }
        }
        // Take it out of its old place, then insert it in the new one.
        close_gap_page(&tx, page.parent_id, page.position, id)?;
        let position = insert_slot_page(&tx, parent, Some(id), position)?;
        tx.execute(
            "UPDATE pages SET parent_id = ?2, position = ?3, updated_at = ?4 WHERE id = ?1",
            params![
                id.to_string(),
                parent.map(|p| p.to_string()),
                position,
                ts(Utc::now())
            ],
        )?;
        let page = get_page(&tx, id)?;
        tx.commit()?;
        Ok(page)
    }

    /// Delete a page with everything inside it.
    pub fn delete_page(&mut self, id: Id) -> StoreResult<()> {
        let tx = self.conn.transaction()?;
        let page = get_page(&tx, id)?;
        tx.execute("DELETE FROM pages WHERE id = ?1", [id.to_string()])?;
        close_gap_page(&tx, page.parent_id, page.position, id)?;
        tx.commit()?;
        Ok(())
    }

    /// A page with its subpages and its block tree: all a screen needs.
    pub fn page_detail(&self, id: Id) -> StoreResult<PageDetail> {
        Ok(PageDetail {
            page: self.page(id)?,
            subpages: self.subpages(Some(id))?,
            blocks: self.block_tree(id)?,
        })
    }

    // ---------------------------------------------------------------- blocks

    /// Add a block at `place`.
    pub fn create_block(&mut self, place: BlockPlace, content: BlockContent) -> StoreResult<Block> {
        let tx = self.conn.transaction()?;
        let block = insert_block(&tx, place, content)?;
        touch_page(&tx, place.page_id)?;
        tx.commit()?;
        Ok(block)
    }

    /// Fill a page from a template, all in one transaction: the page's blocks
    /// are replaced by the template's, and an empty title takes the
    /// template's title (a title you already typed is kept).
    pub fn apply_template(&mut self, page_id: Id, template: &Template) -> StoreResult<Page> {
        fn add(
            tx: &Transaction,
            page_id: Id,
            parent: Option<Id>,
            blocks: &[TemplateBlock],
        ) -> StoreResult<()> {
            for b in blocks {
                let place = BlockPlace {
                    page_id,
                    parent_block_id: parent,
                    position: None,
                };
                let block = insert_block(tx, place, b.content.clone())?;
                add(tx, page_id, Some(block.id), &b.children)?;
            }
            Ok(())
        }
        validate_title(&template.title)?;
        let tx = self.conn.transaction()?;
        let page = get_page(&tx, page_id)?;
        tx.execute(
            "DELETE FROM blocks WHERE page_id = ?1",
            [page_id.to_string()],
        )?;
        add(&tx, page_id, None, &template.blocks)?;
        if page.title.trim().is_empty() {
            tx.execute(
                "UPDATE pages SET title = ?2 WHERE id = ?1",
                params![page_id.to_string(), template.title],
            )?;
        }
        touch_page(&tx, page_id)?;
        tx.commit()?;
        self.page(page_id)
    }

    /// Make a new page (see [`Store::create_page`]) already filled from a
    /// template.
    pub fn create_page_from_template(
        &mut self,
        parent_id: Option<Id>,
        template: &Template,
    ) -> StoreResult<Page> {
        let page = self.create_page(NewPage {
            parent_id,
            ..Default::default()
        })?;
        self.apply_template(page.id, template)
    }

    // ------------------------------------------------------------- reminders

    /// Every unticked to-do that has a due date, with its page's title.
    pub fn due_items(&self) -> StoreResult<Vec<DueItem>> {
        let mut stmt = self.conn.prepare(
            "SELECT b.id, b.page_id, p.title, b.content
               FROM blocks b JOIN pages p ON p.id = b.page_id
              WHERE b.kind = 'to_do'",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, page_id, page_title, json) = row?;
            let content: BlockContent = serde_json::from_str(&json)
                .map_err(|e| StoreError::Corrupt(format!("block {id}: {e}")))?;
            if let BlockContent::ToDo {
                text,
                checked: false,
                due: Some(due),
            } = content
            {
                out.push(DueItem {
                    block_id: parse_id(&id)?,
                    page_id: parse_id(&page_id)?,
                    page_title,
                    text: text.to_plain_string(),
                    due,
                });
            }
        }
        out.sort_by_key(|i| i.due);
        Ok(out)
    }

    /// Whether this reminder already went out.
    pub fn reminder_sent(
        &self,
        block_id: Id,
        due: chrono::NaiveDateTime,
        kind: ReminderKind,
    ) -> StoreResult<bool> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM reminders_sent WHERE block_id = ?1 AND due = ?2 AND kind = ?3",
            params![block_id.to_string(), due_key(due), kind.as_str()],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    /// Remember that this reminder went out.
    pub fn mark_reminder_sent(
        &mut self,
        block_id: Id,
        due: chrono::NaiveDateTime,
        kind: ReminderKind,
    ) -> StoreResult<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO reminders_sent (block_id, due, kind, sent_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                block_id.to_string(),
                due_key(due),
                kind.as_str(),
                ts(Utc::now())
            ],
        )?;
        Ok(())
    }

    /// Where this to-do's repeating reminder stands.
    pub fn repeat_state(
        &self,
        block_id: Id,
        due: chrono::NaiveDateTime,
    ) -> StoreResult<RepeatState> {
        let row = self
            .conn
            .query_row(
                "SELECT last_at, quiet_until, stopped FROM reminder_repeat
                  WHERE block_id = ?1 AND due = ?2",
                params![block_id.to_string(), due_key(due)],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, bool>(2)?,
                    ))
                },
            )
            .optional()?;
        let Some((last, quiet, stopped)) = row else {
            return Ok(RepeatState::default());
        };
        Ok(RepeatState {
            last_at: last.as_deref().map(parse_due_key).transpose()?,
            quiet_until: quiet.as_deref().map(parse_due_key).transpose()?,
            stopped,
        })
    }

    /// Remember that this to-do just reminded (the due reminder or a repeat).
    pub fn mark_reminded(
        &mut self,
        block_id: Id,
        due: chrono::NaiveDateTime,
        at: chrono::NaiveDateTime,
    ) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO reminder_repeat (block_id, due, last_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (block_id, due) DO UPDATE SET last_at = excluded.last_at",
            params![block_id.to_string(), due_key(due), due_key(at)],
        )?;
        Ok(())
    }

    /// Keep this to-do quiet until `until`.
    pub fn snooze_reminder(
        &mut self,
        block_id: Id,
        due: chrono::NaiveDateTime,
        until: chrono::NaiveDateTime,
    ) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO reminder_repeat (block_id, due, quiet_until) VALUES (?1, ?2, ?3)
             ON CONFLICT (block_id, due) DO UPDATE SET quiet_until = excluded.quiet_until",
            params![block_id.to_string(), due_key(due), due_key(until)],
        )?;
        Ok(())
    }

    /// No more repeats for this to-do at this due time. Moving the date
    /// starts reminders again.
    pub fn stop_repeating(&mut self, block_id: Id, due: chrono::NaiveDateTime) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO reminder_repeat (block_id, due, stopped) VALUES (?1, ?2, 1)
             ON CONFLICT (block_id, due) DO UPDATE SET stopped = 1",
            params![block_id.to_string(), due_key(due)],
        )?;
        Ok(())
    }

    /// One block by id.
    pub fn block(&self, id: Id) -> StoreResult<Block> {
        get_block(&self.conn, id)
    }

    /// All of a page's blocks as a flat list (parents before positions).
    pub fn blocks(&self, page_id: Id) -> StoreResult<Vec<Block>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {BLOCK_COLS} FROM blocks WHERE page_id = ?1
             ORDER BY parent_block_id, position"
        ))?;
        let rows = stmt.query_map([page_id.to_string()], block_row)?;
        rows.map(|r| r?).collect()
    }

    /// A page's blocks as a tree, ready to draw.
    pub fn block_tree(&self, page_id: Id) -> StoreResult<Vec<BlockNode>> {
        Ok(BlockNode::build_tree(self.blocks(page_id)?))
    }

    /// Replace what a block holds. This is also "turn into": the new content
    /// may be another kind, as long as that kind may hold the block's children.
    pub fn update_block(&mut self, id: Id, content: BlockContent) -> StoreResult<Block> {
        let tx = self.conn.transaction()?;
        let block = get_block(&tx, id)?;
        if !content.can_have_children() && has_children(&tx, id)? {
            return Err(CoreError::CannotHaveChildren {
                kind: content.kind(),
            }
            .into());
        }
        tx.execute(
            "UPDATE blocks SET kind = ?2, content = ?3, updated_at = ?4 WHERE id = ?1",
            params![
                id.to_string(),
                content.kind(),
                to_json(&content),
                ts(Utc::now())
            ],
        )?;
        touch_page(&tx, block.page_id)?;
        let block = get_block(&tx, id)?;
        tx.commit()?;
        Ok(block)
    }

    /// Move a block (with its children) to `place`, possibly on another page.
    pub fn move_block(&mut self, id: Id, place: BlockPlace) -> StoreResult<Block> {
        let tx = self.conn.transaction()?;
        let block = get_block(&tx, id)?;
        check_block_parent(&tx, place, Some(id))?;

        close_gap_block(
            &tx,
            block.page_id,
            block.parent_block_id,
            block.position,
            id,
        )?;
        let position = insert_slot_block(&tx, place, Some(id))?;
        tx.execute(
            "UPDATE blocks SET parent_block_id = ?2, position = ?3, updated_at = ?4
             WHERE id = ?1",
            params![
                id.to_string(),
                place.parent_block_id.map(|p| p.to_string()),
                position,
                ts(Utc::now())
            ],
        )?;
        if place.page_id != block.page_id {
            // The block and every block under it now belong to the new page.
            tx.execute(
                "WITH RECURSIVE sub(id) AS (
                     SELECT ?1
                     UNION ALL
                     SELECT b.id FROM blocks b JOIN sub ON b.parent_block_id = sub.id
                 )
                 UPDATE blocks SET page_id = ?2 WHERE id IN (SELECT id FROM sub)",
                params![id.to_string(), place.page_id.to_string()],
            )?;
            touch_page(&tx, block.page_id)?;
        }
        touch_page(&tx, place.page_id)?;
        let block = get_block(&tx, id)?;
        tx.commit()?;
        Ok(block)
    }

    /// Delete a block and the blocks nested under it.
    pub fn delete_block(&mut self, id: Id) -> StoreResult<()> {
        let tx = self.conn.transaction()?;
        let block = get_block(&tx, id)?;
        tx.execute("DELETE FROM blocks WHERE id = ?1", [id.to_string()])?;
        close_gap_block(
            &tx,
            block.page_id,
            block.parent_block_id,
            block.position,
            id,
        )?;
        touch_page(&tx, block.page_id)?;
        tx.commit()?;
        Ok(())
    }
}

// --------------------------------------------------------------- helpers

const PAGE_COLS: &str = "id, parent_id, title, icon, position, created_at, updated_at";
const BLOCK_COLS: &str = "id, page_id, parent_block_id, position, content, created_at, updated_at";

/// Insert one block at `place` (checked like any other block) and return it.
fn insert_block(tx: &Transaction, place: BlockPlace, content: BlockContent) -> StoreResult<Block> {
    check_block_parent(tx, place, None)?;
    let position = insert_slot_block(tx, place, None)?;
    let now = Utc::now();
    let block = Block {
        id: new_id(),
        page_id: place.page_id,
        parent_block_id: place.parent_block_id,
        position,
        content,
        created_at: now,
        updated_at: now,
    };
    tx.execute(
        "INSERT INTO blocks
           (id, page_id, parent_block_id, position, kind, content, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            block.id.to_string(),
            block.page_id.to_string(),
            block.parent_block_id.map(|p| p.to_string()),
            block.position,
            block.content.kind(),
            to_json(&block.content),
            ts(now),
            ts(now),
        ],
    )?;
    Ok(block)
}

/// How a due time is written in `reminders_sent`.
fn parse_due_key(s: &str) -> StoreResult<chrono::NaiveDateTime> {
    chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S")
        .map_err(|e| StoreError::Corrupt(format!("reminder time {s}: {e}")))
}

fn due_key(due: chrono::NaiveDateTime) -> String {
    due.format("%Y-%m-%dT%H:%M:%S").to_string()
}

fn not_found(what: &'static str, id: Id) -> StoreError {
    StoreError::NotFound { what, id }
}

/// Timestamps are stored as RFC 3339 text, like "2026-12-14T05:30:00.123Z".
fn ts(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn parse_ts(s: &str) -> StoreResult<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|_| StoreError::Corrupt(format!("bad timestamp '{s}'")))
}

fn parse_id(s: &str) -> StoreResult<Id> {
    s.parse()
        .map_err(|_| StoreError::Corrupt(format!("bad id '{s}'")))
}

fn parse_opt_id(s: Option<String>) -> StoreResult<Option<Id>> {
    s.as_deref().map(parse_id).transpose()
}

fn to_json(content: &BlockContent) -> String {
    serde_json::to_string(content).expect("block content always serializes")
}

/// Read one `pages` row. The outer `Result` is SQLite's, the inner one ours.
fn page_row(r: &Row) -> rusqlite::Result<StoreResult<Page>> {
    let id: String = r.get(0)?;
    let parent: Option<String> = r.get(1)?;
    let title: String = r.get(2)?;
    let icon: Option<String> = r.get(3)?;
    let position: i64 = r.get(4)?;
    let created: String = r.get(5)?;
    let updated: String = r.get(6)?;
    Ok((|| {
        Ok(Page {
            id: parse_id(&id)?,
            parent_id: parse_opt_id(parent)?,
            title,
            icon,
            position,
            created_at: parse_ts(&created)?,
            updated_at: parse_ts(&updated)?,
        })
    })())
}

fn block_row(r: &Row) -> rusqlite::Result<StoreResult<Block>> {
    let id: String = r.get(0)?;
    let page: String = r.get(1)?;
    let parent: Option<String> = r.get(2)?;
    let position: i64 = r.get(3)?;
    let content: String = r.get(4)?;
    let created: String = r.get(5)?;
    let updated: String = r.get(6)?;
    Ok((|| {
        Ok(Block {
            content: serde_json::from_str(&content)
                .map_err(|e| StoreError::Corrupt(format!("block {id}: {e}")))?,
            id: parse_id(&id)?,
            page_id: parse_id(&page)?,
            parent_block_id: parse_opt_id(parent)?,
            position,
            created_at: parse_ts(&created)?,
            updated_at: parse_ts(&updated)?,
        })
    })())
}

fn get_page(conn: &Connection, id: Id) -> StoreResult<Page> {
    conn.query_row(
        &format!("SELECT {PAGE_COLS} FROM pages WHERE id = ?1"),
        [id.to_string()],
        page_row,
    )
    .optional()?
    .ok_or(not_found("page", id))?
}

fn get_block(conn: &Connection, id: Id) -> StoreResult<Block> {
    conn.query_row(
        &format!("SELECT {BLOCK_COLS} FROM blocks WHERE id = ?1"),
        [id.to_string()],
        block_row,
    )
    .optional()?
    .ok_or(not_found("block", id))?
}

/// `id` and every page above it.
fn page_chain(conn: &Connection, id: Id) -> StoreResult<Vec<Id>> {
    let mut stmt = conn.prepare(
        "WITH RECURSIVE chain(id, parent_id) AS (
             SELECT id, parent_id FROM pages WHERE id = ?1
             UNION ALL
             SELECT p.id, p.parent_id FROM pages p JOIN chain c ON p.id = c.parent_id
         )
         SELECT id FROM chain",
    )?;
    let ids = stmt.query_map([id.to_string()], |r| r.get::<_, String>(0))?;
    ids.map(|s| parse_id(&s?)).collect()
}

/// `id` and every block above it.
fn block_chain(conn: &Connection, id: Id) -> StoreResult<Vec<Id>> {
    let mut stmt = conn.prepare(
        "WITH RECURSIVE chain(id, parent_block_id) AS (
             SELECT id, parent_block_id FROM blocks WHERE id = ?1
             UNION ALL
             SELECT b.id, b.parent_block_id FROM blocks b JOIN chain c ON b.id = c.parent_block_id
         )
         SELECT id FROM chain",
    )?;
    let ids = stmt.query_map([id.to_string()], |r| r.get::<_, String>(0))?;
    ids.map(|s| parse_id(&s?)).collect()
}

fn has_children(conn: &Connection, id: Id) -> StoreResult<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM blocks WHERE parent_block_id = ?1 LIMIT 1",
            [id.to_string()],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Check that `place` is a valid home for a block (`moving` = the block being
/// moved, which must not end up inside itself).
fn check_block_parent(conn: &Connection, place: BlockPlace, moving: Option<Id>) -> StoreResult<()> {
    get_page(conn, place.page_id)?;
    let Some(parent_id) = place.parent_block_id else {
        return Ok(());
    };
    let parent = get_block(conn, parent_id)?;
    if parent.page_id != place.page_id {
        return Err(StoreError::BadMove(
            "the parent block is on a different page".into(),
        ));
    }
    parent.content.ensure_can_have_children()?;
    if let Some(id) = moving
        && block_chain(conn, parent_id)?.contains(&id)
    {
        return Err(StoreError::BadMove(
            "a block cannot be moved inside itself".into(),
        ));
    }
    Ok(())
}

/// Make room for a page among `parent`'s children and return its position.
/// `skip` is a page that is being moved and does not count as a sibling.
fn insert_slot_page(
    tx: &Transaction,
    parent: Option<Id>,
    skip: Option<Id>,
    want: Option<i64>,
) -> StoreResult<i64> {
    let parent = parent.map(|p| p.to_string());
    let skip = skip.map(|s| s.to_string());
    let count: i64 = tx.query_row(
        "SELECT COUNT(*) FROM pages WHERE parent_id IS ?1 AND id IS NOT ?2",
        params![parent, skip],
        |r| r.get(0),
    )?;
    let pos = want.unwrap_or(count).clamp(0, count);
    tx.execute(
        "UPDATE pages SET position = position + 1
         WHERE parent_id IS ?1 AND id IS NOT ?2 AND position >= ?3",
        params![parent, skip, pos],
    )?;
    Ok(pos)
}

/// Close the hole a page left at `position` among `parent`'s children.
fn close_gap_page(
    tx: &Transaction,
    parent: Option<Id>,
    position: i64,
    gone: Id,
) -> StoreResult<()> {
    tx.execute(
        "UPDATE pages SET position = position - 1
         WHERE parent_id IS ?1 AND id IS NOT ?2 AND position > ?3",
        params![parent.map(|p| p.to_string()), gone.to_string(), position],
    )?;
    Ok(())
}

fn insert_slot_block(tx: &Transaction, place: BlockPlace, skip: Option<Id>) -> StoreResult<i64> {
    let page = place.page_id.to_string();
    let parent = place.parent_block_id.map(|p| p.to_string());
    let skip = skip.map(|s| s.to_string());
    let count: i64 = tx.query_row(
        "SELECT COUNT(*) FROM blocks
         WHERE page_id = ?1 AND parent_block_id IS ?2 AND id IS NOT ?3",
        params![page, parent, skip],
        |r| r.get(0),
    )?;
    let pos = place.position.unwrap_or(count).clamp(0, count);
    tx.execute(
        "UPDATE blocks SET position = position + 1
         WHERE page_id = ?1 AND parent_block_id IS ?2 AND id IS NOT ?3 AND position >= ?4",
        params![page, parent, skip, pos],
    )?;
    Ok(pos)
}

fn close_gap_block(
    tx: &Transaction,
    page: Id,
    parent: Option<Id>,
    position: i64,
    gone: Id,
) -> StoreResult<()> {
    tx.execute(
        "UPDATE blocks SET position = position - 1
         WHERE page_id = ?1 AND parent_block_id IS ?2 AND id IS NOT ?3 AND position > ?4",
        params![
            page.to_string(),
            parent.map(|p| p.to_string()),
            gone.to_string(),
            position
        ],
    )?;
    Ok(())
}

/// Mark a page as changed (its blocks changed).
fn touch_page(tx: &Transaction, page: Id) -> StoreResult<()> {
    tx.execute(
        "UPDATE pages SET updated_at = ?2 WHERE id = ?1",
        params![page.to_string(), ts(Utc::now())],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
