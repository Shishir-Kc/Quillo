-- Quillo's database schema, version 1.
--
-- Pages: a page sits at the top level (parent_id IS NULL) or inside another
-- page. Deleting a page also deletes the pages and blocks inside it
-- (ON DELETE CASCADE).
CREATE TABLE pages (
    id          TEXT PRIMARY KEY NOT NULL,
    parent_id   TEXT REFERENCES pages(id) ON DELETE CASCADE,
    title       TEXT NOT NULL DEFAULT '',
    icon        TEXT,
    position    INTEGER NOT NULL,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE INDEX idx_pages_parent_position ON pages(parent_id, position);

-- Blocks: each belongs to a page, and may be nested under another block
-- (parent_block_id), which is how toggles and indented lists work.
-- `kind` repeats the block type from `content` so we can query by type
-- without reading JSON. `content` is the block's JSON (see quillo-core).
CREATE TABLE blocks (
    id               TEXT PRIMARY KEY NOT NULL,
    page_id          TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    parent_block_id  TEXT REFERENCES blocks(id) ON DELETE CASCADE,
    position         INTEGER NOT NULL,
    kind             TEXT NOT NULL,
    content          TEXT NOT NULL,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL
);

CREATE INDEX idx_blocks_page_parent_position ON blocks(page_id, parent_block_id, position);
CREATE INDEX idx_blocks_parent ON blocks(parent_block_id);
