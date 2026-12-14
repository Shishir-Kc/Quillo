-- Version 2: remember which reminders went out, so a reminder is never sent
-- twice (not even after a restart). A row goes when its block is deleted.
CREATE TABLE reminders_sent (
    block_id  TEXT NOT NULL REFERENCES blocks(id) ON DELETE CASCADE,
    due       TEXT NOT NULL,
    kind      TEXT NOT NULL,
    sent_at   TEXT NOT NULL,
    PRIMARY KEY (block_id, due, kind)
);
