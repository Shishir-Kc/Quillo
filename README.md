# Quillo

A Notion-style notes app in Rust: pages inside pages, and pages made of blocks
(text, headings, lists, to-dos, toggles, quotes, code, dividers). It is a
desktop app built with [egui](https://github.com/emilk/egui) (eframe 0.37), and
it looks like [Notefy](https://github.com/Shishir-Kc/notefy): same palette,
same JetBrains Mono Nerd Font, same sidebar and icon buttons.

Everything is kept in one local SQLite file and saved as you type.

## Run it

```sh
cargo run --release -p quillo                 # opens the default database
cargo run --release -p quillo -- notes.db     # or a database file of your choice
cargo test --workspace                        # all tests (no window needed)
cargo clippy --workspace --all-targets        # keep it warning-free
cargo fmt                                     # format before committing
```

The default database lives at:

- Linux: `~/.local/share/quillo/quillo.db` (or `$XDG_DATA_HOME/quillo/`)
- Windows: `%APPDATA%\Quillo\quillo.db`
- macOS: `~/Library/Application Support/Quillo/quillo.db`

The first start makes a "Welcome to Quillo" page that shows the keys.

## Using it

| Do this | To get |
|---|---|
| `Ctrl+N` | a new top-level page |
| `Ctrl+Shift+N` | a new page inside the open one |
| `Ctrl+\` | hide or show the sidebar |
| Drag a page onto another in the sidebar | nest it there (drop on empty space for the top level) |
| Right-click a page in the sidebar | new page inside, move to top level, delete |
| `Enter` in a block | split it; lists and to-dos carry on |
| `Tab` / `Shift+Tab` | nest the block under the one above / move it back out |
| `Backspace` at the start | turn a styled block back into text, then join it with the block above |
| `↑` / `↓` on the first / last line | move to the block above / below |
| `Ctrl+Enter` in a code block | leave it (plain `Enter` is a new line in code) |
| Hover a block | `+` adds a block below, the grip opens Turn into and Delete |

### Templates

Quillo leans toward getting work done, not only keeping notes, so it has
templates: ready-made pages you fill in.

- The second button at the top of the sidebar makes a new page from a template.
- Right-click a page, then **New from template inside**, to put one under it.
- Any blank page lists the templates under **Start with a template**.

**Meeting notes** fills in today's date and the time, then gives you
Attendees, Agenda, Notes, Decisions and Action items (as to-dos you can tick).

Templates live in `crates/quillo-core/src/template.rs`. To add one, write a
function that returns a `Template` and add it to `builtin()`; the menus pick it
up by themselves. Quillo uses no emojis anywhere, so keep templates to plain
text (a test checks this).

### Reminders

Any to-do can have a due date, and Quillo reminds you on your desktop.

- Hover a to-do and click **Due** at the end of its line (or click the date
  once it has one). Type the date in plain words and press Enter.
- Quillo sends a desktop notification 10 minutes before, and another when it's
  due. A to-do that came due while Quillo was closed is reminded the next time
  it opens.
- Once it's due, Quillo keeps reminding you **every minute** until you deal
  with it. The notification has three buttons:
  - **Open** brings Quillo up on that to-do and stops the repeats (it still
    shows as overdue). Clicking the notification itself does the same.
  - **Snooze 10 min** keeps it quiet for 10 minutes, then the repeats start
    again.
  - **Done** ticks the to-do (only offered when the notification is about one
    to-do).
- Ticking the to-do stops everything; moving the date starts again for the new
  time. The to-do's due date box also has **Snooze 10 min** and **Stop
  reminders** once it's past due.
- The buttons work on Linux and the BSDs (any desktop that follows the
  freedesktop notification spec). On Windows and macOS the notifications show
  as text only, so use the due date box in the window instead.
- **Upcoming**, at the bottom of the sidebar, lists the to-dos with dates,
  soonest first. Click one to open its page.
- The bell at the top of the sidebar turns reminders off and picks where their
  wording comes from.

The action items in **Meeting notes** are to-dos, so they take due dates too.

Dates it understands (`crates/quillo-core/src/due.rs`):

| Type | Means |
|---|---|
| `today`, `tonight` | today at 17:00, today at 20:00 |
| `tomorrow`, `tmr` | tomorrow at 09:00 |
| `fri`, `friday 5pm` | the next Friday (never today) |
| `5pm`, `17:30` | today, or tomorrow if that time has passed |
| `in 30m`, `in 2h`, `in 3 days`, `in 1 week` | from now |
| `2026-12-30`, `2026-12-30 14:00` | that day (09:00 if no time) |

#### Wording reminders with a model (optional)

A reminder works with no model at all: it lists the to-dos, their pages and
when they are due. If a model is there, Quillo asks it for one short, friendly
line instead, and falls back to the plain text if the model is slow (60
seconds) or fails. The every-minute repeats always use plain text, so no model
is asked every minute. The bell menu shows which model is in use.

The order, in the default mode:

1. **Ollama** on this computer. Quillo asks `http://127.0.0.1:11434/api/tags`
   for its models and uses the first one (or `QUILLO_OLLAMA_MODEL`). Nothing
   leaves your computer.
2. **OpenCode**, if the `opencode` command is installed. Quillo runs
   `opencode run --agent plan "<prompt>"` in an empty folder. `plan` is
   OpenCode's read-only agent, so it can't change files. OpenCode uses
   whatever provider and model you set up in OpenCode, so Quillo never sees an
   API key. Your to-do text goes to that provider.
3. Neither: plain reminders.

Why the `opencode` command and not OpenCode's hosted API: the hosted API
(OpenCode Zen) needs its own API key, and its free models only work inside
OpenCode's own apps. Running the command reuses the login you already have.

Settings, all optional, read when Quillo starts:

| Variable | Does |
|---|---|
| `QUILLO_REMINDERS=off` | start with reminders off |
| `QUILLO_REPEAT=off` | start without the every-minute repeats |
| `QUILLO_AI` | `auto` (default), `ollama`, `opencode` or `off` |
| `OLLAMA_HOST` | Ollama's address, as Ollama itself reads it |
| `QUILLO_OLLAMA_MODEL` | which Ollama model to use |
| `QUILLO_OPENCODE_BIN` | path to `opencode`, if it isn't on your PATH |
| `QUILLO_OPENCODE_MODEL` | passed to `opencode run --model`, like `anthropic/claude-sonnet-4-5` |

Quillo stores no API keys and writes none to its files or logs.

### Markdown shortcuts

Start a line with these to change its kind (the same shortcuts as Notion):

| Type | Becomes |
|---|---|
| `# ` `## ` `### ` | Heading 1, 2, 3 |
| `- ` or `* ` | Bulleted list |
| `1. ` | Numbered list |
| `[] ` | To-do |
| `> ` | Toggle (Notion's choice, not a markdown quote) |
| `" ` | Quote |
| ```` ``` ```` | Code |
| `---` | Divider |

## How it is put together

Three crates in one Cargo workspace. Each layer only knows about the one
below it, so the bottom two can be reused later by a sync server, a web
version or anything else.

```text
crates/
├── quillo-core    what a page and a block are, and their rules   (no I/O)
├── quillo-store   saves pages and blocks in SQLite              (uses core)
└── quillo-app     the egui desktop app, Notefy's theme          (uses both)
```

### quillo-core: the model

- A **page** has an id, a title, an optional parent page
  (that is how nesting works), and a `position` among its sibling pages.
- A **block** belongs to a page, may sit under another block
  (`parent_block_id`, which is how toggles and indented lists work), has a
  `position` among its siblings, and a `content`.
- `BlockContent` is an enum with one variant per kind of block. In JSON it
  looks like `{"type": "to_do", "text": [{"text": "Buy milk"}], "checked": false}`.
- Text is `RichText`: a list of spans, each with its own bold, italic,
  underline, strikethrough, code and link. The editor writes plain spans for
  now, but the model already stores styling.
- Rules live here so every layer follows them: headings, code and dividers
  can't hold child blocks, heading levels are 1 to 3, titles have a length
  limit, and so on. `BlockKind` is the list of kinds for menus, "turn into",
  and the markdown shortcuts.
- Ids are UUID v7: random, so two devices never clash, and ordered by time.

### quillo-store: saving

- Two tables, `pages` and `blocks` (see `crates/quillo-store/src/schema.sql`).
  A block's content is stored as JSON, with its kind repeated in a `kind`
  column so it can be searched without reading JSON.
- Deleting a page deletes the pages and blocks inside it (`ON DELETE CASCADE`).
- Siblings are numbered 0, 1, 2… Inserting at 1 pushes the rest down;
  removing closes the gap. Every change runs in a transaction, so a crash
  never leaves half a move behind.
- Moves are checked: a page can't go inside itself or its own subpages, and a
  block can't go inside itself. Moving a block to another page takes its
  children with it.
- The file's schema version is kept in SQLite's `user_version`; `migrate()`
  upgrades older files. Version 2 added `reminders_sent`
  (`schema_v2.sql`), which remembers each reminder that went out so it never
  goes out twice.
- Version 3 added `reminder_repeat` (`schema_v3.sql`): for each due to-do,
  when it last reminded, when a snooze ends, and whether it was stopped.
- A to-do's due date is part of its JSON (`"due": "2026-12-30T09:00:00"`), in
  local time with no time zone, like a calendar's "9 AM".

### quillo-app: the window

Built like Notefy: all state lives in one struct, `Quillo`, and each part of
the screen is an `impl Quillo` block in its own file under `src/app/`
(`sidebar.rs`, `editor.rs`, `blocks.rs`, …). egui redraws the whole window
every frame from that state.

- The store is the source of truth. Typing saves the block at once. After a
  change in structure (new block, move, delete) the page's blocks are read back
  from SQLite, so what you see is always what is saved.
- While a frame is drawn, blocks only *ask* for things (an `Action` such as
  `Enter`, `Indent`, `TurnInto`); the actions run after drawing. That keeps
  Rust's borrow checker happy and makes the key logic testable without a window
  (`src/app/blocks.rs`).
- Reminders run on a background thread (`src/remind/`), so a slow model never
  freezes the window. Every 15 seconds the window asks the store what is due,
  marks it sent, and hands it to that thread, which words it and shows the
  desktop notification (`notify-rust`).
- `src/theme.rs` is Notefy's theme file, so colors, fonts, spacing and icons
  match. Keep the two in step.

## Choices made for this first version

Each of these was picked as a sensible default and can be changed.

1. **Desktop app with egui, not a web app.** Quillo should look and feel like
   Notefy, and Notefy is an eframe/egui app, so Quillo uses the same stack and
   reuses its theme code.
2. **Local SQLite through `rusqlite` (bundled), not a server.** A desktop app
   needs no server to start, the bundled SQLite builds on Linux, Windows and
   macOS with nothing to install, and its calls are plain functions, which suit
   egui's one-thread loop. A sync server (for example axum with PostgreSQL, as
   the Notion research suggests) can come later on top of `quillo-core`.
3. **Pages and blocks in separate tables.** Notion stores pages as blocks too;
   two tables are easier to read and query. Databases can later be pages with
   a `database_id` and a properties column.
4. **Whole-number positions.** Simple to follow. For live multi-user editing
   these would move to a CRDT (the research suggests `yrs` or `loro`), which
   brings its own ordering.
5. **Notion's markdown shortcuts** (`> ` is a toggle, `" ` is a quote).
6. **Toggles open and close per session**; their state isn't saved.
7. **Edition 2024 and egui 0.37**, the same as Notefy.

## What comes next

- Slash menu (`/` to pick a block kind) and inline styling (bold, links) in the editor.
- Drag blocks to reorder them, undo across blocks, search.
- Databases (table, board, list and calendar views), from the Notion research.
- Sync and live editing: a CRDT document per page and a server.

## Fonts

`crates/quillo-app/assets/` holds JetBrains Mono Nerd Font (the same files
Notefy bundles), under the SIL Open Font License.
