# Changelog

All notable changes to dblitz will be documented in this file.

Versioning follows [CalVer](https://calver.org/) using `YY.M.MICRO` format
(e.g., `26.4.0` = first April 2026 release).

## [27.1.0] - Unreleased

### Fixed

- On Windows, dblitz starts on a computer without the Microsoft Visual C++ Redistributable.
  The installer used to finish there, and dblitz then stopped with "MSVCP140.dll was not
  found". The runtime is now part of the program, in the installed and in the portable
  version, on x64 and ARM64.

### Security

- Updated `zbus` to 5.19.3 on Linux for RUSTSEC-2026-0752. The deadlock affects
  D-Bus services. dblitz uses `zbus` only as a client to show files in the file manager.

## [26.12.5] - 2026-12-31

### Fixed

- An Excel export with a very large or very small number, such as `1e300` or `1e-300`, can
  open again. Excel used to refuse the whole workbook. Both SQLite and DuckDB exports
  keep these cells numeric.

### Security

- Updated `zbus` to 5.19.2 and `zvariant` to 5.15.2 on Linux to fix RUSTSEC-2026-0740
  and RUSTSEC-2026-0741.
- The update also fixes RUSTSEC-2026-0724 on Linux: a D-Bus message with an unknown header
  field could stop "show in file manager" from working until dblitz was restarted.

## [26.12.4] - 2026-12-23

### Fixed

- On Windows, dblitz ignores WebView2 environment settings inherited from the
  program that opened it. They could enable remote debugging or change the
  browser runtime or profile. Administrator policies still apply.

### Changed

- Type checking runs on TypeScript 7.1.
- Routine dependency updates, Tauri 2.13.1 and rustls 0.23.49 among them.

## [26.12.3] - 2026-12-12

### Fixed

- A CSV, JSON or Parquet file in a folder whose name looks like `key=value` (for example
  `year=2025`) now shows the values in the file. The folder name was read as a partition key,
  which added columns and could replace a column of the same name with the folder's value.
- Sorting and filtering a SQLite table with 2,000 columns now works instead of failing
  with SQLite's column limit.
- Cancel in Browse Data no longer stops a query running in Execute SQL, and the reverse.
  Opening another file still stops both.
- A filter that is still being typed (an operator with no value yet) can no longer be
  saved as a pinned filter, and a pinned filter saved by an earlier version is applied
  without its unfinished part. Typing an incomplete filter in one column no longer holds
  back a finished filter in another column.
- In Execute SQL, the live check underlines a syntax error in the second or later
  statement at the right place instead of in the first statement.
- SQL completion and the "Replace with" quick fix quote SQLite names with backticks, so a
  quoted name can no longer turn into a string literal; backticks inside a name are doubled.
- Column widths in Execute SQL follow the column position, so two result columns with the
  same name no longer share one width.
- Find in the grid clears its status line when the table or result changes.
- A plain-text copy no longer overwrites a newer copy made while the formatted copy was
  still pending.
- A manual "Check for updates" is no longer repeated by the startup check, and it shows the
  update bar again after the bar was dismissed.
- When the settings file cannot be read, dblitz no longer replaces it with default settings
  when it saves a setting or the recent-files list.

### Changed

- Updated Rust and frontend dependencies within their ranges, among them `serde` 1.0.230,
  `jiff` 1.1.1 and `@sveltejs/kit` 3.5.2.

## [26.12.2] - 2026-12-11

### Changed

- Updated the `windows` crate from 0.62 to 0.101 (registry, shell and window calls on
  Windows); no code change was needed. Updated Rust and frontend dependencies within
  their ranges, among them `hyper` 1.13.1, `@sveltejs/kit` 3.5.1 and `vite` 8.4.2.
- Updated `rusqlite` from 0.41 to 0.43 (the bundled SQLite stays 3.54.1) and
  `rust_xlsxwriter` from 0.101 to 0.105. A query that holds only comments is now refused
  with "There is no statement to run - the query holds only comments." in the editor's
  live check and on Execute, instead of SQLite's "bad parameter or other API misuse".
  The Excel export escapes text that looks like rich-string XML or `_xHHHH_` instead of
  writing a broken file.

### Fixed

- The Excel export no longer fails on a cell near Excel's limit that holds emojis or other
  characters outside the Basic Multilingual Plane: the cut to 32,767 characters now counts
  them twice, as Excel and `rust_xlsxwriter` 0.102 and later do.

## [26.12.1] - 2026-12-10

### Added

- Execute SQL has a "Copy for email" button next to the row count. It copies the
  executed query and its result as one formatted block: the query in a grey box in a
  monospace font with syntax highlighting, then a bordered table with a shaded header
  row, numeric columns right-aligned and NULL shown as NULL. It pastes as a table in
  Outlook and as tab-separated text in plain-text targets. At most 1,000 rows are
  copied, and the block states how many it shows.

### Changed

- Updated Rust and frontend dependencies within their ranges, among them `rustls`
  0.23.48, `serde_json` 1.0.157 and `muda` 0.22.2. `serde` returns to 1.0.228 because
  1.0.229 was withdrawn from crates.io.

## [26.12.0] - 2026-12-04

### Fixed

- Updated the Rust dependency `pin-project-lite` to 0.2.19, which fixes a
  memory-safety bug in the withdrawn 0.2.18 release.

### Changed

- Updated Tauri to 2.13. On Linux it moves the window toolkit bindings to GTK 0.19 and
  GLib 0.22, which leaves the unmaintained `proc-macro-error` and the unsound GLib 0.18
  iterator behind.
- Updated other Rust and frontend dependencies within their ranges, among them
  `tauri-plugin-dialog` 2.9.0, `hyper` 1.13.0, `vite` 8.4.0, `svelte` 5.59.2 and
  CodeMirror.

## [26.11.1] - 2026-11-24

### Fixed

- Changing tables clears the previous rows before display or copy. A failed bulk read stops its remaining requests, and Reset ignores pins for columns that no longer exist.
- SQL completion quotes clock-named columns, and quick fixes preserve multiword column names. A failed relative-path lookup reports an error when launching a database.
- View settings survive a Windows junction change or a temporary read lock. Correcting a filter restores cached sorting for large Parquet files.
- SQL history keeps queries from concurrent windows. Reopening a Windows database through a junction waits for its saved settings, and opening a file no longer probes unrelated recent files.
- Changing views stops pending range reads. Removed columns no longer block live filters, pasted regex lists preserve surrounding anchors, and SQL quick fixes replace entire quoted identifiers.
- Selection statistics ignore whitespace-only cells. Excel export notices show the destination and both row and cell limits. Opening a path containing invalid Unicode reports an error.
- Concurrent Excel exports keep separate workbooks. Double-clicking SQL history runs the whole entry even when editor text is selected. Copying from a text field takes precedence over a pending grid copy.
- Cancelling a query preserves Browse retries. Active DuckDB sessions keep their cache during startup cleanup. SQLite filters recognize displayed infinities.
- Distinct Unicode filenames on Windows keep separate views. Releasing a column outside the header cancels reordering, and recent-file labels preserve filesystem roots and Unix filenames.
- Exact decimal thresholds and large integer spellings select the correct rows. Global search also works across wide SQLite tables.
- Excel preserves text labels in mixed SQLite query results and DuckDB BIT and ENUM columns. Selection totals use decimal units and flag values beyond the supported precision.
- Browse supports table and column names such as `constructor`. Pending clipboard copies respect the most recent selection, and the SQL editor recognizes DuckDB list and dollar-quoted literals when selecting a statement.
- Self-update waits for the installation type and the automatic check waits for the saved startup preference. Older release retries preserve both the newer Homebrew cask and GitHub Latest.
- Excel cleanup is confined to the temporary export folder, and blank column headers receive unique names. Small selection statistics retain significant digits. A delayed Browse copy cannot replace a newer copy from another tab.
- DuckDB statement selection handles nested comments and escaped strings. SQL completion recognizes an aliased join after an unaliased table.

- Opening files in quick succession keeps the displayed path, schema and query results together, including when the last file fails to open.
- Sorted pages retain every tied row when an input column shadows the engine's row identifier. SQLite filters preserve exact 64-bit integer comparisons and global search finds text stored in BLOB columns.
- Browse keeps the applied filters in sync with sorting and undo. Find and Select All handle a failed row count, and scrolling reaches the last row of very large tables.
- Copy and Excel export use the selection captured when the operation starts. Excel preserves the digits of very large integers. Saved column colors follow the active theme in Browse and SQL results.
- Structure clears the previous table's columns when a new selection is loading. Table discovery includes user tables such as `sqliteCache`.

- DuckDB compares fractional bounds on integer columns without rounding. SQLite filters respect STRICT ANY storage, and Excel export preserves text identifiers and high-precision decimals.
- A table whose metadata loads on retry retains its saved sort and filters. Reopening the same file waits for pending settings. Grid statistics flag values outside their numeric precision.
- SQL execution handles semicolons inside quoted identifiers and keeps successful results when history storage is full. Columns named `constructor` render normally, and Excel accepts aliases differing only in case.
- Windows recognizes equivalent database paths when activating an open window.

### Security

- Updated the Rust `cookie` and `url` dependencies for RUSTSEC-2026-0594 and RUSTSEC-2026-0592.

## [26.11.0] - 2026-11-10

### Security
- **SQLite is updated for RUSTSEC-2026-0459** (rusqlite 0.41.1, libsqlite3-sys
  0.39.1, SQLite 3.54.1). The advisory was published on the day 26.10.5 shipped.
  A weekly `Audit` workflow now runs `cargo audit` on the shipped lockfile and
  fails on any advisory that is not on an explained allowed list.

### Fixed
- **Range filters on a SQLite column with no declared type compare numbers as
  numbers.** On such a column, which includes every computed column of a view
  (`a + 1 AS v`), `<5` returned every row and `>5` returned none, because SQLite
  compared the numbers in the column against the filter as text. `>=`, `<=`,
  `>` and `<` now give the rows a typed column gives. Text cells in the same
  column are still compared as text.
- **A Parquet, CSV or JSON file whose name contains `[` opens that file.**
  DuckDB reads `[`, `*` and `?` in a path as a pattern, so `export[1].csv` next
  to `export1.csv` showed the rows of `export1.csv`, and `data[12].parquet`
  showed `data1.parquet` and `data2.parquet` together, under the name of the
  file that was opened. The same holds for `*` and `?` in a name on macOS and
  Linux. There, a name with a backslash as well as one of these characters is
  refused with a message, because the reader cannot match it exactly.
- **A Parquet file with a column named `rowid` pages correctly when a very
  large file is sorted.**
- **A JSON file with an apostrophe in a nested key below the first 20,480 rows
  opens.**
- **A filter on a Parquet, CSV or JSON file that matches more than 20 million
  rows no longer keeps a list of every match in memory.**
- **A filter edit that is undone within half a second and then typed again is
  applied.** Typing `0` after `10`, deleting it at once and typing it again
  later left the grid on the rows for `10` under a filter box reading `100`,
  until some other edit.
- **A cell selection no longer survives a filter, sort, table or column
  change.** Ctrl+A followed by a filter made Ctrl+C fail with "Selection
  contains rows that could not be loaded", and a table switch drew the old
  selection over the new table.
- **Find and Ctrl+A wait for the row count.** While a filtered view was still
  being counted, Find answered "No match" for rows it had not searched and
  Ctrl+A selected only the first rows. Both now say "Still counting rows".
- **Cancel in the SQL tab no longer empties a Browse view that is loading.**
- **Selecting the same table twice while it first loads no longer saves column
  widths fitted to the headers only.**
- **A column the file gained after its column order was saved can be dragged.**
- **Computed columns in a SQL result export to Excel as numbers.** `COUNT(*)`,
  `SUM()` and other computed columns of a SQLite query were written as text
  cells, which Excel's `SUM` ignores. A computed column is now a number column
  when every value in the result is an integer or a real; text such as `00123`
  stays text.
- **An Excel export no longer fails on a cell longer than Excel allows.** A cell
  over 32,767 characters is cut to that length, and the notice after the export
  says how many cells were cut.
- **A file name that is not valid Unicode on the command line no longer stops
  dblitz at start.** The open now fails with the normal error message.
- **Linux and macOS: a backslash in a SQLite file name is part of the name**, not
  a folder separator.

### Changed
- The release workflow reads the tag and the repository from the runner's
  environment in every script step.
- Release and check workflow tests now fail when the build matrix stops being
  serial, when the Apple secret check stops failing closed, when the macOS
  verify condition weakens, when release concurrency changes, when a job other
  than the three publishing ones holds a write token, or when CI's clippy stops
  denying warnings. Each was shown to fail on its own mutation.
- The pre-push hook holds none of the names it blocks, and blocks the push when
  it cannot read its patterns or cannot list the tracked files.
- BUILD.md describes key custody without naming a password manager, local key
  paths or key IDs.
- Rust and npm dependencies updated, among them `wry` 0.57.2 and `zip` 9.5.0;
  the test-only `jsdom` moves to 31. The yanked `async-executor` 1.14.0 is
  gone, so the weekly audit allows five warnings instead of six.

## [26.10.5] - 2026-10-30

### Fixed
- **A CSV or JSON file no longer fails to open because of a value far down in
  the file.** Column types were decided from the first 20,480 rows, so a `-` in
  a column of numbers on line 21,821 stopped the whole file with a conversion
  error. dblitz now reads every row to decide the types when that happens, and
  the Structure tab shows `sample_size = -1` for such a file. A row with the
  wrong number of columns is still an error.

## [26.10.4] - 2026-10-29

### Added
- **CSV and JSON files open like Parquet files.** `.csv` and `.tsv` (delimiter
  and header row detected), `.json`, `.jsonl` and `.ndjson` open as one table
  named `data`, read by DuckDB with the same read-only layers, and page, filter
  and sort like a Parquet file. The Structure tab shows the detected delimiter
  and header row. The Open dialog has CSV and JSON filters.
- **Windows: Settings > Show dblitz in "Open with" for CSV and JSON files.**
  Off by default. It adds dblitz to Explorer's "Open with" menu for these
  files without changing the default app; the uninstaller removes the entries.
  On macOS, dblitz is listed in Finder's "Open With" menu for them.
- **The SQL editor suggests what fits where the cursor is.** After `FROM` or
  `JOIN` it offers tables; after `alias.` or `table.` that table's columns;
  elsewhere the columns of the tables the query names come first, with their
  type, then functions with their arguments and a short description, keywords,
  and the remaining columns. An empty editor offers three query templates.
  Names that need quoting are inserted quoted. Write keywords are never
  suggested. Parquet files get DuckDB's functions, SQLite files SQLite's.
- **The SQL editor checks the query while you type.** About 0.4 s after the
  last keystroke, dblitz prepares the statement without running it and
  underlines the problem with the same message Execute would show: syntax
  errors, unknown tables, columns and functions, write statements, and more
  than one statement. A misspelt name gets "Replace with ..." fixes. While the
  current text has a known error, Execute is disabled and the error is shown
  next to it.
- **The editor can hold several queries.** Execute runs the selection when
  there is one ("Execute selection"). Without a selection, and with more than
  one statement in the editor, it runs the statement under the cursor
  ("Execute statement"), which is highlighted; with the cursor right after a
  statement's `;`, that statement. With a single statement, Execute runs all
  of it as before.
- Brackets and quotes close themselves, matching brackets are highlighted, and
  Tab accepts a suggestion.

### Changed
- SQLite syntax errors in the SQL tab no longer repeat the whole query after
  the message ("... in SELECT ... at offset 7"); the editor underlines the spot
  instead.
- DuckDB is updated to 2.0.1 (the `duckdb` crate 1.20000.1), the Tauri dialog
  and updater plugins to 2.8.4 and 2.14.1, Apache Arrow to 60.1, and the
  frontend dependencies to their latest compatible releases.

## [26.10.3] - 2026-10-23

### Changed
- **The frontend runs on SvelteKit 3** (with `@sveltejs/adapter-static` 4).
  Nothing changes for users. For development: SvelteKit's configuration moved
  from `svelte.config.js` into the `sveltekit()` plugin in `vite.config.js`,
  `$lib` imports are `#lib` subpath imports declared in `package.json`, and
  `$app/environment` is `$app/env`.
- **Parquet files are read by DuckDB 2.0** (the `duckdb` crate 1.20000.0, up
  from DuckDB 1.5). Tauri is updated to 2.12.5, `rust_xlsxwriter` to 0.101.0,
  and the frontend dependencies to their latest compatible releases.

### Security
- **The in-app updater's certificate verification is updated** to
  rustls-webpki 0.103.16, which fixes RUSTSEC-2026-0382 (distrusted
  intermediate certificates could be accepted). The bundled root certificate
  lists move to 1.0.11 (RUSTSEC-2026-0381 and 0383).
- **XLSX export and the DuckDB build use `zip` 9**, which fixes
  RUSTSEC-2026-0367 to 0369. These advisories concern extracting archives,
  which dblitz does not do in either place. The updater plugin still depends on
  `zip` 4, for which no fixed release of the plugin exists yet; an update
  payload is only unpacked after its signature has been verified.

## [26.10.2] - 2026-10-16

### Added
- **Windows on ARM builds.** Each release now has an `arm64` installer
  (`dblitz_<version>_arm64-setup.exe`) and a portable `dblitz-arm64.exe`, built
  natively for ARM and code-signed like the x64 files. Until now an ARM
  computer ran the x64 build under emulation; an installed ARM build updates to
  the next ARM build through the in-app updater.

### Security
- **The in-app updater's TLS library is updated** to rustls 0.23.46, which
  fixes four advisories published on 2026-10-14 (RUSTSEC-2026-0346 to 0349).
  Tauri is updated to 2.12.4 and the updater plugin to 2.14.0.

## [26.10.1] - 2026-10-08

### Changed
- **The Windows installer and the portable `dblitz.exe` are code-signed.**
  Windows shows the publisher as *Open Source Developer Timo Stein*. The
  certificate is new, so SmartScreen can still warn the first time a download
  is run: choose *More info*, check the publisher, then *Run anyway*. 26.10.0
  and the releases before it stay unsigned. The README has a
  [code signing policy](README.md#code-signing-policy).
- **There is no `.msi` any more.** The signing service cannot sign one, and a
  signed installer beside an unsigned package is worse than no package. If you
  installed dblitz from an `.msi`, uninstall it once in Windows *Settings* →
  *Apps* and install the `-setup.exe`. A copy installed from the `.msi` is not
  offered in-app updates; one installed from the `-setup.exe` is.

### Fixed
- **Sorting a wide Parquet file no longer takes seconds.** A sort used to copy
  every column into a temporary file, which took 5 to 7 seconds for 700,000
  rows x 100 columns and 17 seconds for 2,000,000 x 100. Up to 200 million
  cells (rows x columns) dblitz now keeps only the order of the rows and reads
  each page from the file: the first sorted page of those two files takes
  0.15 s and 0.46 s. A page of a sorted view costs more than before on these
  files (about 90 ms and 330-400 ms per 500 rows, against 20 ms and 65 ms).
  Larger files sort as before.
- **Sorting a large, wide Parquet file no longer fails with "Out of Memory
  Error".** A file of 5,000,000 rows x 100 columns could not be sorted at all
  on a machine with 32 threads. When the temporary sorted copy cannot be
  built, dblitz now shows the sorted view from the order of the rows alone.
  That file's first sorted page appears after about 20 seconds and a page then
  takes about a second.

### Internal
- The Windows leg of the release workflow signs with a Certum Open Source
  certificate through `ssign`, built from a pinned commit, and reads every
  signature back: the installer, the portable exe, and every executable the
  installer leaves on the disk, the uninstaller among them. The login is in a
  GitHub environment that only this leg and the new manual
  `sign-rehearsal.yml` name. `windowsSigning.test.ts` holds the wiring.
- The built signing client is kept in a cache whose key is its pinned commit,
  so a release does not compile it again. The copy a release reads is the one
  `sign-rehearsal.yml` saves when it is run on `main`.
- The release's build job no longer leaves a token in the checkout.
- The draft release's notes are written out in `release.yml` and carry the
  Windows paragraph.

## [26.10.0] - 2026-10-01

### Added
- **Find text in the grid.** Ctrl+F (Cmd+F on macOS) opens a find bar above
  the grid; Enter or F3 selects the next cell containing the text and scrolls
  it into view, Shift+F3 the previous one, and Ctrl+G works as F3. The search
  covers the rows and columns the grid shows, with filters and sort applied,
  ignores case, never matches NULL, and wraps at the end. It works in the SQL
  tab's result grid too.
- **Show all / Hide all in the Columns panel.** One click shows or hides
  every column. When every column is hidden, the grid says so and offers
  Show all.
- **Column presets.** "Save current" stores the columns shown now, in their
  order, under a name. Clicking the preset later shows exactly those columns
  and hides the rest, including columns the table gained since. A preset
  belongs to the table in this file. If some of its columns no longer exist,
  the panel names them.

### Changed
- **The column finder moved to Ctrl+Shift+F** (Cmd+Shift+F on macOS), so
  Ctrl+F can be find in the grid.

### Internal
- Tauri 2.12.1, DuckDB 1.10506.0, and the other compatible dependency updates.

## [26.9.6] - 2026-09-28

### Added
- **Sorting a large Parquet file shows how far it has got.** While the sort
  is prepared, Browse Data shows "Sorting... 42%" instead of "Loading...".
  The figure covers reading the file (the first half) and sorting and
  writing (the second).

### Internal
- CI compiles DuckDB once per job instead of twice: `cargo check`/`clippy`
  and `cargo build`/`test` compiled the build script in two profiles, so the
  C++ was compiled twice.

## [26.9.5] - 2026-09-28

### Added
- **Parquet files open in dblitz.** A Parquet file appears as one table named
  `data`, with the same browsing, filters, sorting, SQL editor, Structure tab
  and Excel export as a SQLite database. Queries run on an embedded DuckDB.
  The file is recognised by its contents, and `.parquet` is registered as a
  file type.
- **Read-only for Parquet, too.** The SQL editor can read the opened file and
  nothing else, and runs only a single `SELECT`.
- **Fast paging on large Parquet files.** On a 50-million-row file, a page
  loads in about 20 ms at any depth. A sort is prepared once per view (14 to
  18 s at that size) and then pages in about 5 ms.

### Internal
- Tauri 2.12 (the `tauri` crate, its plugins and the JS API and CLI),
  Vite 8.3.1 and Vitest 5.0.2.
- The filter grammar is parsed once and shared by the SQLite and Parquet
  query builders.
- The packaged-app smoke test opens a Parquet file as well as a SQLite
  database.
- `cargo run --release --example parquet_benchmark` measures Parquet paging
  through the shipped code, next to the two SQLite benchmarks.
- `cargo run --release --example format_comparison_benchmark` runs the same
  data and requests through the SQLite and Parquet backends side by side.

## [26.9.4] - 2026-09-24

### Fixed
- **After an in-app update on Windows, the database reopens even when its
  path contains spaces.** The installer restarts dblitz with the path
  unquoted, so a file in a folder such as `Shared Files - Archive` failed with
  "unable to open database file" naming only the part before the first
  space. dblitz now puts such a split path back together.

### Internal
- **Type-checking uses TypeScript 7.** `npm run check` runs
  `svelte-check --tsgo` against TypeScript 7.0.2; TypeScript 6 remains
  installed because svelte-check still needs its JavaScript API.
- **`npm run check` fails when svelte-check crashes.** svelte-check exits 0
  after a crash, for example when TypeScript 7 is missing, so the check
  passed without checking anything. A wrapper now requires the finished
  summary line.

## [26.9.3] - 2026-09-24

### Added
- **Clicking the database path in the toolbar copies it to the clipboard.**
  The path briefly reads "Path copied to clipboard" to confirm.

### Fixed
- **Text too long for its column now ends in "…".** Grid cells and column
  headers cut an over-long value off mid-character with no sign that more
  text followed, which at the right edge of the grid looked like the window
  clipping the last column.
- **Right-click menus stay inside the window.** A menu opened near the right
  or bottom edge, such as the header menu of the last column, now opens to the
  left of or above the pointer instead of running past the window border.

### Internal
- Dependency updates within their current ranges, among them
  `@sveltejs/vite-plugin-svelte` 7.3.1 and `thiserror` 2.0.21.

## [26.9.2] - 2026-09-22

### Added
- **Right-clicking a column header offers "Copy column name".** It puts the
  name on the clipboard exactly as the header shows it, unquoted. The item is
  there in every grid, including SQL results, whose header menu was empty
  until now.
- **The selection is marked across the whole grid (crosshair).** The rows and
  columns a selection spans get a light accent tint, and their column headers
  and row numbers are highlighted, so after scrolling the selected cell out of
  view it is still clear which row and column it was in. The tint is laid over
  column colors rather than replacing them.

### Internal
- Dependency updates within their current ranges, among them `tauri` 2.11.6
  and `tauri-plugin-updater` 2.12.0.

## [26.9.1] - 2026-09-17

### Added
- **Pasting a list into a column filter matches any line of it.** A text input
  drops the line breaks of pasted text, so a column copied out of Excel became
  one run-together string that matched nothing. Two or more non-empty lines now
  become a regex alternation (`A|B|C`) and the column switches to regex mode.
  Lines are trimmed, blank lines and duplicates are dropped, and regex
  metacharacters are escaped so each line matches literally. In regex mode the
  list replaces only the selected text; in text mode it replaces the filter.
  Pasting a single line behaves as before.

### Internal
- vitest 4 -> 5 and `dirs` 6 -> 7, with vitest's transform cache persisted
  across runs. No stored config path moves.
- Rust and npm dependencies updated within their semver ranges.

## [26.9.0] - 2026-09-06

### Fixed
- **Ctrl+Enter (Cmd+Enter on macOS) runs the SQL statement again.** CodeMirror's
  `defaultKeymap` binds `Mod-Enter` to `insertBlankLine`, and because it was
  listed first it won on every platform: Ctrl+Enter on Windows and Linux, and
  Cmd+Enter on macOS, inserted a blank line instead of executing. The execute
  bindings now sit at `Prec.highest`, ahead of every other keymap.
- **A database file truncated by another process now reports an error instead
  of killing the app.** The connection asked SQLite to memory-map the file, and
  `?immutable=1` means no locking, so a file shrinking under an open mapping
  (cloud sync, another tool's `VACUUM`) took the process down with SIGBUS and
  printed nothing. Without the mapping the same sequence returns "database disk
  image is malformed", which the UI can show. The mapping was also not a win:
  cold, every measured operation was faster without it.
- **Launching dblitz on a file that is already open now finds the existing
  window, whatever the path spelling (Windows).** Duplicate detection hashed
  the raw command-line argument while the window marker held the resolved
  absolute path, so `dblitz inventory.sqlite` from a shell opened a second
  window on a file the first one already had. Both readers now go through one
  resolver.
- **Per-database view settings survive a differently-spelled path (Windows).**
  The config filename was a hash of the path as typed, so `C:\Db\x.sqlite` and
  `c:\db\X.SQLITE` — the same file — kept two separate sets of column widths,
  colours and pinned filters. The key is now case-folded and slash-normalized
  on Windows and byte-exact everywhere else. Settings saved under the old key
  are still read and are migrated on the next save.
- **A regex filter naming a column that does not exist now reports an error.**
  The column was silently dropped, which left the filter matching every row —
  the opposite of what a filter that cannot be evaluated should show.
- **Regex filter semantics are now defined and tested.** NULL matches as the
  empty string, so `^$` finds blank cells; a BLOB never matches; a number
  matches the text the grid displays for it.
- **REAL values render the way SQLite renders them.** A stored `3.0` displayed
  as `3`, so a filter typed against what the grid showed did not match. Values
  now print as SQLite's own text conversion does (`3.0`, `1.0e+20`, and `-0.0`
  as `0.0`). For values needing more than 13 significant digits the two texts
  can differ in the last digits while denoting the same double, which is a
  limit of SQLite's own `%!.15g` formatting.
- **`=<number>` matches on a column with no declared type.** SQLite applies a
  column's affinity to the bound value, and a column that declares no type has
  none, so the text `42` never equalled the stored number 42. Such columns now
  compare both ways. Columns with a declared type are unchanged.
- **A first chunk that fails no longer leaves the grid claiming rows it cannot
  show.** The failure is latched for that load and the row count is zeroed;
  a cancellation does not latch.
- **Switching to Browse Data now waits for the open to succeed.** A failed open
  moved the app to the Browse tab anyway, next to its own error message.
- **The Excel export confirmation names the file it wrote.**

### Changed
- **Keyboard shortcut labels follow the platform**, showing Cmd on macOS and
  Ctrl elsewhere instead of one hard-coded spelling.
- The Reset button's tooltip now says what Shift+click does.
- Removed three backend commands the UI never called: `get_tables`,
  `get_current_path`, and the paging benchmark.

### Performance
Measured on a 5,000,000-row synthetic table unless stated otherwise.

- **Opening a large table is immediate again.** The first chunk of an unsorted
  table is served with `LIMIT`, and the rowid index is built lazily on the
  first scroll past it: 302 ms to 0.2 ms.
- **Regex filtering is roughly ten times faster.** The scan now selects only
  the columns a pattern is applied to and matches on the raw value rather than
  building a string per cell: 3.2 s to 312 ms.
- **Scrolling a filtered view no longer re-counts the table on every page.**
  Row counts are cached per table for the life of the open file, which is
  correct only because the connection is an immutable snapshot. A 500,000-row
  filtered scroll went from 297 ms to 38 ms in total, and from 40-69 ms to
  0.10-0.11 ms per page.
- **The SQL and Structure tabs no longer wait for a slow Browse Data query.**
  They read a second read-only connection to the same immutable snapshot, so a
  `SELECT 1` issued during a sort of a 5,000,000-row table answers in 0.02 ms
  instead of queueing 734 ms behind the sort.
- The global filter skips columns declared BLOB, which cannot match a text
  search (1.48 s to 1.30 s over twelve columns). Columns with no declared type
  are still searched.
- Column introspection runs once per query instead of once per helper.
- Page reads no longer clone every cell to drop the leading rowid.
- Grid scrolling is coalesced to one animation frame, chunk fetches for a range
  share one request per chunk and run at most four at a time, and the column
  list keeps a stable identity so a scroll no longer rebuilds it.
- Selection statistics are computed in a debounced effect over already-cached
  rows instead of fetching from a derived read.
- **The SQL editor is loaded on first use.** CodeMirror is no longer part of
  the initial page bundle, which cuts the entry-referenced JavaScript to under
  a third of its previous size.

### Internal
- `Cargo.lock` joined the release preflight contract. It carries the crate's own
  version and `cargo check` rewrites it after a `Cargo.toml` bump, so a
  forgotten regeneration was previously invisible — it was still on 26.8.1 when
  26.8.2 was staged. All five version files are now checked before a tag can
  create a release.
- The two benchmark examples now call the shipped query functions through the
  real read-only, immutable connection instead of re-implementing them, so they
  cannot drift from what the app runs. The public seam is `db::bench_api`.
- Every CI job has a `timeout-minutes` with the observed maximum recorded next
  to it, both workflows default to `permissions: contents: read` with write
  granted per job, and the release workflow serializes on the workflow rather
  than the ref (each tag is its own ref, so a ref-scoped group serializes
  nothing).
- The Linux build prerequisites live in one file, `.github/tauri-linux-deps.txt`,
  read by all four apt steps. The gate workflow had been installing
  `libappindicator3-dev` while the release workflow installed
  `libayatana-appindicator3-dev`.
- The release preflight script's main-module guard compared URLs by string, so
  from any path containing a space or reached through a symlink it exited 0
  without running a single check, and the workflow read that as a pass. It now
  uses `import.meta.main`, and the workflow additionally requires the script's
  success line in the output.
- The smoke test has an overall deadline, a per-request timeout, and forwards
  the WebDriver process's stderr; a missing `tauri-driver` used to surface as an
  unhandled exception.
- `Cargo.toml` declares `license = "MIT"`, matching `package.json` and
  `LICENSE`.
- Dependencies refreshed for the release: Rust 1.98.1, CodeMirror
  `@codemirror/state` 6.7.1 → 6.7.4, `@codemirror/view` 6.43.9 → 6.43.11 and
  `@codemirror/search` 6.7.1 → 6.7.2 (the SQL editor), and the Tauri plugins
  `updater` 2.10.1 → 2.11.0, `dialog` 2.7.2 → 2.7.3 and `opener` 2.5.4 → 2.5.5
  on both the Rust and the JavaScript side. SQLite/`rusqlite` and the Tauri
  core are unchanged.

## [26.8.2] - 2026-08-29

Fixes from a full-codebase deep review (3 blockers, 3 warnings, 1 nitpick — all
addressed).

### Fixed
- **Copying cells that contain a tab or a newline no longer corrupts the paste.**
  The clipboard payload was a raw `join("\t")` / `join("\n")`, so SQLite text
  holding a tab, LF or CRLF became extra spreadsheet columns or extra rows while
  the copy reported success. Selections are now serialized as both an HTML table
  (which spreadsheets prefer, and where a delimiter inside a cell cannot split
  it) and RFC 4180-quoted tab-delimited text, with round-trip tests for tab, LF,
  CRLF and quotes.
- **Exporting a selected column from a SQL result with duplicate column names no
  longer applies the wrong column's type.** Selection data carried only the
  sliced header names, so type recovery searched the result columns by name from
  index 0. For `SELECT a.value, b.value` typed `INTEGER, TEXT`, selecting only
  the second column resolved the first, and text such as `00123` was written to
  the workbook as the number 123. Selections now carry their source column
  indices and types are recovered by position.
- **The Structure tab can no longer show one table labelled with another table's
  columns.** Clicking table A then B while A's request was in flight published
  whichever response arrived last, and a raw-schema response from a closed
  database could repopulate the panel after a session reset. Both reads now
  capture a request token and the database generation before awaiting, and
  publish only if neither has moved.
- **A relative database path on the command line opened the wrong file.**
  `dblitz inventory.sqlite` passed `argv[1]` through untouched, producing the
  URI `file:/inventory.sqlite?immutable=1` — the filesystem root, not the
  shell's working directory. Launch arguments are now resolved to an absolute
  path before anything uses them.

### Changed
- **The release workflow proves the tag matches the tree before creating a
  release.** A new `preflight` job blocks draft creation until the tag is valid
  CalVer and agrees with `package.json`, both `package-lock.json` entries,
  `Cargo.toml`, `tauri.conf.json`, and a dated `CHANGELOG.md` heading. Until
  now a `v26.8.2` tag on 26.8.1 manifests would have published 26.8.1 artifacts
  and updater metadata as 26.8.2, with nothing red anywhere.
- **BUILD.md stages release commits by explicit pathspec.** Both the main recipe
  and the quick reference said `git add -A`, which can sweep unrelated or
  untracked work into a commit in a public repository. A test rejects blanket
  staging in the release instructions.
- Corrected the `saveViewConfig` doc comment, which claimed the backend rejects
  a path that is no longer open. It deliberately accepts one, because a save can
  legitimately outlive its database session.

## [26.8.1] - 2026-08-23

Fixes from a full-codebase deep review (4 blockers, 2 warnings, 1 nitpick — all
addressed).

### Fixed
- **Tables with generated columns no longer lose columns or mis-page rows.**
  Column discovery used `PRAGMA table_info`, which SQLite deliberately omits
  generated columns from, while every query reads `SELECT *`, which returns
  them. Three consequences, all silent: the grid rendered fewer columns than the
  rows carried; a regex filter on a column sitting after a generated one matched
  the wrong column's values; and — the serious one — a column legally named
  `rowid` was invisible to the check for whether it shadows the real rowid, so
  paging keyed itself off that column's duplicate, non-monotonic values.
  Measured on a 250-row table with `rowid AS (n % 2)`: rows came back grouped by
  the generated value and 50 of the 250 never appeared at all. All introspection
  now goes through `PRAGMA table_xinfo`, and the Structure tab lists generated
  columns with contiguous `cid`s to match.
- **The portable `dblitz.exe` no longer offers an update it cannot install.**
  The updater treated every non-Linux build as replaceable in place, so the
  portable exe showed **Install and restart** — which runs the NSIS installer,
  producing a second, *installed* copy at the new version while the file the
  user launches stays old. It now reads the installer's recorded
  `InstallLocation` from the registry and compares it against the running
  executable's directory; anything it cannot establish counts as portable, which
  is the direction that costs a manual download rather than a silent no-op.
  README.md has promised this behaviour since the updater shipped.
- **View settings can no longer be saved against the wrong database.** Every
  filter pin, column resize and sort change fires a background save, and the
  backend chose the destination from whichever database happened to be open when
  the request reached the threadpool. Opening a second database could therefore
  write the first one's settings under the second one's key, and two saves in
  one database could land out of order and let an older snapshot overwrite a
  newer one. Saves are now serialized, carry a detached copy of the config and
  the database path captured when the change was made, and the backend writes to
  the path it was given.

### Changed
- **A macOS release build with missing signing secrets now fails instead of
  publishing.** The check required two of the six Apple values, and both the
  notarization and artifact-verification steps were conditioned on the signing
  identity being non-empty — so a rotation that dropped any one secret skipped
  the very gates written to catch it and published an unnotarized build that
  Gatekeeper rejects. All six are now required in `tstone-1/dblitz`, the
  verification runs on every canonical macOS leg regardless, and forks keep
  their ad-hoc unsigned path.
- **Every GitHub Actions `uses:` is pinned to a full commit SHA.** The release
  build job holds the updater's minisign private key, the Apple credentials and
  a contents-write token, and a mutable tag — `dtolnay/rust-toolchain@stable` is
  a branch — decided which code received them. Pinning does not make an action
  trustworthy; it makes an upstream change arrive as a reviewable diff. A
  monthly Dependabot group advances the pins so they cannot rot silently.
- The Linux build is checked locally before tagging now. A `cfg`-gated import
  compiled clean on Windows and failed the Linux release leg under
  `-D warnings`; the release workflow's quality gate caught it before anything
  was published, and `AGENTS.md` records how to run that leg from this machine.
- Dependencies refreshed for the release: Rust 1.98.0, `rust_xlsxwriter` 0.96 →
  0.99, and the usual transitive `cargo update` / `npm update` sweep. Both
  held-back npm majors stay held and are genuinely blocked — `typescript` 7 by
  `@sveltejs/kit`'s and `svelte-check`'s peer ranges (`^5 || ^6`), and
  `@types/node` 26 by `.nvmrc` pinning the runtime to Node 24.

## [26.8.0] - 2026-08-05

Fixes from a follow-up full-codebase deep review (0 blockers, 2 warnings,
5 nitpicks — all addressed).

### Added
- **CI now smoke-tests the packaged app.** A new Linux job builds the real
  binary, launches it under WebDriver against a generated fixture database, and
  asserts a grid row actually renders — proving bundled assets load, the launch
  argument reaches the backend, IPC round-trips, and the grid paints. This is
  the only check that crosses the webview↔IPC seam; every unit test runs below
  it. A workflow-pinning test fails if the job or its steps are dropped. Its
  limits were measured, not assumed: the job does not catch removal of the
  `connect-src` CSP directive on Linux, which would need a Windows leg — the
  workflow and script say so where someone would otherwise rely on it.

### Fixed
- **Switching tables quickly can no longer overwrite saved column widths.**
  Selecting a table with no saved widths and then clicking another table before
  the first one finished loading could persist auto-fit widths — measured from
  the second table's grid, or from its bare headers — into the second table's
  config, silently discarding widths the user had sized by hand. The auto-fit
  decision now checks that its table is still the selected one.
- **The update bar now says "Installing…" while the install is actually
  running.** The download and the install happen inside one plugin call, and
  the bar previously showed a progress bar frozen at 100% during the install,
  flashing "Installing…" only for the instant before the restart. The phases
  now switch when the download hands over to the install.
- **A failed view-config save no longer strands a temp file.** Config writes go
  through a write-then-rename so a crash can never tear the file; a write that
  itself failed (disk full) left its uniquely-named `.tmp` file behind on every
  attempt, with nothing that ever collected them. The failure path now cleans
  up after itself.
- **The loading indicator can no longer stick on after a database switch**
  interrupts an in-flight table load.

### Changed
- **Filtering with a regex now scrolls as fast as any other filter.** Serving
  one chunk of a regex-filtered view used to re-scan the whole table and re-run
  the pattern over every row — and every further scroll chunk did it again, so
  browsing got slower the further down it went. The matched rows are now
  materialized once per view and pages are served from that set, the same
  mechanism sorted and text-filtered views already used. (Tables without an
  addressable rowid keep the previous behavior.)
- **The Open dialog now offers an "All Files" fallback filter.** A SQLite
  database is identified by its header, not its name — files like `data.bin`
  or `cache.dat` could previously not be opened through the dialog at all.
- **Opening a database from the OS (double-click, Dock, CLI) while another is
  open no longer closes it first.** The open path swaps the connection
  atomically either way; the extra close only added a second loading cycle and
  made the OS route behave differently from the toolbar's.

## [26.7.7] - 2026-07-29

Includes fixes and refactors from a full-codebase deep review (0 blockers,
7 warnings, 8 nitpicks — all addressed).

### Fixed
- **Opening a database that is already open no longer does nothing (Windows).**
  dblitz keeps one window per database file, so launching it again on a file it
  already has open brings that window forward instead of opening a duplicate.
  When Windows' foreground lock denied that — which it does whenever another app
  owns the foreground, i.e. every double-click from Explorer and every launch
  while a full-screen app has focus — the second launch exited silently: no
  window, no message, nothing. It read as dblitz refusing to open the file, with
  the real window sitting buried behind other windows the whole time. The
  existing window's taskbar button now flashes until you bring it up.
- **Double-clicking a database file now opens it (macOS).** File associations
  were declared, but macOS delivers document opens as Apple events rather than
  command-line arguments, and dblitz only ever read the latter — so
  double-clicking an associated file (or picking one from the Dock's
  "Open Recent" menu, which dblitz itself populates) launched the app with
  nothing opened and no error. Both routes now open the file, whether dblitz is
  already running or not, including the cold-launch window where the event
  arrives before the page is ready to receive it.
- **Copying a very large selection can no longer spuriously fail.** Copy and
  export assembled their rows out of the shared scroll cache, and the fetches
  for not-yet-loaded rows could evict already-cached in-range rows mid-assembly
  — so a Ctrl+A copy on a 100k-row table after some scrolling could throw
  "Selection contains rows that could not be loaded" for a copy that should
  have worked. Multi-chunk selections now assemble from an eviction-proof
  snapshot, the same mechanism the very largest selections already used.
- **Cancelling a SQL statement no longer flashes an unrelated error.** The
  cancel also interrupts an in-flight Browse Data chunk fetch (one engine, one
  cancel switch), and that interruption surfaced as a red error banner even
  though the grid refetches the chunk by itself on the next render. It is now
  silent.
- **Selecting everything no longer stalls on redundant bookkeeping.** The
  selection-stats bar scanned every cell of a selection (up to 100k rows times
  every column) inside the render pass to derive counts it had already been
  handed precomputed; the scan now stops as soon as it has learned what the
  counts cannot tell it.
- **Error messages say what dblitz was doing.** Counting rows, loading columns,
  the schema and the table list, exporting to Excel, and opening a database now
  prefix their errors with the operation and the object involved, instead of
  surfacing a bare SQLite message with no context.

### Changed
- **The app-global banners (errors, notices, update offers) moved out of the
  toolbar** into their own component mounted by the page, so their placement is
  an explicit layout decision instead of an accident of the toolbar's internal
  markup order. No visual change.
- **Push/PR CI now runs the production build**, closing the gap where a
  bundle-time breakage that type-checking cannot see would first surface after
  a release tag was already pushed. A test parses the workflow file and fails
  if the push gates ever drift below the release gates again.
- Internal cleanups with no user-visible change: the "reset this tab when a new
  database session starts" idiom, hand-copied across three tabs with the same
  subtle reactivity footgun re-explained at each site, extracted into one
  tested factory; the frontend/backend filter-operator lists pinned by a
  source-parsing lockstep test (the same mechanism that already guards the
  color presets); the IPC argument types for table queries tightened to match
  the Rust contract exactly; the pin-state type defined once instead of three
  times; DataGrid's grouped props referenced directly instead of through an
  alias layer; the deliberately-duplicated default view config made a shared
  factory with its aliasing rationale written down; the SQLite interrupt handle
  now swaps inside the same critical section as the connection it belongs to;
  and AGENTS.md's tap-token recovery command corrected to a flag that exists.
- Tests: 29 added across both languages (frontend 147 → 162, backend
  124 → 138), including regression tests for every fix above.

## [26.7.6] - 2026-07-25

### Added
- **macOS builds are signed with a Developer ID identity and notarized by
  Apple.** Downloading the `.dmg` from the releases page and opening it now just
  works — no more "dblitz is damaged and can't be opened", and no
  `xattr -dr com.apple.quarantine` incantation. Installing through the Homebrew
  cask was already free of that error, because the cask stripped the quarantine
  flag itself; this fixes the direct download, which the cask could never help.
  Windows builds remain unsigned and still raise a SmartScreen warning on first
  launch.
- **dblitz updates itself.** About ten seconds after launch it checks the GitHub
  releases page; when a newer version exists a bar offers **Install and restart**,
  and dblitz downloads, verifies, installs and relaunches into the new build. A
  one-time notice on the next launch confirms the update landed. Every payload is
  signed with a minisign key and verified against the public key built into the
  app before anything is installed — a control independent of the macOS code
  signature above, and the only one on the update path for Windows and Linux.
- **Settings → Updates**, with the running version, a manual **Check for
  updates** button, and a **Check at startup** opt-out (stored in `app.json`).
  The startup check is silent when it fails — an offline user is not nagged about
  something they didn't ask for and can't act on. A manual check always reports
  an outcome, including "dblitz is up to date".
- **Installs that can't self-update say so** rather than offering a button that
  cannot work: a Linux `.deb`/`.rpm` (the Tauri updater can only replace an
  AppImage) still gets told a new version exists, with a link to the release
  instead of an Install button.

### Changed
- **The release build matrix now runs serially.** `tauri-action` assembles the
  updater's `latest.json` by read-modify-write against the release asset, and
  that is not atomic — with four legs running at once, two of them macOS, several
  could read the same pre-merge state and the last upload would silently drop the
  others' platform entries. Nothing failed; the release just quietly updated one
  platform. Serializing costs wall-clock time and nothing else.
- **An intermittently failing test no longer reddens release builds.** Three test
  fixtures named their temp database from the current time in nanoseconds, which
  is not unique when `cargo test` runs them on parallel threads — two could land
  on the same filename and the second would fail with "table users already
  exists", then pass on re-run. They now share one helper that derives the name
  from the process id and a counter, so it is unique by construction.

## [26.7.5] - 2026-07-24

Fixes and refactors from a full-codebase deep review (0 blockers, 12 warnings, 10 nitpicks — all addressed).

### Security
- **Ad-hoc SQL can no longer change connection behavior through PRAGMAs.** Configuration PRAGMAs count as "read-only" statements in SQLite, so the Execute SQL tab could run e.g. `PRAGMA case_sensitive_like=1` or `PRAGMA reverse_unordered_selects=1` on the shared connection — silently making Browse Data filters case-sensitive or letting unsorted pages duplicate/skip rows until the file was reopened. The read-only authorizer now allows only harmless introspection PRAGMAs (`table_info`, `index_list`, …) and denies everything else; the app's own open-time tuning runs before the authorizer is installed, so it can neither be replayed nor undone from the SQL tab.

### Added
- **The Execute SQL tab has a Cancel button.** While a statement is running, Execute becomes Cancel and stops the query with SQLite's engine-level interrupt (the machinery added in 26.7.3, previously reachable only via Browse Data side effects). Rows fetched before the cancel are shown, as with any mid-run error.

### Fixed
- **Execute SQL results no longer survive a database switch.** Switching files reset Browse Data and Structure (26.7.3) but left the SQL tab showing the previous database's result rows under the new database's context. The result pane now clears on any switch; the typed SQL text is kept.
- **Reopening the already-open file now works as a full refresh.** Picking the open file again via Open/recents reopened the backend connection but left the frontend's cached rows and schema untouched, so external changes never appeared. Every successful open now publishes a fresh session — rows, schema, and auto-select all reset, same path or not.
- **Scrolling while a filter or sort change is pending can no longer mix states in the grid.** Chunk fetches triggered by scrolling read the *live* filter/sort state while the cache epoch only advanced when the debounced reload ran — so typing a filter and scrolling immediately (or sorting while a filter cell held a bare operator like `<`) could interleave old and new rows in one view. Fetches now use an immutable per-reload snapshot, and sorting always reloads (incomplete filter segments are ignored rather than blocking the reload).
- **A cancelled table-index build no longer degrades that table permanently.** Interrupting the rowid-index build (switching tables, cancelling) cached the truncated index, silently forcing slow OFFSET paging for deep pages until the file was reopened — and a genuine mid-scan error (e.g. corruption) vanished. Errors now abort without caching and are logged.
- **Closed a narrow race when opening a database.** The new connection was published before the old ordering caches were cleared, so a query already waiting on the connection lock could serve one page of stale rowids against the new file. Cache clear and connection swap now happen atomically.
- **Ctrl+Enter can no longer double-run a statement.** The Execute button was disabled while running but the editor keybinding wasn't guarded; a second Ctrl+Enter queued a duplicate execution and history entry.
- **Stale Excel exports are cleaned up.** `dblitz_export_*.xlsx` files older than 7 days are swept from the export folder on the next export instead of accumulating forever.

### Changed
- **The frontend↔backend boundary is now typed.** All 21 Tauri command call sites go through typed wrappers in a single module (`src/lib/ipc.ts`) that also owns the Rust-mirroring types, so a renamed command or field is a compile error instead of a runtime surprise.
- **One shared context-menu component** replaces four hand-copied backdrop/positioning implementations across the grid and browse views, and the pin-menu labels come from one tested helper instead of two duplicated ternaries.
- **DataGrid's API shrank from 24 props to 13** by grouping filtering, column operations, and pinning into cohesive optional objects — the static (SQL-results) mode contract is now explicit rather than implied by which of 21 optional props are omitted.
- Internal cleanups with no user-visible change: per-database config persistence refactored behind a single `ConfigStore` (removing nine duplicated function pairs), `pinnedFilters` fully dependency-injected like its sibling modules, SQL error results built by one helper, the debug benchmark shares the real paging SQL instead of a drifting copy, dead code removed, and the frontend's reload/cancellation protocol is documented in one canonical place.
- Tests: 19 added across both languages (frontend 98 → 111, backend 95 → 101), including the first direct tests for schema introspection and regression tests for every fix above.

### Dependencies
- Refreshed npm and Rust dependencies to latest compatible releases (`@sveltejs/kit` 2.70.1, `svelte` 5.56.7, `vite` 8.1.5, `tauri-plugin-dialog` 2.7.2, `tokio` 1.53.1, `thiserror` 2.0.19, and other patch/minor bumps). TypeScript remains on 6.x (SvelteKit peer range). CI workflow actions aligned at `checkout@v5`/`setup-node@v5`.

## [26.7.4] - 2026-07-13

### Fixed
- **Query cancellation now remains responsive while SQL is running.** Long-running database commands execute away from Tauri's main-thread command dispatcher, so the later cancellation request can reach SQLite instead of waiting behind the query it is meant to stop.
- **Rapidly opening multiple databases can no longer mix frontend and backend state.** Open transactions are serialized and only the newest request may publish its path, schema, configuration, and table metadata.
- **Copying or exporting a 100,000-row selection no longer fails at chunk boundaries.** Bulk row materialization is independent of the bounded scrolling cache, so loading a range wider than the cache cannot evict its own first chunk before assembly.
- **Capped statistics remain exact for disjoint selections.** Distinct selected row and column counts now come from the complete rectangle union instead of extrapolating a sampled dense prefix across the unscanned tail.

### Changed
- Refreshed npm and Rust dependencies to their latest compatible releases. TypeScript remains on 6.x because the current SvelteKit peer range does not yet support TypeScript 7.

## [26.7.3] - 2026-07-10

Fixes from a full-codebase deep review (1 blocker, 15 warnings, 7 nitpicks; the one structural refactor flagged — consolidating the query.rs ordering caches — is deliberately deferred to its own change).

### Fixed
- **Switching databases no longer leaves the previous database's rows on screen.** Opening a different file from the toolbar or the recents menu updated the title, sidebar, and Structure tab but left the Browse grid showing — and querying — the previously open database's table; if both databases had a same-named table, freshly loaded rows could silently mix with stale ones in a single grid. All per-database view state (selected table, columns, filters, sort, row cache) now resets whenever the open file changes, in both Browse Data and Structure. The single-table auto-select still fires after the reset.
- **Cancelling now interrupts a long-running SQL statement instead of freezing the app.** An Execute SQL query that ground away inside the engine without producing rows (e.g. a runaway recursive query) held the app's single database connection hostage — every tab showed "Loading..." forever and only killing the app helped. Cancellation now uses SQLite's engine-level interrupt, and the Execute SQL result loop honors cancellation between rows like Browse always did.
- **Tables with a user-defined column named `rowid` page correctly.** SQLite lets a real column shadow the built-in `rowid`; the fast scrolling paths then keyed pages off that user data, which could return duplicated, missing, or misordered rows with no error. dblitz now picks an unshadowed alias (`rowid`/`_rowid_`/`oid`) and falls back to plain OFFSET paging when all three are shadowed.
- **Text cells containing invalid UTF-8 no longer show up as NULL.** SQLite doesn't enforce UTF-8 in TEXT columns; such cells were silently rendered and exported as if they were NULL. They are now decoded lossily (invalid bytes become the U+FFFD replacement character), so the data stays visible.
- **The selection status bar is honest about its 100,000-row scan cap.** Selecting more rows than the cap used to report "100,000 rows" for any larger selection and compute Sum/Avg/Min/Max over only the scanned window with no hint. It now reports the true row count and marks the aggregates unavailable with a "first 100,000 rows scanned" note instead of showing silently partial numbers.
- **Excel export edge cases.** The most negative 64-bit integer no longer breaks the number-vs-text precision decision; duplicate result column names can no longer collide with an existing `_2`-suffixed name (which made the export fail).
- **SQL-tab Excel exports keep numeric columns numeric.** Exports from Execute SQL results typed every cell as text; declared column types are now carried through, matching Browse exports.
- **Partial SQL results are shown when a query fails mid-run.** The backend already returned the rows fetched before the error; the frontend now displays them under the error banner instead of discarding them.

### Changed
- **Settings files are written atomically** (write-temp-then-rename), so a crash mid-save can no longer corrupt the recents list, export folder, or per-database view settings.
- **View-settings save failures are surfaced.** If per-database settings can't be written (e.g. unwritable config folder), a notice appears once per session instead of the failure being silently logged to the console.
- **Row and ordering caches are bounded.** The backend keeps sorted/filtered ordering caches only for the table currently being browsed; the frontend grid caps its cached chunks with LRU eviction. Long sessions across several huge tables no longer accumulate unbounded memory.
- **Persisted column colors and labels are validated** on load and save against the preset palette (and a length cap), the same way the window tint already was.
- CI now compiles and tests the backend on macOS as well, so macOS-only code can no longer break for the first time during a tagged release build.

### Documentation
- README: removed the stale "last selected table" claim (the persisted field was removed in 26.6.3) and documented the immutable-snapshot precondition — a database file must not be modified by another program while dblitz has it open (WAL databases in active use can show stale data).
- BUILD.md: the pre-release checklist now runs the full `npm run quality` gate (tests and formatting included) instead of only typecheck and clippy.

## [26.7.2] - 2026-07-09

### Dependencies
- **Refreshed dependencies to latest compatible versions and cleared the `cargo audit` errors.** cargo: `quick-xml 0.39.4 → 0.41.0` (resolves RUSTSEC-2026-0194 and RUSTSEC-2026-0195 — a transitive dependency via `plist`, unreachable in dblitz since it never parses XML, but the audit is now error-free), plus `plist 1.9.0 → 1.10.0`, the `zbus` stack `5.16 → 5.17`, the `zvariant` stack `5.12 → 5.13`, and patch bumps to `bytes`, `cc`, `crossbeam-channel`/`-utils`, `dbus`, `hashlink`, `memchr`, `rustc-hash`, `rustversion`, `tendril` (`utf-8` dropped from the tree). npm: `@sveltejs/kit 2.61.1 → 2.69.2`, `svelte 5.55.9 → 5.56.4`, `svelte-check 4.4.8 → 4.7.2`, `vite 8.0.14 → 8.1.4`, `vitest 4.1.7 → 4.1.10`, `@tauri-apps/api 2.11.0 → 2.11.1`, `@tauri-apps/cli 2.11.2 → 2.11.4`, `@types/node 25.9.1 → 26.1.1`, `@sveltejs/vite-plugin-svelte 7.1.2 → 7.2.0`, and the `@codemirror/*` packages. `npm audit` clean; `cargo audit` clean aside from the known allowed gtk-rs Linux transitive advisories. TypeScript is held at `6.x` — `7.0` (the native compiler rewrite) is not yet supported by the Svelte language-tools/`svelte-check` toolchain.

## [26.7.1] - 2026-07-09

### Added
- **macOS Dock "Recent" / "Open Recent" now populates.** Opening a database registers it with macOS via `NSDocumentController`, so it appears in the Dock icon's right-click menu and the app's **Open Recent** menu — the AppKit counterpart to the Windows jump list, which had no macOS equivalent before. The list builds going forward, so only databases opened with this build (or later) appear. The in-app recents dropdown (toolbar chevron) is unchanged.

## [26.7.0] - 2026-07-02

### Security
- **Hardened the read-only guarantee against `ATTACH`/`DETACH` at the SQLite engine level.** dblitz refuses `ATTACH`/`DETACH` so a query can never reach beyond the file you opened. That refusal used to be a text check on the SQL you typed, which could be slipped past with a leading comment or semicolon (e.g. `;ATTACH ...`). It is now enforced by a SQLite authorizer that runs on the *parsed* statement inside the engine, so no such prefix trick can bypass it; the friendly error message is kept for the common cases. Stray `BEGIN`/`SAVEPOINT` statements are refused for the same reason — the connection is read-only, so they only left untidy transaction state behind.

### Fixed
- **Excel export writes non-finite numbers as text.** A numeric-typed column holding the text `inf`, `-inf`, or `nan` was exported as an invalid numeric cell; it is now written as text, so the exported workbook always opens cleanly.
- **Unloading a database frees all cached row ordering.** After Unload, the cache backing filtered-and-sorted scrolling stayed resident until the next database opened; it is now released immediately, alongside the other paging caches.

### Changed
- **Release publishing waits for every platform build to succeed.** The GitHub release is now created as a draft and only published once the Windows, macOS, and Linux builds finish, so a failed build can no longer leave a live release with missing downloads.
- Query and view-config errors now carry more context (the table or file involved) when surfaced.

### Dependencies
- npm: `@sveltejs/kit 2.68.0 → 2.69.0`, `@types/node 26.0.1 → 26.1.0`, `vite 8.1.0 → 8.1.3`. cargo: `tauri 2.11.3 → 2.11.5`, `tauri-runtime-wry 2.11.3 → 2.11.4`, `time 0.3.51 → 0.3.53`, `time-macros 0.2.30 → 0.2.31`, `zlib-rs 0.6.4 → 0.6.5`, `embed-resource 3.0.9 → 3.0.11`, `libredox 0.1.17 → 0.1.18`. Enabled the `rusqlite` `hooks` feature to back the ATTACH/DETACH authorizer above. `npm audit` clean; `cargo audit` clean aside from the known allowed gtk-rs Linux transitive advisories and a not-reachable `quick-xml` advisory pulled in transitively by Tauri's build tooling (dblitz never parses XML/plist).

## [26.6.10] - 2026-06-29

### Added
- **Ctrl+Click multi-cell selection (disjoint selection).** You can now build a non-contiguous selection by holding Ctrl (or Cmd) and clicking — or Ctrl+dragging — additional cells and blocks, the way Excel and DB Browser for SQLite do. Ctrl+Click on a standalone single cell toggles it back off. Click+drag and Shift+Click still select a contiguous rectangle. The selection outline now traces the perimeter of the whole union, so scattered blocks and overlaps render cleanly. The status-bar stats (rows/cols, Sum/Avg/Min/Max) count only the selected cells, and Copy / Copy with headers / Open in Excel serialize the selection's bounding box with unselected cells left blank and fully-empty rows dropped.

### Dependencies
- Refreshed dependencies to latest versions. npm: `@types/node 25.9.4 → 26.0.1` (now tracks the current Node type definitions). cargo: `anyhow 1.0.102 → 1.0.103`, `camino 1.2.3 → 1.2.4`, `cc 1.2.64 → 1.2.65`, `hybrid-array 0.4.12 → 0.4.13`, `js-sys`/`web-sys 0.3.102 → 0.3.103`, `log 0.4.32 → 0.4.33`, `open 5.3.5 → 5.3.6`, `quote 1.0.45 → 1.0.46`, `time 0.3.49 → 0.3.51`, `time-macros 0.2.29 → 0.2.30`, `uuid 1.23.3 → 1.23.4`, the `wasm-bindgen` stack `0.2.125 → 0.2.126`, and `zlib-rs 0.6.3 → 0.6.4` (`pathdiff` dropped from the tree). `npm audit` clean; `cargo audit` clean aside from the known allowed gtk-rs Linux transitive advisories.

## [26.6.9] - 2026-06-19

### Changed
- **Suppressed browser-style chrome that added no value in a desktop viewer.** Right-clicking anywhere outside an editable field (e.g. the file-path text top-left) used to pop the webview's native context menu — Back, Reload, Save As, Print — none of which make sense here. The native menu is now blocked everywhere except text inputs, the label field, and the SQL editor, where Cut/Copy/Paste/Select All are still useful. The app's own context menus (grid cells, column headers, filter pins) are unaffected.
- **Disabled web-page text selection across the app chrome.** Toolbar text, tab labels, and context-menu item labels were selectable like a web page (e.g. you could highlight "Open in Excel" in the cell menu). Text selection is now limited to where you actually type — filter inputs, the window label, and the SQL editor. Grid cells keep their own cell selection plus Copy / Copy with headers, so nothing about copying data changes. This rounds out the native-feel cleanup begun in 26.6.7–26.6.8.

### Dependencies
- Refreshed dependencies to latest compatible versions: `nanoid 3.3.12 → 3.3.13`. `npm audit` clean; `cargo audit` clean aside from the known allowed gtk-rs Linux transitive advisories. (`@types/node 26.0.0` is held back — it tracks the Node runtime, which is on v24 here.)

## [26.6.8] - 2026-06-19

### Fixed
- **Ctrl+C copies the selected cell again after a stray text selection on the toolbar.** Clicking the file-path text top-left and pressing Ctrl+A triggers the webview's document-wide "select all", which text-selects the toolbar (the tab labels, Unload, Settings). Because grid cells are `user-select: none`, clicking a cell afterwards did not collapse that selection, so the Ctrl+C handler saw a live text selection and deferred to native copy — copying the toolbar text instead of the cell value. Mousing down on a cell now clears any leftover document text selection, so the grid copy wins. This is a second leg of the Ctrl+C copy issue first addressed in 26.6.7.

## [26.6.7] - 2026-06-19

### Fixed
- **Ctrl+C now copies the selected cell(s) regardless of Caps Lock or Shift.** The grid's copy shortcut compared the pressed key against a lowercase `'c'`, but with Caps Lock on (or Shift held) the webview reports the key as `'C'`, so the keystroke was rejected and nothing was copied — while right-click → Copy kept working because it bypasses the keyboard handler. The Ctrl+C, Ctrl+A (select all cells), and Ctrl+F (find column) shortcuts now match their keys case-insensitively.

### Dependencies
- Refreshed dependencies to latest compatible versions: `@sveltejs/kit 2.65.2 → 2.66.0`, `@types/node 25.9.3 → 25.9.4`, and the `camino 1.2.2 → 1.2.3` cargo lockfile patch. `npm audit` clean; `cargo audit` clean aside from the known allowed gtk-rs Linux transitive advisories. (`@types/node 26.0.0` is held back — it tracks the Node runtime, which is on v24 here.)

## [26.6.6] - 2026-06-18

### Added
- **Configurable "Open in Excel" export folder**. Settings now has an *Excel Export Folder* control where you can pick the directory exported `.xlsx` workbooks are written to. Previously every export landed in the OS temp folder (`%LocalAppData%\Temp` on Windows); that remains the default, and exports fall back to it automatically if the chosen folder is later deleted, renamed, or on an unmounted drive. The choice is stored app-wide in `app.json`.

### Performance
- **Filtered, sorted views no longer lag while scrolling.** With an active column/global filter plus a sort, every scroll chunk used to re-run the whole `WHERE` + `ORDER BY` + `LIMIT/OFFSET` query — and because `OFFSET` grows as you scroll, deep pages got progressively slower (visible jank when fling-scrolling). The matching rowids are now materialized once in display order and cached per (filter+sort) signature, so each chunk becomes a rowid lookup. In a 500k-row benchmark (filter matching 250k, sorted on an unindexed column), per-page fetch dropped from ~55–98 ms to ~0.1 ms (roughly 500–900× per page) after a one-time ~57 ms build. The exact match count now comes from that cached list, so the frontend also stops firing a separate `count_rows` scan for filtered views. (`WITHOUT ROWID` tables fall back to the previous offset path.)
- **Read-only connection tuning** for faster reads on large databases. Since the file is opened as a frozen immutable snapshot, the connection now enables memory-mapped I/O (`PRAGMA mmap_size`, up to 1 GiB, capped at file size) to skip `read()` syscalls and the pager's double-buffer copy, and keeps sort/temp-b-tree scratch in RAM (`PRAGMA temp_store=MEMORY`) so a non-indexed `ORDER BY` over a filtered view never spills to a temp file. No new sidecar files are created.

### Dependencies
- Refreshed dependencies to latest compatible versions: Tauri stack `2.11.2 → 2.11.3` (plus `tauri-build`/`-codegen`/`-macros`/`-runtime`/`-utils` `2.6.2 → 2.6.3`), `tray-icon 0.23.1 → 0.24.1`, `bytes`, `syn`, `muda`, `getrandom`, `web_atoms`, and npm patch bumps (`@sveltejs/kit 2.65.2`, `@tauri-apps/api 2.11.1`, `@codemirror/search 6.7.1`, `vitest 4.1.9`). `npm audit` clean; `cargo audit` clean aside from the known allowed gtk-rs Linux transitive advisories.

## [26.6.5] - 2026-06-15

### Fixed
- **Rows no longer render with squished height on very large tables**. Once a table is big enough to trigger virtual-spacer compression (about 770k+ rows), the grid scaled each rendered row's vertical position down by the compression ratio, collapsing rows to a fraction of their height (e.g. ~11px instead of 26px). Rows in the visible window are now positioned at their true height, anchored to the current scroll offset, with no change to uncompressed (smaller) tables.

### Internal
- Added regression tests covering true row-height spacing inside a compressed spacer, scale=1 backward compatibility under arbitrary scroll offsets, and the last row's bottom edge landing exactly on the spacer height at maximum scroll.

### Dependencies
- Refreshed dependencies to latest compatible versions: cargo lockfile patch/minor bumps (`wasm-bindgen 0.2.125`, `time 0.3.49`, `brotli 8.0.4`, `js-sys`/`web-sys 0.3.102`, and others) plus npm patch/minor updates. `npm audit` and `cargo audit` are clean (only the known allowed Tauri/Linux GTK transitive advisories).

## [26.6.4] - 2026-06-11

### Fixed
- **Execute SQL now rejects comment-prefixed ATTACH/DETACH statements**. The read-only SQL gate strips leading SQL comments before checking the first executable token, closing a bypass that could attach or create other SQLite files.
- **Column filters now treat `%`, `_`, and `\` as literal text** by escaping LIKE patterns with an explicit SQLite escape character.
- **Rowid-index construction now observes query cancellation** so a superseded first browse of a huge table can stop instead of holding the connection until the full scan finishes.
- **Selection truncation messages now render as notices, not errors**. Copy/export warnings use a separate notice channel instead of the red error bar.

### Changed
- **DataGrid now uses an explicit static/virtual mode contract** and delegates Excel export/error/notice handling to its owners, keeping app-layer IPC out of the grid component.
- **Table view-config updates now go through one helper** so sorting, widths, visibility, colors, ordering, and pinned filters all republish config consistently.
- **CI now compiles and tests the Windows backend code path** with a `windows-latest` backend job.

### Internal
- Added regression tests for comment-prefixed ATTACH rejection, literal LIKE escaping, filter parameter ordering, range filters, row counting with filters, rowid-index cancellation, pinned-filter reset behavior, and XLSX duplicate-header deduping.
- Strengthened Rust/TypeScript drift checks by parsing the opposite side's source for tint presets and filter operators.
- Removed duplicated column ordering logic, raw virtual-row cache exposure, unused virtual-row helper exports, and dead XLSX export branches.
- Updated BUILD.md release-check commands and component-layout notes.

### Dependencies
- Bumped npm lockfile entries to latest compatible patch/minor versions (`@sveltejs/kit 2.65.0`, `@types/node 25.9.3`) and pinned Rust manifest patch versions for `rusqlite 0.40.1` and `tauri-plugin-opener 2.5.4`. `npm audit` is clean; `cargo audit` reports only the known allowed Tauri/Linux GTK/unic transitive advisories.

## [26.6.3] - 2026-06-10

### Fixed
- **UNC network-share database paths now open correctly**. SQLite URI generation now preserves an empty URI authority for paths like `\\server\share\db.sqlite` instead of producing a non-local `file://server/...` authority.
- **Very large Browse Data tables remain scrollable past Chromium's layout-height cap**. The grid compresses the virtual spacer once it would exceed a safe pixel height and maps scrollbar position back to row indices by ratio, so multi-million-row tables can still reach the bottom.
- **Hidden grids no longer race on Ctrl+C**. Window-level copy handling now checks that the grid is visible, preventing inactive mounted tabs from writing stale selections to the clipboard.
- **Background chunk/count failures now settle cleanly**. Chunk load errors still surface in the error bar without producing unhandled promise rejections, and failed async row counts clear the `counting...` state.
- **Sorting no longer bypasses the incomplete-filter gate**. Header clicks now avoid firing a query while a half-typed operator such as `>` is still incomplete.
- **Excel export handles duplicate result column names** by deduping table captions before handing them to `rust_xlsxwriter`.
- **Copy and Excel export now report selection truncation** when a selection exceeds the 100k materialization cap.

### Changed
- README now documents the current 50,000-row Execute SQL cap.

### Internal
- Removed dead read-only `rows_affected` plumbing and the unused persisted `selected_table` field.
- Consolidated the frontend column-filter value and recent-file boundary types.
- Added regression tests for UNC URI conversion, regex count rejection, large virtual-scroll mapping, hidden-grid copy gating, operator/tint preset sync, duplicate-header XLSX export, selection truncation, and background chunk errors.
- Corrected the `immutable=1` cache comment to describe the file-stability promise instead of a frozen snapshot.

### Dependencies
- Bumped npm dependencies to the latest compatible patch/minor versions (`@codemirror/view 6.43.1`, `@sveltejs/kit 2.64.0`) and refreshed Rust transitive lockfile entries (`bitflags 2.13.0`, `http 1.4.2`, `regex 1.12.4`, `uuid 1.23.3`, `wasm-bindgen 0.2.123`, and related crates). `npm audit` is clean; `cargo audit` reports only the known allowed Tauri/GTK transitive advisories.

## [26.6.2] - 2026-06-08

### Fixed
- **Sorting a large table and scrolling to the bottom no longer freezes the app**. Every browse chunk on a sorted column re-ran a full-table `ORDER BY` (plus a per-chunk `COUNT(*)`) against a non-indexed column, and none of it was cancellable — so fling-scrolling a large sorted table to the bottom queued dozens of full sorts that serialized on the connection lock and hung the UI. A sorted, unfiltered table now materializes its rowid order **once** per sort key (cached, cancellable mid-build, cleared on db open/close), and each chunk becomes a rowid lookup instead of a fresh sort. `WITHOUT ROWID` tables fall back to the previous `ORDER BY` + `OFFSET` path; the rowid-`IN` page fetch is batched to stay under SQLite's bound-parameter limit.

### Dependencies
- Bumped Rust `rusqlite 0.40.0 → 0.40.1` (also `libsqlite3-sys 0.38.0 → 0.38.1`, `hashlink 0.11.0 → 0.12.0`) and npm `@sveltejs/kit 2.63.0 → 2.63.1`, `svelte 5.56.2 → 5.56.3`, `@types/node 25.9.1 → 25.9.2`. All minor/patch — no API churn. `npm audit` and `cargo audit` clean (only the known Linux-only gtk-rs unmaintained advisories remain).

## [26.6.1] - 2026-06-05

### Added
- **Column colors carry into Execute SQL results**: colors set on a table in Browse Data now apply to matching result columns when a query's primary `FROM` table is that table. Resolution is name-based and limited to the FROM table (the new `primaryTableFromSql` scanner skips subquery/CTE-body FROMs, quoted/bracketed identifiers, and comments/string literals); joins, aliases, and expressions stay uncolored.

### Changed
- **Execute SQL row cap raised 10,000 → 50,000**: a `LIMIT` larger than the old cap no longer silently stopped at 10k rows. The cap stays below `query_table`'s 100k ceiling because Execute SQL materializes the whole result in one IPC round-trip rather than paging; the truncation banner now suggests narrowing the query or paging with `OFFSET` instead of "add a LIMIT clause".

### Internal
- **`primaryTableFromSql` / `resolveResultColumnColors`** extracted to `src/lib/components/sqlTable.ts` as pure, dependency-free helpers with full Vitest coverage (FROM detection across quoting/comments/subqueries/CTEs, case-insensitive table resolution, name-based color mapping).

### Dependencies
- Bumped Rust `chrono 0.4.44 → 0.4.45` and `serde_with 3.20.0 → 3.21.0` (with `serde_with_macros`); bumped npm `svelte 5.56.1 → 5.56.2`. All minor/patch — no API churn. `npm audit` and `cargo audit` clean (only the known Linux-only gtk-rs unmaintained advisories remain).

## [26.6.0] - 2026-06-04

### Changed
- **Filter syntax help** now notes that empty (NULL) cells are excluded by any active column filter, matching the actual query behavior.

### Internal
- **Defensive upper bound on table paging**: `query_table` now rejects a `limit` above 100,000 rows. The UI only ever requests a fixed chunk size, so this is insurance against an out-of-range caller materializing an unreasonable result set in one go.
- **xlsx export cell-typing is now unit-tested**: the number-vs-text decision was extracted into a pure `classify_cell` helper, with tests covering numeric-affinity classification, the `i64`/`f64` paths, the ±2^53 precision boundary (large IDs emitted as strings), and the empty-data / row-wider-than-headers error paths. `export.rs` previously had no tests.
- **Column-filter operators consolidated**: the frontend derives its incomplete-operator check from a single `OPERAND_REQUIRED_OPS` constant, with cross-references between `BrowseData.svelte` and `db/filters.rs` so the operator set stays in sync across the IPC boundary.
- **`AGENTS.md` architecture section** rewritten to describe the `db/` module layout; it still described the pre-split `db.rs`.

### Dependencies
- Bumped `rusqlite 0.39 → 0.40` (also `libsqlite3-sys 0.37 → 0.38`) and `rust_xlsxwriter 0.94 → 0.95`. All 45 Rust unit tests pass; no API churn in the surface we use.
- Bumped npm deps to latest minor/patch: `svelte 5.56.1`, `@sveltejs/kit 2.63.0`, `vite 8.0.16`, `vitest 4.1.8`, `svelte-check 4.6.0`, `@codemirror/autocomplete 6.20.3`. `npm audit` and `cargo audit` both clean.

## [26.5.4] - 2026-05-25

### Fixed
- **Release workflow restores Intel macOS and Linux artifacts**. `v26.5.3` shipped only Windows + macOS arm64 because `main`'s `release.yml` matrix was missing `x86_64-apple-darwin` cross-compile and `ubuntu-latest`. Both are back, plus a `quality` gate that runs the full `npm run quality` before any builds start so a broken commit never produces partial release artifacts.

## [26.5.3] - 2026-05-25

> **Versioning note**: `v26.5.0`/`v26.5.1`/`v26.5.2` were cut on 2026-05-14 from a parallel implementation built on a separate machine; the tags exist on GitHub but the underlying commits were never reconciled with `main`'s history (`git merge-base main v26.5.2` found no common ancestor). `26.5.3` picks up where the visible release line left off and is built from `main`, which contains the long-running history through `26.4.9` plus subsequent refactor and hardening work. The Tauri bundle identifier (`com.tstone.dblitz`) is preserved from `v26.5.x` so existing macOS/Windows installs upgrade in place.

### Added
- **`LICENSE` file** committed to the repo (MIT). The README has claimed MIT licensing since the initial commit; the file itself was missing on `main`.
- **CI checks workflow** (`.github/workflows/checks.yml`) running frontend type-check + vitest and backend `cargo fmt --check` / `cargo clippy --all-targets --all-features -- -D warnings` / `cargo test` on every push and PR to `main`. Sister to the existing `release.yml` which only fires on tag push.
- **`quality` npm script** that runs the full local quality gate end-to-end: `npm run quality` covers frontend check + tests + build, then backend fmt + tests + clippy.

### Changed
- **`package.json` / `Cargo.toml` `description`** now reads "Read-only SQLite browser" instead of "Blazingly fast SQLite browser" — same honest framing the README rewrite settled on. Removes unsubstantiated marketing language from the npm/crate metadata.

### Security
- **ATTACH / DETACH explicitly rejected** in the SQL editor. SQLite's `stmt.readonly()` reports them as read-only because they don't touch the *current* database file — but they let a user reach a second database file through dblitz's read-only viewer surface. Both forms (`ATTACH …`, `ATTACH DATABASE …`, `DETACH …`, `DETACH DATABASE …`, case-insensitive) are blocked at the input boundary with a dedicated error message before `prepare()`.

### Internal
- Expanded `db/sql.rs` test module from 2 cases to 9. New coverage: ATTACH/DETACH rejection (across casing + form variants, plus an identifier-shadowing sanity check), write PRAGMA rejection (`journal_mode`), `CREATE TEMP TABLE` rejection, `BEGIN IMMEDIATE` rejection, multi-statement rejection (rusqlite's `prepare` refuses outright — stronger than "only first runs"), read-only PRAGMA acceptance (`table_info`), and a load-bearing assertion that opening + reading a database creates no `-wal` / `-shm` / `-journal` sidecars (backs the README's immutable promise with an actual test).
- README rewritten to lead with "Why dblitz?" positioning vs DB Browser for SQLite, design-rationale subsections (read-only by design, large tables, persistence, multi-window), feature regrouping by theme, and concrete OS-by-OS paths for the config directory. Stale Project Layout (predated the `db.rs` refactor) and Versioning sections moved to `BUILD.md`.
- `BUILD.md` Code Quality Commands block now includes `npm test`, `cargo test`, and `cargo fmt --check`.

## [26.4.9] - 2026-04-30

### Added
- **Find column (Ctrl+F)**: a search palette that locates any column by substring, intended for tables with hundreds of columns where horizontal scrolling alone is too slow. Type a fragment (e.g. `name`) to filter the list, use Up/Down to navigate, Enter to scroll the grid to the matched header (centered) and pulse it briefly. Hidden columns appear in the results with a `hidden` badge and are unhidden automatically when located. Also reachable via the new **Find** button next to **Columns**.

### Fixed
- **Copy/export loads virtualized selection rows before serializing**: copying or opening a large selection in Excel now materializes unloaded chunks first instead of writing blank cells for rows that were not yet in the scroll cache.
- **Defensive persisted-state recovery**: corrupt SQL history in browser storage now falls back to an empty history instead of breaking startup, and unsupported theme values fall back to light mode.
- **Stale persisted sort columns are ignored and repaired** when a table schema changes, so a renamed/dropped column no longer breaks the first query after reopening a database.
- **Regex filters page through matches without retaining the full match set**, avoiding large intermediate allocations on broad regex searches.

### Internal
- Split the Rust database backend from a single `db.rs` into focused modules for schema, query, filters, SQL execution, export, benchmarking, shared types, and utilities.
- Removed unused Tauri shell plugin/global API surface; native access now stays on the module-based imports actually used by the app.
- Added targeted frontend unit tests for selection materialization and persisted localStorage recovery.
- Bumped npm devdeps to latest minor/patch: `svelte 5.55.5`, `@sveltejs/kit 2.58.0`, `vite 8.0.10`, `@codemirror/search 6.7.0`, `@codemirror/view 6.41.1`.
- Bumped `rusqlite 0.34 → 0.39` (also `libsqlite3-sys 0.32 → 0.37`). All 24 Rust unit tests pass; no API churn in the surface we use (Connection, Statement, Row, Value, params!).
- Bumped `sha2 0.10 → 0.11`. `Digest` trait + `Sha256::new()` unchanged at our call site (Win32 path-hash for duplicate-window detection).
- Bumped `windows 0.61 → 0.62`. Tauri still pins 0.61 transitively, so both versions live in the lockfile; the only place where they meet is `update_window_title`, which now rewraps `Tauri's HWND.0` into our 0.62 `HWND` (identical struct layout — `pub *mut c_void`). All other Win32 calls already use HWNDs sourced from EnumWindows so no further rewraps were needed.

## [26.4.8] - 2026-04-17

### Fixed
- **xlsx export preserves large integer IDs**: numeric-affinity columns now try `i64` parsing first and emit values beyond ±2^53 as strings instead of coercing to `f64`. Previously, a bigint-sized ID (e.g. snowflake IDs, large sequence keys) would silently lose precision when exported to Excel because xlsx stores all numbers as IEEE-754 doubles.
- **Filter debounce cancelled on table switch**: switching tables mid-debounce no longer fires a stale reload against the new table ~500ms later.
- **Row counts surface errors instead of hiding them**: if a `SELECT COUNT(*)` fails on a table (corrupt page, access issue), the sidebar now shows `?` and logs a warning, instead of silently reporting 0 rows.
- **Graceful fallback when window handle is unavailable** on the duplicate-window detection path, instead of panicking.

### Internal
- Extracted `commitTableConfig` helper in `store.svelte.ts` to consolidate the 10 call sites that re-published table configs via spread — one place to touch when reactivity semantics change.
- Added key expressions to the table-list `{#each}` loops so DOM reuse is correct when the table set changes.
- Added `tabindex="0"` to the data grid viewport for keyboard-focus accessibility.

## [26.4.7] - 2026-04-16

### Added
- **Auto-fit column widths**: columns now auto-size to fit their content (header + first 100 data rows) when a table is opened for the first time (no saved widths). Uses `canvas.measureText()` for fast, reflow-free measurement. Widths are clamped to 60–400 px and persisted to the per-file config.
- **"Auto-fit column widths" in header context menu**: right-click any column header to recompute all column widths from current data, resetting any manual sizing.
- **Recent-files dropdown shows window markers**: each entry renders its file's tint as a colored left border and its label as an inline pill, so PROD/QA distinctions are visible before the file is opened.

### Changed
- **Filter tooltip documents OR syntax**: the `.*` regex-toggle button now explains both paths — `foo;bar` for OR in text mode, `foo|bar` for alternation in regex mode — so the multi-value search feature is discoverable without docs.
- **Tighter left padding in grid cells and headers**: left padding reduced from 8px to 4px (right padding unchanged) so cell content sits closer to the column border.

### Fixed
- **Cell selection fill renders solid across rows**: moved the row separator from the row element's `border-bottom` onto each cell as an `inset box-shadow`, so the blue selection fill is no longer cut by 1px grey stripes between rows and the dark outer selection border stays continuous down the left/right edges. Selected cells adjacent to non-selected cells now preserve a continuous fill-colored bottom line, eliminating the 1px notch at selection boundaries.

## [26.4.6] - 2026-04-14

### Added
- **Per-file window marker** (Settings → Window Marker): pick one of seven toolbar tint colors and enter a short label (e.g. `PROD`, `QA`) to visually distinguish windows when opening same-named files from different directories in parallel. Both are persisted per-file alongside the rest of the view config and restored automatically on reopen.
- **Ctrl+C copies the current cell selection** to the clipboard as tab-separated values. Gated on having an active grid selection; defers to native copy when typing in inputs/SQL editor or when the user has a text selection.
- **Per-file column widths**: resizing a column now persists the width in the file's view config (per table, alongside column colors/order/hidden flags) and is restored on the next open.

### Fixed
- **Large text-stored numbers no longer shown in scientific notation** when using "Open in Excel". The xlsx exporter now respects the declared SQLite column type — `VARCHAR`/`TEXT`/`CLOB` columns stay as strings, so values like `123123123123` keep their original digits instead of being coerced to `f64`. Numeric columns (`INTEGER`, `REAL`, `NUMERIC`, ...) still export as numbers.

## [26.4.5] - 2026-04-13

### Fixed
- **Ctrl+A in column filter inputs now selects text** instead of selecting all grid cells. The grid's Ctrl+A handler no longer intercepts the shortcut when focus is inside a filter input or textarea.
- **Filter input responsiveness improved**: increased debounce delay from 300ms to 500ms so rapid edits (e.g. holding Backspace) don't trigger expensive intermediate queries. The query now fires once after the user stops typing.

## [26.4.4] - 2026-04-13

### Added
- **Ctrl+A selects all cells** in the Browse Data grid. The browser's default select-all is intercepted so only the table body is selected, not the surrounding UI.
- **Shift+Click extends cell selection** from the current anchor to the clicked cell, matching standard spreadsheet behavior.
- **Selection statistics bar** appears at the bottom of the grid when multiple cells are selected, showing row/column count. When all non-empty values in the selection are numeric, Sum, Avg, Min, and Max are displayed. Capped at 100k rows for performance.
- **Multi-instance support**: each SQLite file opens in its own window. Duplicate detection uses a Win32 window property (path hash via `SetPropW`/`GetPropW`) so the same file is never opened twice, while different files with the same name in different directories open correctly in separate windows.

### Changed
- **Window title shows filename only** (e.g. `file.sqlite - dblitz v26.4.4`) for a cleaner taskbar and title bar. The full file path is now displayed in the toolbar instead, using a flex layout that expands to fill available space rather than truncating at a fixed 300px width.
- **Copy/export capped at 100k rows** to prevent runaway chunk fetches on large virtual-scroll tables when the selection exceeds loaded data.

## [26.4.3] - 2026-04-10

### Added
- **"Open DB" split button with recent-files dropdown**: a chevron next to the Open DB toolbar button drops down the most recently opened databases (capped at 10, deduped, most-recent first). Each entry shows the file name with the parent directory dimmed beneath it. Click any entry to reopen the database; a "Clear recent files" item at the bottom wipes the list. Recents are tracked at the backend in `app.json` next to the existing per-DB view configs and stay self-cleaning — entries pointing at files that no longer exist are filtered out at read time. The list is updated automatically on every successful `open_database` call (manual open, file association, jump-list, command-line argument), so the chevron is always in sync regardless of how the database was opened.

### Changed
- **New SQLite-themed app icon** replaces the default Tauri rocket. Source SVG (`src-tauri/icons/sqlite.svg`, MIT-licensed, by [vscode-icons](https://github.com/vscode-icons/vscode-icons)) is committed to the repo so the full icon set can be regenerated at any time with `npx tauri icon src-tauri/icons/sqlite.svg`. All platform variants (`.ico` multi-size for Windows, `.icns` for macOS, multiple `.png` sizes, plus iOS/Android/Microsoft Store assets) are produced by Tauri's built-in icon generator from that single source.
- **Window title now includes the open file name**: title is `<filename> - dblitz v<version>` while a database is open, falling back to plain `dblitz v<version>` when none is. Lets users distinguish multiple dblitz instances at a glance from the taskbar / Alt-Tab list when comparing several SQLite files side by side. The title is updated by the backend on every `open_database` / `close_database` call so file-association launches, jump-list opens, and the toolbar "Open DB" button all behave the same.

## [26.4.2] - 2026-04-10

### Added
- **Auto-select on Structure tab**: opening a single-table database now also auto-selects the lone table on the Structure tab (previously only Browse Data did this), so the user doesn't have to click the table to see its columns.
- **Read-only enforcement test coverage**: three new unit tests in `db.rs` covering the friendly write-rejection message, that SELECT still works on the read-only connection, and that `path_to_sqlite_uri` correctly percent-encodes spaces, `#`, `?`, and `%` while normalizing Windows backslashes.

### Changed
- **`pinnedFilters.svelte.ts` extracted from `BrowseData.svelte`**: the pinned-filter state machine (12 functions, two derived stores, the global pin context menu state) now lives in its own file mirroring the existing `cellSelection.svelte.ts` / `dragReorder.svelte.ts` extraction pattern. `BrowseData.svelte` shrinks by ~145 LOC.
- **`autoSelectFirstTable.svelte.ts` extracted as a shared helper**: the "track which db path was last auto-selected, fire `onSelect` when there's exactly one table and the path changed" bookkeeping is consolidated. Each consumer (BrowseData, DatabaseStructure) gets its own closure-scoped flag — no shared module state.
- **Verbose log field cleanup**: dropped the redundant `uri` field from the `open_database` error log (it's a deterministic function of `path` and the OneDrive paths can be sensitive).

### Fixed
- **Filter row jittered 1px while scrolling**: the per-column filter row used `position: sticky` with a hardcoded `top: 26px` matching the `HEADER_HEIGHT` constant, but the header's actual rendered height drifted by a pixel under Windows display scaling (125%/150%) due to subpixel rounding — so the filter row appeared to wiggle up/down by 1px on every scroll tick. Fixed by wrapping the header row and filter row in a single `.sticky-header` div pinned at `top: 0`, so they move as one unit and there's no cross-element offset to compute.

## [26.4.1] - 2026-04-10

### Added
- **Pinned (persistent) filters** — opt-in persistence for column and global filters. Click the pin button next to any filter input to save its current value as the per-table default; restored automatically on every reopen. Three visual states (none / pinned / modified) communicate at a glance whether the live filter matches the saved version. Right-click any pin for a context menu (Pin / Re-pin / Unpin / Revert / Clear).
- **Header pin glyph** — columns with a saved filter show a small inert pin icon next to the column name, so persistent filters are visible at a glance even without scrolling to the filter row.
- **Reset filters toolbar button** — discards ephemeral filter edits and restores pinned defaults. Shift+click also wipes the saved defaults (destructive).
- **Keyboard-accessible column sort** — column headers are now in the tab order; press Enter or Space to toggle sort. `aria-sort` announces direction to screen readers. ARIA grid roles added throughout the data grid.
- **SQL history rerun via double-click** — clicking a query in the SQL history loads it into the editor; double-clicking loads and executes it in one gesture.

### Changed
- **dblitz is now a strictly read-only viewer.** SQLite connections are opened with `SQLITE_OPEN_READ_ONLY` *plus* `?immutable=1` in the URI, so the engine treats the file as a frozen snapshot for the connection's lifetime. Write statements (INSERT/UPDATE/DELETE/DROP/CREATE/ALTER) are rejected at three layers: the SQL editor's placeholder advertises read-only, the Rust backend rejects non-readonly prepared statements with a friendly error, and SQLite refuses any write at the lowest layer. The `?immutable=1` flag also prevents SQLite from creating `-shm`/`-wal` companion files next to the database — important when the database lives in a OneDrive-synced folder where stray companion files become sync noise. Trade-off: dblitz won't see live writes from other processes; reopening the file is required to pick up changes. The `PRAGMA journal_mode=WAL` PRAGMA was dropped (writes the file header → fails on read-only); files already in WAL mode are still readable.
- **Single-table databases now jump straight to the Browse tab** when opened from the toolbar "Open DB" button (previously only the CLI/jump-list/file-association paths did this). Multi-table databases still leave the active tab alone so the user can inspect Structure first.
- **Auto-select effect now re-fires for each new database**, not just the first one. Closing a single-table DB and opening another single-table DB now correctly auto-selects the second one's table (previously a stale flag prevented re-selection).
- **SQL history panel no longer collapses on selection** — clicking a history entry loads the query but keeps the panel open so you can keep browsing or comparing.
- **Shared context menu primitives** (`.ctx-backdrop`, `.ctx-menu`, `.ctx-item`, `.ctx-sep`) promoted to global `app.css`. Removed three near-identical local copies.

### Fixed
- **Pinned filters race on first open**: opening a database with a saved column filter would leave the filter unapplied and the pin button stuck in "modified" state until the user manually re-pinned. Caused by `openDatabase` publishing `appState.tables` to the frontend before `appState.fileConfig` finished loading — the auto-select effect fired against an empty config, leaving `columnFilters` empty after hydration. Fixed by batching all `appState` assignments after the awaits, plus pre-populating `columns` from the autocomplete cache in `selectTable` so `buildFilters()` has schema information before the first query result returns.
- **Selected cell content shifted 1px right**: applying a left selection border to the selection rectangle's leftmost column ate into the content box (with `box-sizing: border-box`), nudging the cell text. Replaced the four `border-{top,right,bottom,left}` rules with a composed `box-shadow: inset` driven by per-edge CSS custom properties — inset shadows draw inside the padding without modifying the content box, so cell text stays put.
- **Schema-drift safety for filters**: filters that reference columns no longer present in the schema (e.g. a pinned filter on a column that was renamed externally) are silently dropped at query time instead of producing a `no such column` SQL error and an empty result set.
- **Back-compat migration for old config files**: configs written by 26.4.0 (without the `pinned_filters` / `pinned_global_filter` fields) now load cleanly. Migration runs once at `openDatabase` time instead of being scattered across `ensureTableConfig` calls.
- **Drag-reorder reactivity**: the `onReorderColumn` callback in `dragReorder.svelte.ts` now reads the live prop value via getter, so column reorders fire correctly even after the parent re-renders with a new callback reference.
- **12 svelte-check accessibility warnings** resolved (column header roles, ARIA grid structure, draggable list items in ColumnSettings, empty CSS ruleset in Toolbar, miscellaneous a11y annotations).

## [26.4.0] - 2026-04-09

### Added
- Blazingly fast SQLite browser with virtual-scroll data grid
- Database structure viewer (tables, columns, raw SQL schema)
- SQL editor with CodeMirror 6 syntax highlighting and autocomplete
- Per-column filters with multi-criteria syntax (contains, exact, comparison, regex)
- Global filter across all columns
- Column resize via drag on header borders
- Column visibility toggle and background color presets (per-database, persisted)
- Column reorder via drag-and-drop (settings panel and grid headers)
- Header right-click context menu for hide/color
- Sort by clicking column headers (persisted per-database)
- Cell selection with click-and-drag, copy to clipboard, export to Excel
- Rowid-indexed pagination for O(log n) seeks on large tables
- SQL query history (last 100 queries, persisted in localStorage)
- Light/dark theme toggle
- Windows file associations for .db, .sqlite, .sqlite3, .db3
- Windows jump list integration (recent/pinned files in taskbar)
- Single-instance support (second launch forwards file to running window)
- Per-database view config persistence (~/.config/dblitz/)
