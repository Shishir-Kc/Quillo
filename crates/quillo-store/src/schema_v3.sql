-- Version 3: due to-dos remind again every minute until they are dealt with.
-- One row per to-do and due time: when it last reminded, when a snooze ends,
-- and whether it was stopped (opened from a notification). A row goes when
-- its block is deleted.
CREATE TABLE reminder_repeat (
    block_id     TEXT NOT NULL REFERENCES blocks(id) ON DELETE CASCADE,
    due          TEXT NOT NULL,
    last_at      TEXT,
    quiet_until  TEXT,
    stopped      INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (block_id, due)
);
