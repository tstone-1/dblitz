# dblitz

A fast, read-only browser for SQLite, Parquet, CSV and JSON files. Built with Tauri,
Svelte, and Rust.

[![CI status on main](https://img.shields.io/github/actions/workflow/status/tstone-1/dblitz/checks.yml?branch=main&style=flat&label=CI)](https://github.com/tstone-1/dblitz/actions/workflows/checks.yml?query=branch%3Amain)
[![Latest release](https://img.shields.io/github/v/release/tstone-1/dblitz?style=flat&color=356a96&label=release)](https://github.com/tstone-1/dblitz/releases/latest)
[![Supported platforms: Windows, macOS, Linux](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-59636e?style=flat)](#install)
[![MIT license](https://img.shields.io/badge/license-MIT-59636e?style=flat)](LICENSE)

![Browse Data: a 2,500-row customers table filtered to one country and sorted by join date](docs/images/browse.png)

## Why dblitz?

If you've used **[DB Browser for SQLite](https://sqlitebrowser.org/)** to take
a quick look at a database file and wished for a tool that's strictly read-only,
persists every view setting per file, and is engineered for large tables —
that's dblitz.

It's a single-purpose viewer: **SQLite, Parquet, CSV and JSON files, read-only.** If
you need to edit data, DB Browser for SQLite is excellent. If you need to talk
to many different database engines, DBeaver covers you. dblitz is for
inspecting local data files quickly and safely.

### Read-only by design

Four layers work together to keep SQLite files read-only.

1. Connections open with `SQLITE_OPEN_READ_ONLY`.
2. The URI carries `?immutable=1`, so SQLite treats the file as a frozen
   snapshot — no journal, no `-wal`, no `-shm` files ever appear next to the
   database.
3. The SQL editor rejects any statement SQLite considers non-read-only
   (`INSERT`, `UPDATE`, `DELETE`, `DROP`, `CREATE`, `ALTER`, …) with a clear
   message, and a SQLite authorizer denies `ATTACH`, `DETACH` and transactions
   at the engine level.
4. The SQLite authorizer allows only introspection pragmas in user queries.
   It rejects `PRAGMA journal_mode=wal` during statement preparation.

`SECURITY.md` treats a way through **any** of the four as a real finding.

The `immutable` flag is a promise you make to SQLite, not a lock it enforces: it
tells SQLite the file won't change while open, so SQLite skips locking and never
checks for a `-wal` file. If another process writes to the database while
dblitz has it open, dblitz won't see committed-but-uncheckpointed WAL rows, may
show stale data, and can hit a read error mid-session. dblitz does not
memory-map the file, so a file that shrinks underneath it — a cloud sync, another
tool's `VACUUM` — surfaces as "database disk image is malformed" rather than
killing the process. Close the writing application and let SQLite checkpoint the
database before opening or copying the main file. To view a live database, use
the writer's backup function or run `sqlite3 live.db ".backup snapshot.db"`
and open the resulting snapshot. The backup includes committed WAL rows.

### Built for large tables

The data grid is virtualized; rows are loaded in 500-row chunks. For the common
case — unfiltered, unsorted, page-aligned browsing — dblitz builds a sparse rowid
index on first access and pages with `WHERE rowid >= ? AND rowid < ?` instead of
`LIMIT … OFFSET …`, so jumping to a far page is a seek, not a scan. Filtered or
sorted views materialize the matching rowids once, in display order, and page by
rowid lookup; `WITHOUT ROWID` tables fall back to LIMIT/OFFSET. Switching tables
or changing filters cancels in-flight queries instead of queuing stale work.

### Benchmark snapshot

The rowid seek path is intended for deep paging in large, unfiltered tables.
This release-mode synthetic benchmark creates 1,000,000 rows and reads the row
values for each fetched page:

```bash
cd src-tauri
cargo run --release --example rowid_seek_benchmark -- 1000000 500 5
```

The example calls the same functions the app calls, over the same read-only
`?immutable=1` connection the app opens, rather than re-implementing the paging
it measures. Measured 2026-09-06 at `71f5d67` on macOS 26.6.2, Apple M5,
rustc 1.98.0, rusqlite 0.40.2 / libsqlite3-sys 0.38.2 (SQLite 3.53.2).

The DB Browser-equivalent column emulates the DB Browser for SQLite Browse Data
lazy fetch shape from upstream commit `6cba47ef`: `RowLoader::process()` appends
a `LIMIT/OFFSET` query, and the default prefetch window is 50,000 rows
([source][db4s-rowloader], [setting][db4s-prefetch]). This is a source-based
data-fetch comparison, not a GUI rendering benchmark.

Median of five reads per target row. The LIMIT/OFFSET and dblitz rowid columns
fetch 500 rows; the DB Browser-equivalent column fetches its 50,000-row prefetch
window, except at table edges.

| Target row | LIMIT/OFFSET 500 | DB Browser-equivalent 50k | dblitz rowid 500 |
|------------|------------------|---------------------------|------------------|
| 0 | 0.14 ms | 6.38 ms | 0.13 ms |
| 250,000 | 1.04 ms | 13.39 ms | 0.13 ms |
| 500,000 | 1.97 ms | 14.40 ms | 0.13 ms |
| 750,000 | 11.37 ms | 24.09 ms | 0.13 ms |
| 999,500 | 15.03 ms | 20.77 ms | 0.13 ms |

The one-time sparse rowid index build for that table measured 29.44 ms.

A second example measures scrolling a *filtered* view, where the matching rowids
are materialized once and every page is a lookup into that set:

```bash
cd src-tauri
cargo run --release --example filtered_scroll_benchmark
```

Over 500,000 rows with 250,000 matching and a 200-row page, building the ordered
set takes 37.30 ms and each page then costs 0.10-0.11 ms, against 40-69 ms per
page when every page re-ran the scan: 37.80 ms total against 297.30 ms.

### Parquet files

A Parquet file opens as one table named `data`, in Browse Data and in the SQL
editor (`SELECT … FROM data`). dblitz recognises the file by its contents, not
its extension. Queries run on an embedded [DuckDB](https://duckdb.org/), so the
SQL editor speaks DuckDB's SQL dialect for these files, and a regex filter uses
RE2 syntax.

Read-only is enforced differently from SQLite, in two layers:

1. The SQL editor's engine may read the opened file and nothing else: file and
   network access, `COPY`, `EXPORT`, `ATTACH` and extension loading are turned
   off, and the configuration is locked.
2. Only a single `SELECT` statement runs (including `FROM`-first queries,
   `DESCRIBE` and `SUMMARIZE`).

Paging stays fast on large files. This release-mode benchmark generates a
14-column Parquet file (integers, text, doubles, decimals, timestamps,
booleans, a LIST and a STRUCT) and pages through it with the same code the app
runs:

```bash
cd src-tauri
cargo run --release --example parquet_benchmark -- 50000000
```

Measured 2026-09-28 at `ab4386a` on macOS 27.0, Apple M5, rustc 1.98.1, DuckDB 1.5.5, on a
3.02 GB file of 50,000,000 rows. Median of five reads, 500-row pages. The
one-time build is a single measurement: it runs once per view, and later pages
are served from what it built.

| View | One-time build | Page at 0 | 25% | 50% | 75% | Last page |
|------|----------------|-----------|-----|-----|-----|-----------|
| Unfiltered | - | 17.8 ms | 20.1 ms | 20.0 ms | 20.5 ms | 21.2 ms |
| Filtered, `cat` = one of 5 values | 162 ms | 19.2 ms | 21.5 ms | 21.8 ms | 22.7 ms | 23.4 ms |
| Regex filter, 11,944 matches | 300 ms | 38.5 ms | 40.6 ms | 41.9 ms | 42.2 ms | 45.4 ms |
| Sorted by a DOUBLE column | 14.0 s | 4.9 ms | 5.0 ms | 5.1 ms | 4.8 ms | 4.9 ms |

Opening the file took 45.7 ms. A sort of a file this size is materialized once
per view into a temporary DuckDB file in the OS cache directory (3.2 GB for the
file above) and deleted when the file is closed; the file you opened is never
written. For files with at most 20 million rows and 200 million cells
(rows x columns), a sort keeps only the order
of the rows and reads each page from the file, because copying the columns
costs more than sorting them: a generated file of 700,000 rows x 100 columns
shows its first sorted page in 0.15 s that way, against 5.4-7.3 s
materialized (2026-10-08, Windows 11, 32 threads).

#### SQLite or Parquet?

The same 50,000,000 rows x 14 columns, written once as Parquet (3.02 GB) and
once as a SQLite table (7.90 GB; the LIST, STRUCT and timestamp columns as the
text the grid shows), then browsed and queried with identical requests through
each backend's shipped code:

```bash
cd src-tauri
cargo run --release --example format_comparison_benchmark -- <dir> 50000000
```

Measured 2026-09-28 at `ab4386a`, same machine as above. Both files in the OS page cache.
First pages are single measurements, other pages the median of five reads,
SQL queries the median of three.

| Measurement | SQLite | Parquet | Faster |
|---|---|---|---|
| Open the file | 3.0 s | 46 ms | Parquet 66x |
| Unfiltered: page, middle / last | 0.73 / 0.72 ms | 21 / 21 ms | SQLite 29x |
| Filtered, `cat` = one of 5 values: first page | 2.6 s | 177 ms | Parquet 14x |
| Filtered: page, middle / last | 0.87 / 0.83 ms | 23 / 23 ms | SQLite 27x |
| Regex filter: first page | 4.2 s | 400 ms | Parquet 10x |
| Regex filter: page, middle / last | 0.97 / 1.03 ms | 44 / 50 ms | SQLite 46x |
| Sorted by a DOUBLE column: first page | 41.1 s | 16.1 s | Parquet 3x |
| Sorted: page, middle / last | 0.92 / 0.95 ms | 4.99 / 4.90 ms | SQLite 5x |
| SQL: `GROUP BY` one column, count + average | 12.3 s | 73 ms | Parquet 168x |
| SQL: count with a range predicate | 4.4 s | 73 ms | Parquet 60x |
| SQL: `count(DISTINCT ...)` | 6.0 s | 27 ms | Parquet 226x |
| SQL: top 10 by a column | 4.8 s | 107 ms | Parquet 44x |

A SQLite page is faster once a view exists, but both stay far below what
scrolling can show. Everything that reads the whole table is faster on
Parquet: opening (dblitz counts each SQLite table at open; Parquet keeps the
count in its footer), building a filtered or sorted view, and whole-table
queries in the SQL editor, where DuckDB reads only the columns a query uses.

### CSV and JSON files

CSV, TSV and JSON files open the same way as Parquet: one table named `data`,
read by DuckDB, with the same read-only layers. They have no magic bytes, so
dblitz recognises them by extension: `.csv` and `.tsv` (the delimiter and the
header row are detected, and the Structure tab says what was found), and
`.json`, `.jsonl` and `.ndjson` (an array of objects, or one object per line).
Column types are DuckDB's guess from the first 20,480 rows; if a later row does
not fit that guess, dblitz reads every row to decide them, so the file takes
longer to open and such a column shows as text. A nested JSON object shows as a
`STRUCT`, a JSON array as a `LIST`.

dblitz reads the whole file when it opens it, so a large CSV takes longer to
open than a Parquet file of the same data, and from then on pages, filters and
sorts like one. The SQL editor reads the file itself for each query.

The installer does not make dblitz the app for these files. On Windows,
**Settings > Show dblitz in "Open with"** adds it to Explorer's "Open with" menu
for them, and your default app stays the default; the uninstaller removes the
entries. On macOS, dblitz is listed in Finder's "Open With" menu.

### Remembers what you set

For every database you open, dblitz persists:

- sort column + direction
- column widths, order, hidden columns, per-column colors
- per-column pinned filters and the global filter

These live in one JSON file per database under the OS config directory. The
filename is a SHA-256 prefix of the database's absolute path, so the directory
listing never leaks file paths. Open the same database tomorrow and the view is
exactly where you left it.

### Multi-window workflows

When several databases are open at once, you can tint each window's toolbar one
of six preset colors and attach a short text label. Both render in the toolbar
and in the recent-files dropdown, so PROD and QA stay visually distinct.

## Features

**Browsing**
- Open `.db`, `.sqlite`, `.sqlite3`, `.db3`, `.parquet`, `.csv`, `.tsv`,
  `.json`, `.jsonl` and `.ndjson` — plus an **All Files** filter in the
  Open dialog, because a SQLite database is identified by its header, not its
  name (`data.bin` and `cache.dat` open fine)
- Virtualized data grid; rowid-indexed seek paging for unfiltered scrolling in
  large tables
- Sort by any column
- Resize, reorder, hide, and color-tag columns
- REAL values keep their decimal form. SQLite's text conversion can differ in
  the last digits. Use an equality filter such as `=3.0` for a numeric match.
- Find text in the grid with **Ctrl+F** (Cmd+F on macOS) and step through the
  matches with **F3** / **Shift+F3**. The search covers the rows and columns the
  grid shows, with filters and sort applied, and selects each matching cell
- Find columns by name with **Ctrl+Shift+F** in the Browse Data view
- Show or hide all columns at once, and save the visible columns as a named
  preset per table
- In-flight queries are cancelled when you switch tables or change filters

**Filtering**
- Per-column filters with comparison operators: `>`, `>=`, `<`, `<=`, `=`, and
  `<>` (NOT LIKE, or non-empty when used bare)
- Multiple criteria with `;` — e.g. `foo;bar` matches either, `foo;<>bar`
  matches `foo` but not `bar`
- Cross-column global filter (matches any column)
- Optional regex mode per column. A NULL cell matches as the empty string, so
  `^$` finds blanks; a BLOB never matches; a number matches the text the grid
  shows for it; and a pattern aimed at a column that does not exist is reported
  as an error rather than quietly matching every row
- Pin filters per table so they're restored when you reopen the database

**Schema and SQL**
- Browse tables, columns, primary keys, defaults, and raw `CREATE` SQL for every
  object in `sqlite_master` (tables, indexes, views, triggers)
- SELECT-only SQL editor with syntax highlighting and suggestions that fit the
  cursor position: tables after `FROM`/`JOIN`, a table's columns after
  `alias.`, the columns of the tables in the query first (with their type),
  and functions with their arguments
- Errors are underlined while you type, with the message Execute would show,
  before anything runs; a misspelt name gets "Replace with ..." fixes, and
  Execute stays disabled until the query is valid
- Several queries in one editor: Execute runs the selection, or the
  highlighted statement under the cursor

  ![Typing a join with column suggestions, then running it](docs/images/sql-editor.gif)

  ![A misspelt column underlined before the query runs, with a Replace with total_eur fix](docs/images/sql-check.png)

- Results capped at 50,000 rows with a clear truncation message
- SQL history persisted in the WebView's local storage

**Export and copy**
- Select cells in the grid and copy. The clipboard carries both an HTML table
  and RFC 4180-quoted tab-separated text, so a cell holding a tab or a line break
  pastes as one cell instead of splitting into extra columns or rows
- Export the current selection to `.xlsx` using SQLite type-affinity rules;
  integers larger than 2⁵³ are written as strings to preserve precision
- "Open in Excel" normally writes to the temporary export folder in dblitz's per-user cache. It cleans
  up timestamped exports there after seven days. For workbooks you want to keep,
  choose a destination under **Settings → Excel Export Folder**. Cleanup skips
  custom folders. A missing destination falls back to the temporary folder.

**Recent files**
- Up to 10 most-recently-opened databases, each enriched with its tint and label
- Dead paths are filtered out of the dropdown but kept in storage, so a
  temporarily-unmounted drive doesn't wipe your history

**Windows extras**
- Registers as a handler for `.db` / `.sqlite` / `.sqlite3` / `.db3`
- Adds opened files to the Windows recent-documents list (jump list)
- Double-clicking a file that's already open in another instance activates the
  existing window instead of launching a duplicate, whatever the path spelling

**macOS extras**
- Double-clicking an associated database file opens it, whether dblitz is
  already running or not (since 26.7.7)
- Opened files are added to the Dock icon's **Open Recent** menu

## Keyboard shortcuts

Cmd on macOS, Ctrl elsewhere; dblitz labels them for the platform you are on.

| Shortcut | What it does |
|----------|--------------|
| Ctrl+Enter | Run the selection, or the statement under the cursor, in the SQL editor |
| Ctrl+Space | Show suggestions in the SQL editor (Ctrl on every platform); Tab accepts one |
| Ctrl+F | Find text in the grid |
| F3 or Ctrl+G | Next match (Shift for the previous one) |
| Ctrl+Shift+F | Open the column finder (Browse Data) |
| Ctrl+A | Select every cell in the grid (not while typing in a field) |
| Ctrl+C | Copy the selection |
| Enter or Space | Sort by the focused column header |
| Ctrl+Click | Add another selection rectangle, or switch a single cell back off |
| Shift+Click | Extend the current selection rectangle |
| Shift+Click on **Reset** | Also clear the pinned filter defaults |

In the find bar: **Enter** goes to the next match, **Shift+Enter** to the
previous one, and **Escape** closes it. Matching ignores case, and NULL cells
never match.

In the column finder: **Escape** closes it, **Up**/**Down** move through the
matches and wrap around, **Home**/**End** jump to the first and last, and
**Enter** scrolls the chosen column into view.

## Install

Download packaged builds from the GitHub releases page:

https://github.com/tstone-1/dblitz/releases

Each release ships:

- **Windows** — NSIS installer and a portable exe, all code-signed, for x64
  (`*_x64-setup.exe`, `dblitz.exe`) and for Windows on ARM
  (`*_arm64-setup.exe`, `dblitz-arm64.exe`)
- **macOS** — `.dmg` and `.app.tar.gz` for both Intel (`x64`) and Apple Silicon
  (`aarch64`)
- **Linux** — `.deb`, `.rpm`, and `.AppImage` (all x86_64)

**macOS** builds are signed with a Developer ID identity and notarized by Apple
(since 26.7.6), so the `.dmg` opens and the app launches normally — no
Gatekeeper bypass, and no more "dblitz is damaged and can't be opened". You can
also install from the [Homebrew tap](https://github.com/tstone-1/homebrew-dblitz):

```sh
brew install --cask tstone-1/dblitz/dblitz
```

**Windows prerequisite.** The installed and portable versions of dblitz use the
Microsoft Visual C++ v14 runtime. If Windows reports that `MSVCP140.dll` is missing,
install the Visual C++ Redistributable for [x64](https://aka.ms/vc14/vc_redist.x64.exe)
or [ARM64](https://aka.ms/vc14/vc_redist.arm64.exe), then open dblitz again.

**Windows** releases after 26.10.0 are code-signed: the publisher reads *Open
Source Developer Timo Stein*. The certificate is new, so Windows can still show
"Windows protected your PC" the first time you run a download — choose
*More info*, check the publisher, then *Run anyway*. Whether a computer with
Smart App Control switched on accepts it has not been tested. 26.10.0 and the
releases before it are unsigned. The files are built and signed from this
repository by the public [release workflow](.github/workflows/release.yml);
[Code signing policy](#code-signing-policy) has who signs and what.

There is no `.msi` any more, because the signing service cannot sign one. If
you installed dblitz from an `.msi`, uninstall it once in Windows *Settings* →
*Apps* and install the `-setup.exe`.

## Updates

dblitz updates itself. About ten seconds after launch it checks the GitHub
releases page; when a newer version exists, a bar appears offering **Install and
restart**. The download is signed and its signature verified before anything is
installed. A check that fails — no network, GitHub unreachable — is silent by
design; only checks you asked for report back.

Under **Settings → Updates** you get the running version, a **Check for updates**
button, and a **Check at startup** switch to turn the automatic check off. The
manual button works regardless of that setting.

Two install methods can't self-update, and dblitz will say so instead of offering
a broken button:

- **The portable `dblitz.exe`** — there is no installer to hand off to. Download
  the new exe and replace it.
- **Linux `.deb` / `.rpm`** — those files are owned by your package manager. Only
  the `.AppImage` can replace itself. Use your package manager, or switch to the
  AppImage.

On macOS the Homebrew cask is marked `auto_updates true`, so `brew` knows dblitz
manages its own version and won't report the cask as permanently outdated after
an in-app update.

## Code signing policy

Windows releases after 26.10.0 are signed with a
[Certum](https://www.certum.eu/) Open Source Code Signing certificate issued to
the maintainer. Windows shows the publisher as *Open Source Developer Timo
Stein*. 26.10.0 and the releases before it are unsigned. macOS releases use
Apple Developer ID signing and notarization. Linux packages are not
code-signed.

The committer, reviewer and release approver is
[Timo Stein (tstone-1)](https://github.com/tstone-1). Nobody else can sign.

- **What is signed.** The installer, the uninstaller it writes, and
  `dblitz.exe`, both the copy inside the installer and the portable one on the
  release page. All are built from this repository; SQLite and DuckDB are
  compiled from source into `dblitz.exe`. The installer builder also signs the
  NSIS plugin DLLs it packs into the installer: they are NSIS's and Tauri's
  files, run only while the installer runs, and are not left on the disk. No
  other files are signed for distribution.
- **Where.** Releases are signed in the public [release workflow](.github/workflows/release.yml)
  on a GitHub-hosted runner, for a version tag the maintainer pushes. The
  workflow verifies the signatures on the installer, portable executable and
  installed application and uninstaller. It reports the transient plugin DLL
  signatures when the installer can be unpacked.
- **Rehearsal.** The maintainer can also run the [signing rehearsal](.github/workflows/sign-rehearsal.yml)
  on `main`. It signs a copy of the signing client and an old unsigned installer,
  verifies both signatures, and installs the test copy. The runner discards the
  two signed copies when it finishes. Neither is published.
- **Approval.** A release is published only when every platform built and every
  check passed. A version tag is pushed by the maintainer alone, and that push
  is the approval.
- **The key.** It is held in Certum's signing service and cannot be exported.
  The login to that service is a secret of this repository that only the
  release workflow and its rehearsal can read, and a pull request cannot. The
  GitHub account uses two-factor authentication, and every login to the
  signing service needs a one-time code.

### Privacy

dblitz reads the files you open on your computer and sends none of their
contents anywhere. It has no analytics and no telemetry. The one network
request it makes by itself is the update check: about ten seconds after launch
it asks GitHub whether a newer release exists, an ordinary HTTPS request that
carries the connection's IP address and request metadata. Downloading and
installing an update needs a click. **Settings → Updates → Check at startup**
turns the automatic check off; the manual button stays. GitHub's handling of
those requests is covered by its
[privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement).

## Usage

1. Start `dblitz`.
2. Click **Open DB** and choose a SQLite database — or, on Windows,
   double-click any `.db` / `.sqlite` / `.sqlite3` / `.db3` file.
3. Use **Structure** to inspect schema, **Browse Data** to page through tables,
   or **Execute SQL** to run SELECT queries.

## User Data

dblitz stores its config under the OS-standard config directory in a `dblitz` folder:

| OS | Path |
|----|------|
| macOS | `~/Library/Application Support/dblitz/` |
| Linux | `~/.config/dblitz/` (or `$XDG_CONFIG_HOME/dblitz/`) |
| Windows | `%APPDATA%\dblitz\` |

Inside:

- `app.json` — the recent-files list (capped at 10), the Excel-export folder, the
  "check for updates at startup" preference, and the version that last ran (used
  to show the one-time "dblitz was updated" confirmation)
- `<sha256-prefix>.json` — one file per database, holding the per-database view
  config (sort, widths, order, hidden columns, colors, pinned filters, tint,
  label). The filename is a 16-character prefix of `SHA-256(absolute_path)`.

SQL history keeps the last 100 queries in the WebView's local storage. Each new
query has its own key so windows can append concurrently. Earlier versions'
`dblitz-sql-history` entries remain visible until newer queries displace them.

After upgrading from 26.11.0 or earlier, close **all** dblitz windows before
removing old `sort-cache` or `spill` directories left by an interrupted sort.
They contain temporary data and are under `dblitz` in the OS cache directory
(`%LOCALAPPDATA%` on Windows, `~/Library/Caches` on macOS, or
`$XDG_CACHE_HOME` / `~/.cache` on Linux). Current versions use `sessions`.

## Development

See [BUILD.md](BUILD.md) for prerequisites, dev workflow, code-quality checks,
build commands, and the release procedure. The Architecture section of
[docs/agent-notes.md](docs/agent-notes.md) describes how the backend is laid
out — the `db` submodules, the rowid paging and caching rules, and the four
read-only layers; [AGENTS.md](AGENTS.md) indexes it.

The screenshots show a synthetic coffee-roaster database, every row invented;
`uv run scripts/make-demo-db.py` creates the fixture from a fixed seed. Use
`--replace` to regenerate an existing fixture.

## Contributing

Issues and pull requests are welcome; this is a public repository under the MIT
licence. Before opening a PR, run `npm run quality` — it is the whole gate CI
runs (frontend type-check, ESLint, Prettier and knip, unit tests, build, then `cargo fmt --check`,
`cargo test` and `cargo clippy --all-targets --all-features -- -D warnings`).
Security problems go through the private channel in [SECURITY.md](SECURITY.md),
not a public issue.

## License

MIT — see [LICENSE](LICENSE).

[db4s-prefetch]: https://github.com/sqlitebrowser/sqlitebrowser/blob/6cba47ef/src/Settings.cpp#L150-L152
[db4s-rowloader]: https://github.com/sqlitebrowser/sqlitebrowser/blob/6cba47ef/src/RowLoader.cpp#L204-L229
