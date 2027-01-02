# dblitz Agent Notes - detail

Sections moved verbatim out of `AGENTS.md`, which keeps a one-line pointer to each.
Read the section before working in its area.

## Development

### Node is pinned to 26, and `@types/node` with it

- Node is pinned to 26 in `.nvmrc`, and every CI `setup-node` step reads it via `node-version-file` so there is a single source of truth. `@types/node` is deliberately held on the matching major — `npm outdated` will keep offering a newer one; taking it means type-checking against an API surface the shipped runtime does not have. Bump `.nvmrc` and `@types/node` together or not at all.

### A green local gate can be measured against the wrong dependency

- **A green local gate can be measured against the wrong dependency.** `node_modules` drifts out of the declared range without anything failing: on 2026-08-05 it held `@types/node` **26.1.1** while `package.json` said `^24.13.3` and the lockfile said `24.13.3`, so `npm run check` type-checked against an API surface CI never uses — and reported 0 errors either way. `npm update` (or `npm ci`) reconciles it. Before trusting a type-check that a release depends on, confirm what is actually installed: `node -p "require('./node_modules/@types/node/package.json').version"`. The same drift follows a lockfile change pulled from another machine: on 2026-10-01 the lockfile pinned Tauri 2.12.0 while `node_modules` still held `@tauri-apps/api` 2.11.1, and `npm run tauri dev` stopped with "Found version mismatched Tauri packages". `npm ci` after pulling a lockfile change is the fix, not a version bump.

### Type-checking runs on TypeScript 7 through `svelte-check --tsgo`

- **Type-checking runs on TypeScript 7 through `svelte-check --tsgo`, and TypeScript 6 stays installed on purpose.** `typescript` stays on 6 because typescript-eslint 8.76 requires `<6.1.0` (typescript-eslint#10940); svelte-check 4.8 accepts 7.1. TS 7 is the alias `@typescript/native`. TypeScript 7.1 reads `.svelte` files through `@sveltejs/ts-content-mapper` (`contentMappers` in `tsconfig.json`); `--tsgo` blanks the ambient `*.svelte` module in `node_modules/svelte/types/index.d.ts` on purpose, so ESLint sees no type for an imported component: that is the reason for the exception in `eslint.config.js`, and `npm ci` restores the file. Remove none of the three packages. `npm run check` goes through `scripts/svelte-check.mjs`, because svelte-check can exit 0 without having checked anything, and the wrapper fails any run without a `COMPLETED` summary line that counts 0 errors (`svelteCheck.test.ts`). Measured on 2026-12-22 with 4.8.1: a crash now exits 1, but a check whose promise never settles still exits 0 and prints nothing.

### A second copy of the repo inside the repo folder stalls `npm run check`

- **A second copy of the repo inside the repo folder stalls `npm run check`.** `tsconfig.json` includes `"*"`, and svelte-check walks the workspace. On 2026-11-10, with four git worktrees in a gitignored folder inside the repo (each a full tree with its own `node_modules`), the check printed nothing for five minutes and was stopped; with the worktrees removed it finished in 40 s. The cause was not isolated further than that before-and-after. Remove a worktree as soon as its diff is merged, or keep worktrees outside the repo folder.

Run the Svelte type check and Vitest sequentially in one checkout. Both can regenerate the SvelteKit types directory during startup. Concurrent runs can remove a generated route type while the other process is writing it.

### Vitest's global environment is `node`

- **Vitest's global environment is `node`.** Tests that use the DOM opt in per file with `// @vitest-environment jsdom` on line 1. Mounted components also need the browser export of Svelte in Vitest's client environment (see `vite.config.js`). Keep it per file: a global jsdom would hide that most of this suite is pure logic. jsdom 30 has no `document.elementFromPoint`, which `dragReorder.test.ts` supplies and asserts is still absent.

### A green gate on one OS says nothing about a `cfg`-gated symbol on another

- **A green gate on one OS says nothing about a `cfg`-gated symbol on another, and `-D warnings` turns that into a hard build failure.** Hit cutting 26.8.1: `use updates::{InstallProvenance, UpdateStatus};` compiled clean on Windows and failed the Linux release leg with `error: unused import: InstallProvenance` — the only two places naming that type were `cfg(windows)` and `cfg(target_os = "macos")`, so on Linux the import was genuinely unused. Windows clippy structurally cannot see it. The tag had already been pushed; nothing published, because the `quality` job runs before `create-release`. Two habits: annotate the type on every arm of a `cfg` triple (`let provenance: InstallProvenance = ...`) so the name is used everywhere, and **check the other platform before pushing a tag** rather than after. `checks.yml`'s backend job covers all three OSes but only on push/PR, which a same-moment tag push races.

### A substring check over text holding a scratch path depends on the process id

- **A substring check over text holding a scratch path depends on the process id.** A `pq` test asserted `!view.contains("-1")` to prove the SQL tab's view does not rescan. The view definition holds the temp path, and on the 26.10.5 tag run that path held `-18004-49`, so the check failed in `quality` although the code was right. It had passed locally, because the local pid had no `-1` in that position. Nothing published, because `quality` runs before `create-release`. Assert the option by its name (`sample_size`), and read any negative `contains` over generated SQL as a check on the path as well.

### A Windows machine can run the Linux gate through WSL

- **A Windows machine can run the Linux gate for real, through WSL**, which is the cheapest way to close half of the gap above. Install the same apt deps `.github/tauri-linux-deps.txt` lists plus rustup stable, then run the gate against the checkout over `/mnt/...`, giving it its own target dir so it cannot thrash the Windows one:
  ```bash
  export CARGO_TARGET_DIR="$HOME/dblitz-linux-target"
  cd /mnt/<drive>/<path-to>/dblitz/src-tauri
  cargo clippy --all-targets --all-features -- -D warnings && cargo fmt --check && cargo test
  ```
  Linux runs **10 fewer** Rust tests than Windows (measured 2026-10-29), and nothing runs on Linux that does not also run on Windows. The ten are the four tests in `platform/open_with.rs`, which write to a scratch key under HKCU, plus the tests in `platform/windows.rs` (both modules are `cfg(windows)`) — `uninstall_key_tracks_the_bundle_product_name`, `path_hash_ignores_case`, `path_hash_distinguishes_directories`, `path_hash_distinguishes_filenames`, `path_hash_is_nonzero_for_real_paths` — and `config::tests::normalize_for_dedup_is_case_insensitive_on_windows`. Diff the two `cargo test` name lists if that gap ever changes; do not compare totals, which move with every added test.

### There is no Windows cross-check from macOS

- **There is no Windows cross-check from macOS.** `cargo check --target x86_64-pc-windows-msvc` cannot run there: `ring` and `libsqlite3-sys` have C build scripts and the MSVC toolchain does not exist on macOS. The WSL recipe above covers Linux only. So `cfg(windows)` code changed on a Mac is verified by reading plus `checks.yml`'s Windows leg, and nothing else — push the branch and read that job before tagging.

### A Windows machine can run the macOS gate on a Mac over ssh

The reverse direction works without CI: a Mac with rustup reachable over ssh runs the
macOS Rust gate on an uncommitted Windows working tree. Nothing has to be pushed —
send the tree as a tar of tracked plus untracked files and the built `build/`
(`generate_context!` embeds it), into a scratch folder:

```bash
{ git ls-files -co --exclude-standard; find build -type f; } | tar -cf - -T - \
  | ssh <mac> 'rm -rf ~/dblitz-gate && mkdir -p ~/dblitz-gate && tar -xf - -C ~/dblitz-gate'
ssh <mac> 'export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/bin:/bin"; cd ~/dblitz-gate/src-tauri \
  && cargo clippy --all-targets --all-features -- -D warnings && cargo fmt --check && cargo test'
```

A non-interactive ssh session has no `~/.cargo/bin` on `PATH`, so set it explicitly.
The macOS test list equals the Linux one (ten fewer than Windows; see the WSL entry).
The `lib.rs` split of 2026-10-29 moved code between `cfg` arms and was checked this way
on all three platforms before commit; a cold first run compiles DuckDB and takes
several minutes, so run it in the background.

### README screenshots are captured by `scripts/readme-screenshots.py`

The images in `docs/images/` come from the synthetic database
`scripts/make-demo-db.py` builds (fixed seed, byte-identical across runs, every row
invented), driven over CDP. Pass `--replace` to regenerate an existing demo
database. The format-comparison benchmark reuses a complete SQLite/Parquet pair
and requires a fresh directory if only one file exists. The screenshot script's
docstring has the launch steps. Five things each cost a retry:

- **The toolbar shows the full database path**, and it lands in every image. Copy the
  database to a neutral path (`C:\demo\roastery.sqlite`) first; a scratch or home path
  publishes the user name.
- **A debug `dblitz.exe` loads its UI from Vite on port 1420.** Without `npm run dev`
  running the webview shows Edge's "localhost refused to connect" page, while the
  window title still names the file, because the Rust side opened it.
- **Playwright's own `page.screenshot` ignores a `deviceScaleFactor` override** and
  returns 1200 x 760 regardless; CDP's `Page.captureScreenshot` honours it, which is
  how the stills are 2x.
- **CodeMirror's view is not reachable from the DOM in this build**, and keystrokes
  are unsafe for setting text up: an open suggestion list takes Enter. The script
  sets text with a synthetic `paste` event (CodeMirror reads `clipboardData`) and
  types only what the GIF shows, then asserts the editor holds the intended query.
- **dblitz saves the sort per file**, across restarts, so clicking a header toggles
  from the previous run's state. The script reads `aria-sort` and clicks until it
  says `descending`.

### Inspecting the webview on Windows

At the start of `main`, before Tauri creates threads, dblitz removes inherited
`WEBVIEW2_*` settings regardless of case. A launcher could otherwise select the
runtime and profile or enable a debugger with access to the open database and
Tauri commands. Windows registry policy still applies.

Only a debug build with the `checks` feature accepts these settings. Release builds
ignore them even with `--all-features`. For local inspection use the launch steps in
`scripts/readme-screenshots.py` with the synthetic demo database. PowerShell's
`Start-Process -Environment` scopes the settings to that launch. Close the window
afterwards because other local processes can use the debugging port.

`src-tauri/tests/webview_startup.rs` compiles the binary entry point with a stand-in
for Tauri and checks its environment in a fresh process for all four combinations
of debug assertions and the feature. Outside Windows it selects the Windows branch
of this portable startup code. The native Windows build still runs in CI.

The native window title is set by
`open_database` on the Rust side, so a title showing the filename proves the database
opened even while every panel renders its "Open a SQLite database…" placeholder. That
combination means the frontend died after a successful open — in the 26.7.5 case
(diagnosed 2026-08-14) an `effect_update_depth_exceeded` loop at mount, which left the
whole reactive graph wedged so the later publish of `dbPath` never reached the DOM.

Three traps, each of which reads as a different bug:

- **The separate user data folder is not optional while another instance is running.**
  Reusing one folder with different browser arguments fails webview creation with
  `0x8007139F` ("the group or resource is not in the correct state"), and the process
  then stays alive owning a window with no content at all.
- **A `tauri dev` build auto-opens devtools, and that is itself a CDP `page` target.**
  Filter it out (`!t.url.startsWith("devtools:")`) or you inspect the inspector.
- **Duplicate-instance detection will silently hijack the run.**
  `try_activate_existing` matches on the resolved absolute path, so launching a second copy on a
  file another instance already holds open just raises that window and exits 0.
  Close the other instance, or test against a different file.

## Architecture

### Parquet backend (`src-tauri/src/pq/`)

A Parquet, CSV or JSON file is served by an embedded DuckDB behind the **same IPC
commands**, so the frontend has no second code path. The Rust names (`ParquetSession`,
`open_parquet`, `parquet_session()`) predate CSV and JSON and were kept; `pq::FileFormat`
is the only per-format switch. `commands.rs` dispatches on
`DbState::parquet_session()`; `db::open_parquet` and `db::close_database` keep the
failure-atomic open (both DuckDB instances are built before `DbState` changes, and a
SQLite open drops any Parquet session - `db::tests::opening_one_kind_of_file_drops_the_other`).
Parquet is detected by content (`PAR1` at both ends), so a renamed file still opens. CSV
and JSON have no magic bytes and go by extension (`.csv` `.tsv`, `.json` `.jsonl` `.ndjson`);
anything else reaches SQLite unchanged. The JSON reader is an extension, compiled in through
the `json` feature of the `duckdb` crate, because extension autoinstall is off.

- Every DuckDB file reader disables Hive partition detection, including numbered and pinned readers. A folder named `year=2025` otherwise replaces a real `year` column in both Browse and SQL. Check expected values as well as agreement.
- **CSV and JSON are loaded into the browse instance once, as the table `file_rows`**, and
  `data_rn` exposes its `rowid` as `file_row_number`. A table filled by
  `CREATE TABLE ... AS SELECT * FROM read_csv(...)` keeps file order
  (`preserve_insertion_order` is DuckDB's default), so `rowid` counts lines and the
  paging and sort-cache code in `pq/query.rs` serves all three formats unchanged. Reading
  the text file per page would re-parse all of it for every page and every sort. A file
  column named `rowid` hides the pseudo-column, so it sends that file to `LIMIT/OFFSET`
  like a `file_row_number` column does (`a_csv_with_its_own_rowid_column_pages_without_row_numbers`).
  The SQL tab's locked instance reads the file per query through the same reader
  function, with `allowed_paths` limited to it, as for Parquet. A load of a big CSV costs
  open time and memory that a Parquet open does not; the 2 GB `memory_limit` and the
  spill directory apply.
- **A CSV or JSON load tries DuckDB's 20,480-row sample first, and only a failure pays
  for a full scan (`load_text_file`).** A value below the sample that does not fit the
  sampled type (`-` in a numeric column) is a conversion error at load, and a JSON key
  first seen below it is an error too. `sample_size = -1` fixes both, but on a 233 MB CSV
  it costs 2.2 s against 0.16 s for the load, and it must not reach the SQL tab: a view
  binds again on every prepare, the live check prepares after every keystroke, and each
  bind would cost 2 s against 1 ms. So the full-scan path hands `LockedDb` a reader with
  the result written out: `auto_detect = false` plus dialect and columns for CSV, `columns`
  for JSON. The CSV reader is built from `sniff_csv`'s fields because its `Prompt` column
  does not escape (DuckDB 2.0.0): a path or column name with an apostrophe does not parse.
  `count(*)` does not reproduce the failure, because projection pushdown skips the
  conversion; use `SELECT *`. When the full scan fails too, the sampled error is reported,
  because it names the line where the sniffer's says only that detection failed. Ragged
  rows stay an error: `ignore_errors` would drop rows without saying so. Pinned by the
  `pq::tests` `a_csv_with_text_below_the_sample_...`,
  `the_pinned_csv_reader_survives_...`, `a_json_file_changing_below_the_sample_...` and
  `a_csv_the_full_scan_cannot_read_...`.
- **CSV and JSON get no installer file association; each platform offers a weaker one.**
  Tauri's NSIS association (`APP_ASSOCIATE`) writes `Software\Classes\.<ext>` itself, so
  dblitz would become the double-click handler for every CSV on a machine where the user
  never picked one; those files belong to spreadsheets and editors. Windows: a Settings
  checkbox (`platform/open_with.rs`) writes per-user `OpenWithProgids` entries plus a
  `dblitz.<ext>` ProgID, which only add dblitz to "Open with". The registry is the
  setting's only record, so the portable exe can set it too, and the checkbox reads it
  back on every open. The uninstaller removes the same keys through
  `windows/hooks.nsh`, guarded by `$UpdateMode <> 1` because every update runs the old
  uninstaller with `/UPDATE` first; a test checks its list against the Rust one. macOS:
  `tauri.macos.conf.json` declares them with `LSHandlerRank` `Alternate`. That file
  repeats the shared entries, because a platform config replaces the whole array, and a
  declaration with a content type gets one extension, because macOS ignores the
  extensions once `LSItemContentTypes` is set (`src/lib/fileAssociations.test.ts`).
  Linux gets nothing: a `.desktop` `MimeType` can make the app the default.

- **Two DuckDB instances, mirroring `conn`/`aux_conn`.** `browse` runs only SQL dblitz
  generates and stays unlocked, because it must `ATTACH` the sort cache and spill. `sql`
  (the SQL tab) is locked, see below. The file is exposed as the view `data`; `browse`
  also has `data_rn` with DuckDB's virtual `file_row_number`, unless the file has its own
  column of that name, in which case every view falls back to `LIMIT/OFFSET`.
  When input columns shadow the engine row identifier, sorted fallback pages use
  the input row position as a final tie-breaker. Equal sort keys can otherwise
  repeat or disappear between consecutive pages.
- **The SQL tab lockdown is two layers, and the order is load-bearing** (`pq/lockdown.rs`).
  Settings (`allowed_paths` = the file, external access off, extension autoload/install off,
  then `lock_configuration`) stop every file and network access. A single-SELECT classifier
  stops what settings allow: `CREATE OR REPLACE VIEW data AS SELECT 42` went through with
  settings alone. The classifier must only ever see a **locked** instance, because
  preparing does I/O: preparing `EXPORT DATABASE '<dir>'` created the directory, and
  preparing a query over an https URL issued the GET. Pinned by
  `classifying_on_an_unlocked_instance_does_write` (the control) and
  `classifying_on_the_locked_instance_writes_nothing`. duckdb-rs keeps the statement type
  private, so the classifier uses the C API on a second raw connection;
  `Connection::open_from_raw` does not own the database, hence `LockedDb`'s `Drop`.
- **The SQL tab runs the user's SQL through `query('<literal>')`**, not a spliced
  subquery, so a trailing `;` or `-- comment` is harmless, and renders columns by
  position (`#1`) so duplicate names survive. DuckDB renames a repeated name (`a`, `a_1`).
- **Every cell is rendered by DuckDB with `CAST(col AS VARCHAR)`**, in the page query and
  in the filter SQL alike, so the grid text is exactly what a filter matches - the Parquet
  equivalent of `render_real`. BLOBs render as `[BLOB n bytes]` and never match.
- **A file controls parts of a type string** (ENUM values, STRUCT field names), and the
  `browse` instance is unlocked, so `pq/filters.rs::cast_target` interpolates a type only
  when it is letters, digits, spaces, `(),_`; anything else compares as text.
- **The filter grammar is parsed once**, by `db::filters::parse_criteria`, and both
  builders consume it. Text matching is `ILIKE` (DuckDB's `LIKE` is case-sensitive); a
  comparison operand is cast to the column type and one that does not fit is an error;
  a regex runs in DuckDB (RE2).
- **Paging** (measured 2026-09-28, 50M rows x 14 columns, 3 GB, M5, release):
  unfiltered pages use `file_row_number` ranges, 20-24 ms at any depth (`LIMIT/OFFSET`
  reached 82 ms at 50M). Filtered views cache the ascending matching row numbers and fetch
  chunks with `IN (...)`, ~22 ms. Sorted views are materialized **in their own column
  types** into `<cache dir>/dblitz/sessions/session-*/sort.duckdb` and paged by `rowid`,
  6-9 ms; each page is rendered on the way out. Caching rendered text instead took 34.5 s
  against 17.7 s. A cached order list was rejected in the spike: ~500 ms per chunk,
  because a sorted chunk touches nearly every row group.
- **A sorted view of a file up to `ORDER_LIST_MAX_CELLS` (200M cells, rows x columns, and
  at most 20M rows) is paged from an order list instead**: the row numbers in sort order,
  each chunk fetched with `IN (...)` and put back into list order in Rust, because the
  scan returns file order. It is the filtered path with a different `ORDER BY`
  (`View::Listed`). The reason is that the materialized build pays for copying every
  column, not for sorting: on 700,000 rows x 100 columns of short text the sort of key
  and row number took 20-40 ms, copying the columns into a memory table 1.6-2.0 s and
  into the cache file 4.5-7.3 s, with or without `ORDER BY`. No `force_compression`
  codec and no thread count brought the cache write under 3.4 s. Measured 2026-10-08,
  Windows, 32 threads, release, generated files (first sorted page, then a later page):

  | Rows x columns | Materialized | Order list |
  |---|---|---|
  | 425,000 x 16 | 0.28-0.30 s, 2 ms | 19-25 ms, 7-11 ms |
  | 700,000 x 100 | 5.4-7.3 s, 14-19 ms | 31-42 ms, 24-225 ms |
  | 1,900,000 x 41 | 4.4-4.6 s, 14-17 ms | 65-89 ms, 25-119 ms |
  | 2,000,000 x 100 | 16.6-17.9 s, 60-66 ms | 72-88 ms, 63-336 ms |
  | 10,000,000 x 14 | 3.3-4.3 s, 8-16 ms | 330-433 ms, 23-175 ms |
  | 5,000,000 x 100 | 44 s, or out of memory | 160-228 ms, 147-1,096 ms |

  Two real files confirm it, sorted by the first, middle and last column in both
  directions: 708,930 x 100 shows its first sorted page in 58-183 ms (5.3-5.9 s
  materialized) and later pages in 27-99 ms (20 ms); 1,891,987 x 41 in 182-222 ms
  (3.5-3.7 s) and 31-108 ms (21 ms).

  The low end of each page range is a sort column that follows file order, the high end
  one that scatters every page over the whole file. The last row is above the limit and
  still materializes: a page of more than a second was the reason to stop at 200M cells.
  The limit is a field on the session (`order_list_max_cells`) so that a test can force
  either path on a small fixture; `the_cell_count_decides_how_a_sorted_view_is_paged`
  pins the boundary and `a_page_of_an_order_list_keeps_the_sort_order_within_the_page`
  the reordering.
- **A sort cache that cannot be built falls back to the order list**, for that view and
  every later sort of the session (`sort_cache_failed`), whatever the file's size. The
  case it exists for: DuckDB sorts whole rows, and under the 2 GB limit a wide file
  fails with "Out of Memory Error: failed to pin block". The copy without `ORDER BY`
  completes, so it is the sort and not the write. Measured 2026-10-08, 32-thread
  Windows machine, sort by a scattered column:

  | Rows x columns | Threads: result |
  |---|---|
  | 5,000,000 x 50 | 32: ok, 15 s |
  | 5,000,000 x 100 | 32: fails after 19 s. 24, 16, 8, 4: ok, 45-50 s |
  | 10,000,000 x 100 | 32, 16: fail after 9-17 s. 4: ok, 88 s. 32 with a 4 GB limit: ok, 73 s |
  | 3,000,000 x 200 | 32, 16: fail after 11-14 s. 8: ok, 97 s |
  | 2,000,000 x 400 | 8: fails after 14 s. 4: fails after 80 s |

  No thread count is safe for every shape, which is why the fix is a fallback and not a
  cap; `preserve_insertion_order = false` changed nothing. The price is the wait for
  the failed build: the 5M x 100 file shows its first sorted page after 21 s and then
  pages in about 1 s. The fallback takes any build failure except a cancelled or
  interrupted one, so a cache file that cannot be written (a full disk) is covered too,
  and that is how `a_sort_the_cache_cannot_hold_is_paged_from_a_list` reaches it
  without needing an out-of-memory failure. Not built: predicting the failure, so the
  wait is spared.
- `parquet_benchmark` takes a fourth argument, the number of extra text columns:
  `700000 500 5 86` is the 100-column case.
- **`MEMORY_LIMIT` is 2 GB per instance**, and the process peaks above it (DuckDB limits
  its buffer pool only): 3 GB gave 13.0 s / 3.8 GB RSS on the sort above, 2 GB 17.7 s /
  2.65 GB. 1 GB starved the Parquet scan itself.
- **DuckDB creates its spill directory but not its parents**, so `ParquetSession::open`
  creates them; before that, every sort too big for memory failed on a fresh machine.
  The unit tests never spill, which is why only the 50M-row run found it.
- **Sort progress** (`view_progress`): duckdb-rs keeps the connection handle that
  `duckdb_query_progress` needs private, so both DuckDB instances are a `pq/raw.rs`
  `RawDb` - opened through the C API, with the wrapper `Connection` plus one raw "side"
  connection. The SQL tab's side connection is the classifier; the browse instance's
  builds sort caches, with `enable_progress_bar` and `progress_bar_time = 0` set on it,
  so another thread can read its progress and interrupt it. A `building` flag limits
  `view_progress` to the build itself. Measured on 50M rows the figure rose steadily
  from 0 to 100 (the scan is the first half). `interrupting_stops_a_sort_build`
  interrupts without bumping the generation, because with a bump `query_table`
  reports "cancelled" after a build that ran to completion - a test that could not
  tell whether the build stopped, and did not.
- Run targeted Cargo checks from `src-tauri`, the working directory used by `npm run quality`. From the repository root, `--manifest-path src-tauri/Cargo.toml` skips the crate directory's Cargo configuration and can trigger a full DuckDB rebuild with a different linker.
- **CI compiled DuckDB twice per job until `[profile.dev.build-override] debug = false`.**
  Without it, `cargo check`/`clippy` and `cargo build`/`test` compiled libduckdb-sys's
  build script in two profiles (its fingerprints differed only in `profile` and in the
  build script's own dependencies), so the script ran twice and each run compiled the
  C++. Locally it hid in the cache: both outputs existed side by side, so neither
  command rebuilt. `cargo check -v` and `cargo build -v` printing the same
  `libduckdb-sys-<hash>/out` is the check.
- Each session holds an exclusive lock in its cache directory until both DuckDB connections close. On startup the sweep removes abandoned session directories older than 24 hours after acquiring their ownership locks. Earlier versions' unmarked directories stay outside that sweep.
- Timings go through the shipped code: `cargo run --release --example parquet_benchmark [rows]`
  generates its own file and calls `ParquetSession`/`query_table` via `db::bench_api`.
- Cost: `duckdb` with `bundled` + `parquet` (`bundled` alone has no Parquet reader), +35.7 MB
  stripped and a 147 s cold build on 10 cores; it pulls in the Arrow crates.
- **Every path given to a DuckDB reader goes through `pq::file_arg`.** `read_parquet`,
  `read_csv`, `read_json`, `sniff_csv` and the `parquet_*metadata` functions take a glob and
  fall back to the literal name only when the glob matches nothing, so `t[1].csv` next to
  `t1.csv` read `t1.csv`, and `d[12].parquet` read `d1` and `d2` concatenated, under the
  opened file's name (measured on DuckDB 2.0.0). `[`, `*` and `?` are escaped as
  one-character classes (`[[]`, `[*]`, `[?]`); a path with none of them is passed unchanged.
  The SQL tab's `allowed_paths` holds the literal path AND the escaped pattern, because
  DuckDB checks both the pattern and the file it expands to. Outside Windows a name holding
  a backslash as well as a glob character cannot be matched by any escaping tried (`[\]`,
  `\\`), so `ParquetSession::open` refuses it with a message. Two known edges, not fixed: on
  Windows the bracketed path component is compared case-sensitively, so a launch argument
  whose case differs from the real name there fails to open; and the escaped pattern is
  itself an allowed literal path. Pinned by
  `a_bracketed_file_name_opens_that_file_and_not_its_glob_match`,
  `a_bracketed_parquet_name_opens_that_file_and_not_its_glob_matches` and
  `a_bracketed_name_with_nothing_beside_it_still_opens` (the control).
- **Reader SQL built from the file is run as exactly one statement**, through the C API's
  `duckdb_prepare` (`execute_one`), which refuses a second statement. duckdb-rs
  `Connection::prepare` and `execute` run every statement except the last, so they are not
  a single-statement guarantee. The text holds file-derived parts (column names, type text
  such as `STRUCT("it's" BIGINT)`), and it runs before the SQL tab's lock. Both the name
  and the type are quote-escaped in the pinned readers
  (`a_json_file_with_an_apostrophe_in_a_nested_key_below_the_sample_opens`,
  `a_reader_carrying_a_second_statement_is_refused_before_the_lock`).
- **A listed view above `LIST_MAX_ROWS` (20M rows) keeps only its count** and pages with
  `LIMIT/OFFSET` over the sort or `file_row_number` (`View::Counted`); a list of row numbers
  costs 8 bytes per matching row and had no bound for a filtered unsorted view.
- **A Parquet file with a column named `rowid` never uses the sort cache**: the cache table
  is built from the file's column names, so that column hides the table's own `rowid` the
  page query relies on (`a_parquet_file_with_a_rowid_column_sorts_correctly_through_the_cache`).

### The SQLite backend's modules

- SQLite backend code lives under `src-tauri/src/db/`, with `src-tauri/src/db.rs` as a thin facade re-exporting the submodules:
  - `schema.rs` — table/column introspection, the open batch, and row counts
  - `query.rs` — table paging, the rowid-index fast path, and regex filtering
  - `filters.rs` — the `WHERE` clause builder and column-filter operator parsing
  - `sql.rs` — arbitrary SQL execution plus the read-only / ATTACH-DETACH rejection gate
  - `export.rs` — XLSX export
  - `types.rs`, `util.rs` — shared DTOs and helpers (`safe_ident`, `read_row`, `render_real`, `StrErr`)
  - `bench_api` (in `db.rs`) — the one seam `src-tauri/examples/*.rs` may use. The two benchmarks call the shipped functions through a real `open_database` connection; they used to be re-implementations that could drift from what ships. Keep it that way when adding an example.
- Excel export preserves SQLite columns with mixed numeric and text storage classes as text, including compound SQL results with a numeric declaration. Computed columns containing only numeric values export as numbers. DuckDB supplies logical types: only numeric types qualify for numeric cells. A cell over Excel's 32,767 characters is cut; Excel and rust_xlsxwriter (since 0.102) count UTF-16 units, so an emoji counts twice. The command returns the count and `exportNotice.ts` reports it.

### All column discovery goes through `PRAGMA table_xinfo`

- **All column discovery goes through `PRAGMA table_xinfo`, never `table_info`, and `schema::table_columns` is the one place that reads it.** `table_info` omits generated columns; `SELECT *` returns them, and that mismatch corrupts paging silently. `table_columns` returns `visible` (`hidden` 0/2/3, exactly what `SELECT *` returns, in its order) and `declared` (every name, `hidden=1` included, used only for rowid-shadow detection, where erring wide costs the fast path and erring narrow corrupts data). Pinned by `query::tests::{generated_columns_are_reported_and_returned, regex_filter_index_survives_a_preceding_generated_column, generated_rowid_column_shadows_the_alias, generated_rowid_column_does_not_corrupt_paging}`, `schema::tests::get_columns_lists_generated_columns_with_contiguous_cids`, and the CI smoke fixture's `GENERATED ALWAYS` column.

### Every non-trivial view pages from one cached ordered-rowid list

- Every non-trivial view (sorted, filtered, regex-filtered) pages from **one** cached ordered-rowid list per table, built once and sliced per chunk. Its identity is `OrderKey`, and the `regex_signature` field in it is load-bearing rather than decorative: a regex is evaluated in Rust and never reaches the SQL, so two views with different patterns produce an **identical** `where_clause`, `params` and `order_clause`. Without that field one pattern's match set is served as another's, and clearing the regex keeps serving the narrowed set. Tables at the 2,000-column result limit (no room for an extra rowid) and tables with no addressable rowid (WITHOUT ROWID, or all three aliases shadowed) keep the full-scan LIMIT/OFFSET fallback.

### A regex scan selects only the columns a pattern is applied to

- A regex scan selects only the columns a pattern is applied to (`project_regex_columns`), and the filter indices it hands on are indices into **that projection**, not into the table. Semantics, each with its own test in `query.rs`: NULL matches as the empty string, a BLOB never matches, a number matches the text the grid renders, and an unknown column name is an error rather than a silently dropped filter that shows every row (`regex_treats_null_as_the_empty_string`, `regex_never_matches_a_blob`, `regex_on_a_numeric_column_matches_the_text_the_grid_shows`, `regex_on_an_unknown_column_errors_instead_of_showing_every_row`, `regex_filter_matches_the_named_column_when_it_is_not_the_first`, `two_regex_filters_apply_to_their_own_columns`).

### Chunk 0 of an unsorted table is served with `LIMIT`

- Chunk 0 of an unsorted table is served with `LIMIT` and the rowid index is built on the first `offset > 0` (`first_chunk_is_served_without_building_the_rowid_index`). Unfiltered row counts are cached in `DbState::table_counts`, seeded at open and cleared in `clear_caches`; that is sound **only** because of `?immutable=1` (`open_seeds_the_row_count_cache_and_pages_read_it`, `a_view_pages_without_recounting_every_chunk`). Column introspection runs once per `query_table` (`one_column_pragma_per_query`). A crafted `COUNT(*)` cannot abort on allocation (`preallocated_bounds_a_crafted_row_count`).

### REAL cells render as SQLite renders them

- **REAL cells render as SQLite renders them** (`util::render_real`: `3.0`, `1.0e+20`, `-0.0` as `0.0`), so a filter typed against what the grid shows matches. `render_real_matches_sqlite_cast_as_text` checks it against SQLite itself in two classes — byte-identical up to 13 significant digits, same-double beyond, because SQLite's `%!.15g` last digits are approximate. On a column with **no** declared affinity `=<number>` also compares numerically (`filters::tests::exact_match_on_a_column_with_no_affinity_also_compares_numerically`).
- **The range operators do the same on a column with no declared type** (`filters::range_comparison`). SQLite does not convert a bound text operand there, and a number sorts below any text, so `<5` over the integers 1 to 10 in `CREATE TABLE t(v)` or in a view column `a + 1 AS v` returned all ten rows and `>5` none (measured on SQLite 3.53.1). Numeric cells are compared against the number, text cells against the text, each half guarded by `typeof`. A numeric-affinity column keeps its indexed comparison for integral bounds, with storage-class checks for fractional bounds that need them. A BLOB cell in such a column matches no numeric range filter.
- **The same filter must match the same rows on both engines, and `db::tests::a_filter_matches_the_same_rows_on_both_engines` is what holds that.** The grammar is shared (`parse_criteria`), the SQL is not: SQLite leans on affinity, DuckDB casts the operand. One table of filters runs through both builders on real engines over the same ten rows. Add a row to it with every new operator or special case.
- **A filter naming a column the table does not have is an error on both paths**, plain and regex. SQLite does not refuse an unknown double-quoted name by itself: with its default setting `"ghost"` becomes the string `'ghost'`.
- **rusqlite 0.41 takes `&mut Connection` to install the authorizer**, and `column_names()` returns an iterator.

- DuckDB compares integer and DECIMAL filter bounds in exact decimal units. Bind DECIMAL bounds in fixed-point notation, since DuckDB can reject an equivalent exponent spelling before scaling. SQLite compares stored integers against exact bounds on numeric-affinity and untyped columns. STRICT ANY retains its separate storage-class semantics.
- Excel has a 15-significant-digit numeric precision limit. Export keeps longer exact DuckDB decimals as text. SQLite SQL results infer ANY columns from actual cell types; Browse preserves mixed ANY values as text.
- **Excel refuses a whole workbook over one number of more than 254 characters.** Through 0.107.0, `rust_xlsxwriter` wrote `1e300` as 301 digits (jmcnamara/rust_xlsxwriter#253). Both engines produced files Excel refused on 2026-12-29. Version 0.108.0 uses exponent notation. On 2026-12-31 Excel opened both engine exports and read all nine values in each as numbers. Keep the nine numeric cells in `extreme_values_stay_numeric_and_fit_excel` as the regression check. The separate precision rules for integers and exact decimals still apply.

### `dblitz` is a strict read-only SQLite viewer

- `dblitz` is a **strict read-only SQLite viewer** by explicit decision (2026-04-10). Reject feature requests that imply mutation (inline cell edit, delete row, save-as, schema changes) and surface the decision before implementing. Enforcement is in **four** layers — preserve all four when changing query execution or database opening:
  1. Connections open with `SQLITE_OPEN_READ_ONLY`.
  2. Plus `?immutable=1` in the URI: the file is a frozen snapshot for the connection's lifetime, and no `-wal`/`-shm` companion files are ever created (source files may sit in cloud-synced folders other tools write to).
  3. `execute_sql` rejects non-readonly prepared statements (`stmt.readonly()`), and a SQLite authorizer denies ATTACH/DETACH and transactions at the engine level.
  4. `ALLOWED_INTROSPECTION_PRAGMAS` in `schema.rs`: the authorizer checks user pragmas against this list during preparation and denies `PRAGMA journal_mode=wal`. Connection tuning runs before installation.
  - `sql::tests::read_only_connection_refuses_a_write_the_allowlist_does_not_stop` pins "dblitz cannot write" but deliberately not *which* layer stops it: removing `READ_ONLY` alone, or `immutable` alone, leaves it green. Both must go for it to fail, so a layer deleted on its own is caught by review, not by that test.
  - Accepted trade-offs: dblitz does not see live writes from other processes during a session (reopen the file to pick up changes), and a file another process truncates mid-session surfaces as a read error ("database disk image is malformed") rather than a crash. Backend row/index caches need no invalidation because the snapshot is frozen.

### The SQL editor's live check goes through the same gates as Execute

- Generated SQLite completions and lint fixes use backticks for quoted identifiers. A double-quoted column from a different table can silently become a string literal on every row. DuckDB uses double quotes.

- **The SQL editor's live check goes through the same gates as Execute, and must keep doing so.** `db::sql::prepare_checked` holds the ATTACH/DETACH gate, the prepare and the `stmt.readonly()` gate; `execute_sql` and `validate_sql` both call it, and `validate_sql` never steps. The Parquet side shares `refusal_message` and the classifier. The frontend disables Execute while the check reports an error for the exact text that would run (`blockReasonFor`), so a check that drifted from Execute would block valid queries. Pinned by `validate_sql_agrees_with_execute_sql_on_every_rejection` and `validate_matches_execute_and_never_runs_the_statement`. Four facts behind the design:
  - `validate_sql` takes the connection with `try_lock` and answers "no verdict" (`None`) when it is busy, so a check typed during a long query neither waits nor delays Execute (`validate_sql_gives_no_verdict_instead_of_waiting_for_a_busy_connection`).
  - For a malformed second statement rusqlite reports a byte offset within the suffix it prepared. Rebase before UTF-16 conversion. SQLite's error offset comes from rusqlite's `Error::SqlInputError`, which exists only under `modern_sqlite` (implied by `bundled`). DuckDB's C API has no position; `pq::sql::duckdb_error_offset` parses the `LINE n:` excerpt and `^^^` marker at the end of its messages (character columns, long lines windowed with `...`) and drops the offset unless the excerpt matches the source line. Offsets cross IPC as UTF-16 indices (`SqlCheck::problem`).
  - The function lists the editor suggests live in `src/lib/components/sqlFunctions.json` and are checked against both engines by `every_function_the_editor_suggests_exists_in_the_bundled_*`. The bundled SQLite has no `SQLITE_ENABLE_MATH_FUNCTIONS`: `sqrt`, `ln`, `pow` do not exist. DuckDB's `coalesce` and `ifnull` are parser special forms missing from `duckdb_functions()`.
  - `@codemirror/lint`'s `forceLinting` does nothing unless a check is already scheduled; a database switch re-checks through `requestRecheck` (a state effect the linter's `needsRefresh` watches).

### `PRAGMA mmap_size` must not come back

- **`PRAGMA mmap_size` must not come back.** With `immutable=1` there is no locking, so a file shrinking under an open mapping killed the process with SIGBUS and printed nothing. Removing it turns that into the recoverable error above, and it was not even a win: mmap only helped repeated warm `COUNT(*)`, and cold every measured operation was slower with it. `schema::tests::open_database_does_not_memory_map_the_file` asserts `PRAGMA mmap_size` reads 0; the reasoning is in the comment at the open batch.

### There are two read-only connections to the same file

- **There are two read-only connections to the same file.** `conn` serves `query_table`/`count_rows` and owns the table-keyed caches; `aux_conn` serves `execute_sql`, `get_schema` and `get_columns`, so the SQL and Structure tabs do not queue behind a multi-second sort (0.02 ms against 734 ms during a 0.8 s sort of 5,000,000 rows). Two connections agree only because of `?immutable=1` — one frozen snapshot — so removing `immutable=1` means removing the second connection in the same change. Both are built by `schema::open_read_only_connection` (same flags, URI, open batch and authorizer, so they cannot drift), each tab has a separate interrupt handle and generation, both are interrupted on file switch and dropped by `close_database`, and `open_database` is the only site taking more than one lock: the order is `conn` -> `aux_conn` -> `table_counts`. Pinned by `sql::tests::execute_sql_does_not_wait_for_the_browse_connection`, `sql::tests::cancel_interrupts_the_secondary_connection` and `schema::tests::secondary_connection_enforces_every_read_only_layer`.

### Windows duplicate-instance detection is keyed by a hash of the path

- **Windows duplicate-instance detection is keyed by a 64-bit hash of the resolved Windows path**, held in the `dblitz_db_path` window property (`SetPropW` stores one pointer-sized value, which is why it is a hash and not the string). It is not filename-only matching: same-named databases in different directories must open separately. Both the writer and the reader take their path from `launch_argument()`/`resolve_launch_argument()`, so no caller can hash a raw `argv[1]` against a marker holding the resolved path (`launch::open_request_tests::every_caller_of_the_launch_argument_gets_the_absolute_path`). The `FlashWindowEx` call that follows `SetForegroundWindow` in `try_activate_existing` is deliberately unconditional and must stay: activation is usually denied by the foreground lock, and without the flash the second launch exits silently and reads as "dblitz refuses to open this file". See the comment there for why the outcome cannot be tested reliably.

### A launch argument is the one path that arrives relative

- **A launch argument is the one path that arrives relative** — dialog, drag-and-drop, recents and macOS document-open events are all absolute. `absolutize_launch_path` resolves it in `launch.rs` rather than inside `path_to_sqlite_uri`, because the absolute form is also what lands in recents, is hashed into the config key, and is compared by the duplicate-instance check.

### A view-config save carries its own database path

- A bare filter operator is a draft. Delay only edits to that field. Other filters, sorting and visibility changes use complete segments, including when a hidden column contains an old draft. Never persist an incomplete pin.

- **A view-config save carries its own database path; the backend must never pick one from mutable state.** `save_view_config` is `#[tauri::command(async)]`, so it runs at a time the frontend does not control while `state.current_path` moves. `store.svelte.ts` serializes saves on their own chain (separate from `databaseRequestQueue`, so successive edits can be saved while another file opens) and captures the path *and* a detached JSON copy of the config at enqueue time — `$state.snapshot` returns the same object under this repo's vitest setup, so later edits still reached the queued save. The backend writes to the path it was handed: a save legitimately outlives its session, and the path is a lookup **key**, not a destination. Pinned by `store.svelte.test.ts` ("saves under the database that was open when the change was made", "serializes saves so an older snapshot cannot overwrite a newer one", "captures the config at enqueue time") and `config::tests::{save_config_keys_strictly_off_the_db_path_it_is_given, config_path_for_db_stays_inside_the_config_dir}`.

- Loading and saving use the identity captured at open, even if a Windows junction is later retargeted. Reopening a file waits for the last save under that identity. A temporary read error aborts the active settings load before autosave can replace the file. A different file can open while that save is pending. If column discovery failed at open, Browse retries it before repairing the selected table's settings.

The SQL history is shared by all windows on the same WebView origin. Each append writes an individual local-storage key, and the legacy history array supplies older entries during the changeover. The concurrency test interleaves two writers after they choose their ordering keys.

### The config key is a hash of the normalized path

- Windows uses the filesystem's resolved spelling of an existing path for the window marker, recents and the per-database config hash. Unicode lowercase can collapse two distinct filenames. Config reads also recognize legacy folded and raw keys. Unix path keys remain byte-exact. Recents cache identities at insertion so opening a local file does not resolve unrelated network paths.

### An `await` in a component publishes only if it still owns publication

- **An `await` in a component publishes only if it still owns publication.** Two facts, both captured BEFORE the await: a monotonic per-caller token and `appState.dbOpenGeneration`. The token alone lets a closed database's answer repopulate a reset panel; the generation alone lets two requests inside one session finish out of order and label table B with table A's columns. `createSessionOwnedRequest` in `sessionOwnedRequest.ts` is the seam — a publication guard, not a request bus: it cancels nothing, the in-flight call still completes and its answer is dropped, and its errors are gated too. Users: `DatabaseStructure.svelte` and `createSqlExecution` in `sqlExecution.ts` (a SQL result from a closed or replaced session is dropped, writes no history entry, and clears `running`). `store.svelte.ts` and `virtualRows.svelte.ts` enforce the same rule inline. Pinned by `sessionOwnedRequest.test.ts` and `sqlExecution.test.ts`.
- **`reloadData` resolves true only when it published its first chunk and is still current.** The `selectTable` auto-fit tail keys on that, because comparing table names cannot tell two selections of the same table apart: a double-click during a slow first load auto-fitted on an empty row cache and saved header-only widths.
- Browse cancels only Browse work, including the DuckDB sort builder. SQL cancels its own statement and classifier. Opening a file retires both generations. A failed open can leave the old view current, so `retryAfterCancel` still retries an interrupted first chunk or count once.
- Record the filter snapshot at the start of every browse reload. Sorting can apply a filter before its debounce timer fires. Undoing that edit must compare against the snapshot the sort actually queried.
- A successful native open changes which file all subsequent IPC requests use, even when another open is queued. Retire the old view when the backend swaps. Structure also clears the previous columns as soon as a new table is selected.

### Find in the grid searches the rows the grid shows

- **Find in the grid (`gridFind.ts`, DataGrid's find bar) searches the rows the grid shows, through the grid's own row source.** It loads rows with `getVisibleRows`, so it uses the grid's chunk size: asking the backend for bigger pages to scan faster would rebuild the rowid index, which is keyed by chunk size (`rowid_index_rebuilds_when_chunk_size_changes`). It matches the cell strings the grid renders, NULL never matches, and a block that fails or comes back short stops the search with an error, never "No match" for rows it did not see. It stops when `viewToken` (the `virtualRows` epoch; the `rows` array identity in static mode) or the `columns` identity changes, so a filter edit mid-search cannot select a cell in the new view. Ctrl+F belongs to the grid and Ctrl+Shift+F to the column finder; the window-level key handler ignores events that are already `defaultPrevented` (CodeMirror's own search in the SQL editor) and grids that are not on screen (both tabs stay mounted). Vertical reveal goes through `scrollTopToRevealRow`, which centres the row because the compressed spacer's ratio exceeds one pixel per pixel; pinned for 1.8M and 100M rows in `gridGeometry.test.ts`.
- **While the row count is pending, Find does not search and Ctrl+A does not select.** A filtered view's provisional total is at most one chunk, so a walk over it answered "No match" for rows it never saw, and even a hit could be the wrong one. `findCell` answers `{kind: "incomplete"}` when the count is pending at the start or the total moves during the walk, and the grid shows "Still counting rows".
- **A cell selection is cleared when the view token or the column set changes** (`createViewChangeDetector` in `cellSelection.svelte.ts`, called from a DataGrid `$effect`). The column list is compared by identity, which is safe only because `BrowseData` passes a list that `stableColumnList` keeps identical while the names are unchanged. The jsdom grid tests mount DataGrid for Find, count and copy. The view-change detector has separate tests for clearing a selection.

### A column preset stores the visible columns, in order

- **A column preset stores the VISIBLE columns in order, not the hidden ones**, so a column the table gains later stays hidden when the preset is applied. Presets live per table in the file's `ViewConfig` (`column_presets`, `#[serde(default)]`); `sanitize_column_presets` drops blank names and empty presets, caps names at 64 chars and dedupes by name. Applying one, and Show all / Hide all, is one `updateTableConfig` call, so one save rather than one per column.

### A column's display name is not its identity

- **A column's display NAME is not its identity, and the clipboard is not a `join`.** `SelectionData` carries `columnIndices` and types are recovered positionally, because a result set may legitimately repeat a name (`SELECT a.value, b.value` typed `INTEGER, TEXT`). Serialization lives in `clipboardTable.ts` and puts both an HTML table and RFC 4180-quoted TSV on the clipboard, so a cell holding a tab or newline cannot become extra columns or rows. Neither form is byte-exact in every target — a tab survives exactly only in the plain-text form — but the pasted table always has exactly the selected rows and columns. Pinned by `selectionData.test.ts` ("records the source column index of every header", "resolves a later duplicate column name to its own declared type") and `clipboardTable.test.ts` ("round-trips cells containing tab, LF, CRLF and quotes").

### There are two column-reorder implementations

- **There are two column-reorder implementations and only one of them has ever been proven in WebView2.** `DataGrid`'s header reordering uses mouse events with a movement dead zone and document-level cleanup (`dragReorder.svelte.ts`, tests in `dragReorder.test.ts`); `ColumnSettings.svelte` uses HTML5 drag-and-drop with `dataTransfer`, driving the same `onReorder`. Do not replace the mouse-event path with HTML5 DnD without proving it in the Windows WebView2 runtime — and note the `ColumnSettings` path carries exactly that unproven risk today.
- Both start from `reorderColumn` in `columnView.ts`, which takes the order the grid shows (`orderColumns`), so a column the file gained after the order was saved can be dragged.

## CI

### The four workflows, and the tests that pin them

`.github/workflows/checks.yml` runs frontend checks, a Rust backend matrix
(ubuntu/windows/windows-arm/macos, clippy `-D warnings` on every leg), and a
`smoke` job. `.github/workflows/release.yml` runs on a `v*` tag,
`.github/workflows/sign-rehearsal.yml` is started by hand (see *Windows code
signing* below), and `.github/workflows/audit.yml` runs `cargo audit` every
Monday (see *Expected `cargo audit` noise*). All four are pinned and bounded;
`src/lib/releaseWorkflow.test.ts`, `checksWorkflow.test.ts`,
`updaterConfig.test.ts` and `windowsSigning.test.ts` fail on any drift.

Those tests read the workflow text, so a loose match passes with the setting
gone: `max-parallel: 1` survived its deletion because two comments quote it,
the Apple step's `exit 1` because the slice ran on into the Windows steps, the
verify step's `||` turned `&&` because only a fragment of the condition was
matched, and the release's `cancel-in-progress: false` set to `true` because
the build job has a line of its own. Check the frontend job alone for the full test command (the Windows job runs a subset) and compare the actual Apple signing loop names, including duplicates. Each new assertion strips comment lines,
slices to the one step or job, matches the whole expression or anchors the
block, and must turn red on its mutation. Every assertion needs the same
treatment: mutate the workflow, see it fail, restore. The command tests move
one line at a time into an unrelated job in memory and require its own step
to fail the check. The direct Node invocation in the native jobs also makes
Knip discover the script. The Linux xvfb wrapper alone did not.

`run:` blocks take runner values from the environment (`$GITHUB_REF_NAME`,
`$GITHUB_REPOSITORY`, `$env:GITHUB_REF_NAME` in PowerShell) and never a
`${{ github. }}`, `${{ secrets. }}` or `${{ inputs. }}` expression: an
expression is pasted into the script before the shell parses it.
`releaseWorkflow.test.ts` fails on one.

### `DirectoryNotEmpty` from `libduckdb-sys` on Windows is the restored rust-cache

`Checks` failed on both Windows legs after the `Cargo.lock` update for 26.10.5:
`unpacking bundled DuckDB sources: Os { code: 145, kind: DirectoryNotEmpty }`. The
build script unpacks into a staging folder and renames it onto
`target/duckdb-sources/<hash>`, and that rename fails when the folder exists without
its `.complete` marker.

The marker goes missing when the cache is saved. `rust-cache`'s `cleanTargetDir`
treats a folder under `target` as a profile only if it has `build`, `.fingerprint`
or `deps`. Any other folder it descends into, deleting every file and keeping the
subfolders. So the cached `duckdb-sources/<hash>` is a tree of empty folders. The
cache key does contain the lockfile hash, but the restore key falls back to the
newest cache without it, so a `Cargo.lock` change restores that tree. On that run the
Windows legs ran the build script again, and macOS and Linux did not compile
`libduckdb-sys` at all, so they passed with the same folder. Why cargo reran it only
on Windows is not known.

`scripts/drop-incomplete-duckdb-sources.sh` now removes such a folder after the
restore, in both `checks.yml` jobs that restore a Rust cache, and prints what it
kept or removed. The release workflow does not run it: its legs log `No cache found`
on a new tag, because a tag cannot restore a cache saved on another tag. A tag moved
after a leg finished could hit the error. If the error comes back, delete the caches
and rerun the failed jobs; the cold build passed that way:

```bash
gh cache list --key v0-rust-backend-Windows_NT
gh cache delete <key>
gh run rerun <run id> --failed
```

### Every `uses:` is pinned to a full commit SHA

- **Every `uses:` in every workflow is pinned to a full 40-character commit SHA with a `# vX.Y.Z` comment.** The release build job holds the updater's minisign private key, the Apple credentials and a contents-write token at once (and, on the Windows leg, the login to the code signing certificate), and a mutable ref decided which code received them — note `dtolnay/rust-toolchain@stable` is a **branch**, which the shorthand disguises as a toolchain channel. Pinning does not make an action trustworthy; it makes the version reviewable and makes an upstream change arrive as a diff. `.github/dependabot.yml` advances the pins monthly in **two** groups: `tauri-apps/tauri-action` is excluded from the wildcard group and gets a `release-critical` group to itself, because it is the one action handed the signing material and the one whose breakage is silent (a bad `latest.json` publishes green and updates nobody). Dependabot cannot see a branch SHA at all, so check `gh api repos/<owner>/<repo>/tags` before pinning anything new.

### `dtolnay/rust-toolchain` is pinned to tag `v1`

- **`dtolnay/rust-toolchain` is pinned to tag `v1`, where `toolchain` is a required input**, so all three call sites pass `with: toolchain: stable`. Dropping that `with:` block fails the action, not the build — it is load-bearing, not decoration.

### Every job has a `timeout-minutes` with its observed maximum

- **Every job has a `timeout-minutes` with its observed maximum in a comment next to it**, so an infinite hang costs minutes rather than six hours. The release `build` legs are 90 minutes each and `max-parallel: 1`, so the job as a whole can legitimately take five times one leg, one per platform.

### Every workflow defaults to `permissions: contents: read`

- **Every workflow defaults to `permissions: contents: read`**, with `contents: write` granted only to `create-release`, `build` and `publish`. `update-tap` goes the other way to `permissions: {}` because it authenticates as `TAP_GITHUB_TOKEN` throughout. `releaseWorkflow.test.ts` fails when any other job in any workflow asks for `contents: write`.

### `release.yml`'s concurrency group is the workflow, not the ref

- **`release.yml`'s concurrency group is `${{ github.workflow }}`, not the ref, with `cancel-in-progress: false`.** Each tag is its own ref, so a ref-scoped group would serialize nothing; two overlapping releases would then race the same `latest.json`.

### Linux jobs run on `ubuntu-24.04`, never `ubuntu-latest`

- A Linux binary runs only on a glibc at least as new as the one it was built against, so the release image sets the oldest distribution the `.deb` and AppImage support. Every release through v26.10.5 was built on Ubuntu 24.04.
- `ubuntu-latest` moved to 26.04 in the first week of November 2026 with no change in this repo. The backend jobs stayed green because every package in `.github/tauri-linux-deps.txt` exists on 26.04; the first sign was the smoke job failing with `E: Package 'webkit2gtk-driver' has no installation candidate` (26.04 renames it `webkitgtk-webdriver`). Had the smoke job not failed, the next release would have raised the glibc floor unnoticed.
- All Linux jobs in `checks.yml` and `release.yml` now name `ubuntu-24.04`, and `releaseWorkflow.test.ts` fails on any `ubuntu-latest` outside a comment. Moving to 26.04 is a decision about supported distributions: change every site, rename the WebDriver package in the smoke job, and say so in the CHANGELOG.

### The Linux build prerequisites live in one file

- **The Linux build prerequisites live in one file, `.github/tauri-linux-deps.txt`**, read into `$deps` at all four apt sites with an emptiness check (a bare `$(grep ...)` substitution lets `apt-get` exit 0 on a missing file). Before it existed, `checks.yml` gated main against `libappindicator3-dev` while `release.yml` shipped installers built against `libayatana-appindicator3-dev`. The smoke job appends `webkit2gtk-driver xvfb` on its own install line. A composite action was rejected: `uses: ./...` cannot be SHA-pinned and would fail the pin test.

### The packaged-app smoke test, and exactly what it does not cover

Run `npx tauri build --debug --no-bundle` then `node scripts/smoke-test.mjs --native`
on macOS and Windows x64. These checks run in the existing backend jobs. The
Linux `smoke` job uses `xvfb-run --auto-servernum node scripts/smoke-test.mjs`
with tauri-driver and WebKitWebDriver. Neither route needs signing credentials.

On macOS, the Tauri CLI sets `MACOSX_DEPLOYMENT_TARGET=10.13` by default.
Switching between that and an unset target recompiles DuckDB (381 objects).
The backend CI job exports the same value before Clippy and tests. Keep it
aligned if `bundle.macOS.minimumSystemVersion` or the CLI default changes.

Both routes pass real files through the normal launch path, `get_initial_file`,
`open_database` and `query_table`. Check all nine cells in order for each of
SQLite (including a generated column) and Parquet (including LIST values).
The native runner sets `DBLITZ_SMOKE_DIR` to isolate settings and suppress OS
recents. A debug-only observer reads the DOM through `eval_with_callback`.
Start observation on `PageLoadEvent::Finished`. On WKWebView an earlier call
can queue the script without its callback, so even a populated grid times out.
A timeout, early exit or missing snapshot fails the check. The Linux runner
reads the grid independently using WebDriver.

**Linux WebDriver does NOT catch removal of `connect-src ipc: http://ipc.localhost` from the
CSP, and that was measured, not assumed.** The directive was deleted on a
throwaway branch on 2026-08-05 and **all five jobs stayed green**, while a probe
in the same run showed a cross-origin fetch still blocked — so the CSP is
enforced and the `--debug` build is not the reason; wry's Linux IPC simply does
not travel over a channel `connect-src` governs. The native tests exercise WebView2 and WKWebView. Their ability to catch a
specific CSP regression needs separate evidence. `checksWorkflow.test.ts`
checks both endpoints directly in the configured `connect-src` directive.

Two things worth keeping from how that was found. **Falsifying a gate can
disprove its scope rather than its correctness** — the job worked exactly as
built; what was wrong was the comment claiming which defect class it stopped,
and a comment asserting protection that does not exist is worse than none,
because the next person reads it and stops checking. And **the first
falsification attempt is cheap**: one throwaway branch, with the branch added to
`on.push.branches` so no PR ref is created (PR refs are owner-undeletable — see
the `xlsxturbo` cleanup). Keeping the other jobs enabled during the experiment
is what turned "smoke went green" into "smoke went green *and* nothing else
caught it either", which is the more useful result.

### CodeQL runs as GitHub default setup, and a push during its run gets no scan

CodeQL has no workflow file here: it is GitHub's default setup, enabled on
2026-12-20 for Actions, JavaScript/TypeScript, Python and Rust, with a weekly
schedule plus a scan on every push to `main`. Its first run (09:46 UTC, on
`73df0d6`) raised six `js/incomplete-sanitization` alerts; `221b974` fixed all
six, but it was pushed while that first run was still going, and no scan was
started for it, so the alerts stayed open on fixed code. Re-applying the
config with `gh api -X PATCH .../code-scanning/default-setup -f state=configured`
does not start a scan either: it answers with the id of the old run. Read
`gh api repos/tstone-1/dblitz/code-scanning/analyses` to see which commit the
open alerts were measured on before treating them as live.

## Security

### Security reporting, and what is in scope

- `SECURITY.md` is the public reporting policy. Reports go through **GitHub
  private vulnerability reporting**, which is **enabled** on the repo (it was off
  until 2026-08-05; a policy file pointing at a disabled channel sends reporters
  to a button that does not exist). Toggle with
  `gh api -X PUT|DELETE repos/tstone-1/dblitz/private-vulnerability-reporting`.

- No contact e-mail appears anywhere public, deliberately — the advisory flow is
  the channel, and it keeps the personal address off a public repo.

- In scope, and worth knowing when triaging: a bypass of **any** of the four
  read-only layers above, a crafted database file (the app's one genuinely
  untrusted input), updater signature verification, webview escape, and a file
  signed with the Windows certificate that the release workflow did not build.
- The hook reads private expressions from the audit script's `$ForbiddenPatterns` and `$ForbiddenCommitMessagePatterns` arrays for outgoing contents and messages respectively. Its strict reader blocks an empty list, unexpected syntax, or an expression it cannot translate. Pattern values and matched lines stay out of its output. When PowerShell 7 is available the private audit runs in a disposable checkout of the proposed revisions. Its diagnostics are private and only the verdict is reported.
- Git supplies one update per pushed ref on standard input. The hook searches the committed tree at each outgoing tip and each intermediate commit, covering all tracked file names, including `.mjs`. For a new ref, it uses the destination's advertised refs to identify already-published history. An unavailable remote, unreadable object, or search error blocks the push.
- `src/lib/prePushHook.test.ts` exercises the hook against local synthetic repositories and a private pattern fixture. Never put a real blocked value into this repository to test the hook.
### The pre-push hook holds none of the names it blocks

- `.githooks/pre-push` runs the maintainer's private public-safe audit before a push and blocks the push when that audit script is not found. Until 2026-11-10 its fallback for a machine without `pwsh` carried its own copy of the blocked names, split across `printf` calls: that stops a grep and nothing else, and this file is public. The values are still in the history before that date.
- The fallback now reads the patterns at run time from the `$ForbiddenPatterns` array of the audit script it found, and reads it strictly: a line of any other shape, a regex construct it cannot rewrite for POSIX `grep -E`, or an empty list blocks the push with a message to install PowerShell 7 or set `SKIP_AGENT_MEMORY_AUDIT=1`. A layout change in the private script therefore blocks pushes rather than dropping patterns.
- The hook checks outgoing revisions with `git rev-list` and searches each committed tree with `git grep`. Enumeration and read failures block the push.
- Never put a blocked value into this repository to test the hook: run it with `pwsh` off `PATH` and `HOME`/`USERPROFILE` pointing at a scratch folder whose `agent-memory/bin/audit-agent-memory.ps1` holds a synthetic pattern.

## Release

### Five version files must agree

- Versions use CalVer `YY.M.MICRO`. **Five** files must agree: `package.json`, `package-lock.json` (top-level *and* `packages[""]`), `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` (the crate's own entry) and `src-tauri/tauri.conf.json`. Nothing fails when any of them drifts, which is how 26.7.6 shipped on a stale lockfile and how `Cargo.lock` was still on 26.8.1 while 26.8.2 was staged.
- **`node scripts/bump-version.mjs <YY.M.MICRO|next> [--release [date]]` sets all six sites** (since 2026-10-29). It edits text, so formatting stays; every JSON edit is re-parsed and compared with everything but the version fields, and the `Cargo.lock` edit is confined to the crate's own `[[package]]` block, the one line `cargo check` would write. It then runs `release-preflight.mjs`'s checks on what it wrote: `checkVersionFiles` without `--release`, the full tag contract with it. CHANGELOG: a pending `## [x] - Unreleased` heading is renamed to the new version (more than one is refused); `--release` dates it and refuses when the version has no section. Its main-module guard is the preflight's exported `isMainModule`, for the reason under *A script's main-module guard is part of the gate*. `src/lib/bumpVersion.test.ts` runs it on the real files and from a path with a space.
- **A test that reads the repository's own files must pass at every point of the release cycle.** The first release with the bump script failed CI's `quality` job: three tests ran `--release` on the real CHANGELOG and assumed a pending `Unreleased` section, which the release commit itself dates away. The local gate ran before the bump and was green. They now add a pending section to their copy when there is none, and bump to `99.1.0`, a version the repository will not reach. Run the full gate once more *after* `bump-version.mjs --release`, on the tree the tag will point at.

### The `preflight` job proves the tag names the version

- **The `preflight` job proves the tag names the version being published, and `create-release` needs it.** Everything else in `release.yml` is thorough about what it builds and signs, and none of it looks at the tag — so a `v26.8.2` tag on 26.8.1 manifests would publish 26.8.1 installers and updater metadata as 26.8.2 with nothing red anywhere. `scripts/release-preflight.mjs` checks CalVer and all five version files plus a **dated** `CHANGELOG.md` heading, before the draft release exists. It is dependency-free on purpose so an install failure cannot take the gate out; run it locally with `node scripts/release-preflight.mjs vYY.M.MICRO`. The `Cargo.lock` entry is looked up by the name `Cargo.toml` declares, and the `name =` match is anchored to the start of a line inside each `[[package]]` block — a substring search finds the crate again inside another package's `dependencies = [...]` array and reports a phantom duplicate. `src/lib/releasePreflight.test.ts` pins each version file failing on its own, plus a positive control.

### A script's main-module guard is part of the gate

- **A script's main-module guard is part of the gate.** That guard used to be a string comparison of `import.meta.url` against a `file://` URL built from `process.argv[1]`, which is false from any path containing a space (percent-encoding) or reached through a symlink (realpath): the script then exited 0 having run no check at all, and the workflow read that as a pass. It is now `import.meta.main` with a realpath fallback, and the workflow additionally greps the output for `^[OK] Release preflight`, failing with an explicit error otherwise. Any new gate script gets both halves. Pinned by `releasePreflight.test.ts` ("the preflight CLI actually runs from an awkward path") and `releaseWorkflow.test.ts` ("blocks draft creation on it").

### The `Unreleased` heading form is safe here

- The `## [version] - Unreleased` heading form is safe **here** — checked 2026-08-23: `release.yml` writes fixed notes pointing at CHANGELOG.md and never slices a section out of it by version heading, so a forgotten rename cannot publish a release whose notes say "Unreleased". Re-check that if the release notes ever become generated. Since 26.8.2 a forgotten rename is also **caught**: preflight requires a `YYYY-MM-DD` date on the heading for the tagged version.

### A long release run is not necessarily stuck

- A full release run takes about two hours: 132 to 137 minutes for 26.10.0, 26.10.2 and 26.10.3 (measured 2026-10-29), because the build legs run one at a time (`max-parallel: 1`) and each compiles the bundled DuckDB. A cold Rust cache adds more. Confirm the active job step before treating a long run as stuck.

### The draft release needs the numeric `releaseId`

- The draft-first release workflow must pass the numeric `releaseId` from `create-release` to `tauri-action`; GitHub's tag lookup returns 404 for a draft release, so reverting build uploads to `tagName` breaks the matrix.

### Expected `cargo audit` noise

- **`.github/workflows/audit.yml` runs `cargo audit` on `src-tauri/Cargo.lock` every Monday and on demand, and fails on every finding not allowed below.** A vulnerability is never allowed: it is fixed. The first three warnings come from Tauri on Linux. The last comes from DuckDB on all platforms:
  - `RUSTSEC-2026-0370`, `RUSTSEC-2026-0371`, `RUSTSEC-2026-0372`: `zvariant`, `zbus_names` and `zvariant_derive`, unmaintained. They come with `zbus`, which `tauri-plugin-opener` uses on Linux to ask the file manager over D-Bus to show a file.
  - `RUSTSEC-2026-0543`: unmaintained `chrono` is required by Arrow 60 via DuckDB. dblitz has no direct dependency to replace. On each DuckDB or Arrow upgrade, run `cargo tree -i chrono` and remove the exception once the tree is clear. [Arrow's migration to jiff](https://github.com/apache/arrow-rs/issues/9183).
- The workflow's list and the one above must name the same entries, each with its reason in the workflow; `checksWorkflow.test.ts` holds them equal (it reads every RUSTSEC ID and every "yanked" crate in the sub-bullets above, so history goes here, not there). A yanked `async-executor` 1.14.0 under `zbus` was on both lists until the 26.11.0 `cargo update` moved it to 1.14.1, and `proc-macro-error` (RUSTSEC-2024-0370) and `glib` 0.18 (RUSTSEC-2024-0429) until Tauri 2.13 moved the Linux webview to GTK 0.19 and `glib` 0.22 in 26.12.0. A finding is added to both only with a reason, and the workflow warns about an allowed entry that nothing matches any more, so the list shrinks. The report is read as JSON: cargo-audit exits 1 for a vulnerability and for a crash alike, passes warnings unless told otherwise, and its `--ignore` cannot name a yanked version. The BUILD.md pre-release `cargo audit` stays: the workflow says nothing about a lockfile that is not yet on `main`.
- Check the full lockfile diff after a targeted security update. Updating `zbus` to 5.19.3 also switched unrelated dependency edges to older `windows-sys` and `getrandom` versions. Keeping only the `zbus` and `zbus_macros` changes passed `cargo tree --locked --target x86_64-unknown-linux-gnu -i zbus` and `cargo audit` in `src-tauri`. The only Linux caller was `tauri-plugin-opener`, acting as a D-Bus client.
- The npm `cookie` override (`^0.7.2`) that answered an old finding on the unreachable SvelteKit SSR path was removed with SvelteKit 3, which needs `cookie` 2; re-evaluate a `cookie` finding if one reappears.
- GitHub withdrew the former build-time deepmerge advisory. The development audit was clean with deepmerge 4.3.1 installed on 2026-11-24. [Advisory history](https://github.com/advisories/GHSA-gcqx-w48m-w2h4).

### In-app updater

- **The updater's minisign private key is the most safety-critical secret in this repo.** It lives in the maintainer's password manager and in the `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` repo secrets; the public key is committed in `tauri.conf.json`. It is a **dblitz-only** key — deliberately not shared with `screenpick`. Losing it permanently orphans every installed copy: a new key cannot sign for clients holding the old public key, so each user would have to reinstall by hand. It is unrelated to OS code signing and is not fixed by adding an Apple Developer ID. Never print, echo, or paste the private key into a tool call; custody and regeneration live in [BUILD.md](../BUILD.md#updater-signing-key).
- **A release with no `latest.json` updates nobody, and looks green.** When the signing secret is missing or empty, `tauri-action` logs "Signature not found for the updater JSON. Skipping upload..." and still succeeds. The release ships with installers and no manifest, and the failure only surfaces as users silently never updating. The publish gate now requires the draft manifest. BUILD.md also checks the published copy.
- **The release matrix must stay `max-parallel: 1`.** `tauri-action` builds `latest.json` by read-modify-write against the release asset, so parallel legs clobber each other's platform entries and produce a manifest that updates only some platforms. dblitz has five legs (two of them macOS, two Windows), so this bites harder here than in a two-leg repo. Before publishing, the job compares the updater key with the previous release and checks all five required platform mappings against the draft's asset inventory. It verifies the bytes for every advertised payload with Minisign and requires the signed version to match the tag. The GitHub CLI refuses `--slurp` with its built-in `--jq`: pipe the paginated response into external `jq` to combine the asset pages. The verifier was exercised against all seven payloads and twelve platform entries published for 26.11.0.
- **Not every install can self-update, and the UI must not pretend otherwise.** The updater hands its payload to an installer, and neither a package-managed Linux install nor a standalone Windows exe has one that owns this copy. `InstallProvenance` in `updates.rs` enumerates all five artifacts and `self_update_supported` matches exhaustively, so a new artifact cannot inherit a default answer. Do not "fix" the gate by always offering the install. Pinned by `updates::tests::{macos_can_always_self_update, installed_windows_build_can_self_update, portable_windows_build_does_not_offer_install, linux_appimage_can_self_update, linux_deb_or_rpm_cannot_self_update}`.
- **Windows provenance is read from the registry, not guessed from the path.** `windows_install_provenance` in `platform/windows.rs` compares the running executable's directory against the `InstallLocation` the NSIS installer recorded under `Software\Microsoft\Windows\CurrentVersion\Uninstall\dblitz` (HKCU per-user, HKLM per-machine; the value is stored **with** surrounding quotes, so it must be trimmed). Path identity is the test rather than the key merely existing: a user can have dblitz installed *and* be running a portable copy out of Downloads. Anything unreadable reports portable, because the two failure directions are not symmetric — wrongly claiming portable costs one manual download, while wrongly claiming installed runs the NSIS installer, which cannot find the standalone exe and instead creates a *second*, installed copy at the new version while the file the user launches stays old. The last segment of that key is `productName` and nothing at build time couples them (`uninstall_key_tracks_the_bundle_product_name`).
- **`updates.rs` is deliberately pure** — no `tauri::` imports, no env reads, no `cfg!`, no registry access. Everything host-dependent is resolved in `lib.rs` and arrives as one `InstallProvenance`, which is what lets the Linux *and* Windows gates be unit-tested from any machine. Keep it that way. The `allow(dead_code)` on the enum is there because every build constructs exactly one variant; the tests construct all five.
- **`ConfigStore::record_run_version` is destructive by design.** It returns the previous version and immediately overwrites it, so "did we just update?" is only answerable at the moment it is called. `lib.rs` calls it once in `setup` and caches the result as `UpdateStatus` app state; a command that re-derived it on demand would always answer "no" (`record_run_version_is_a_no_op_on_an_unchanged_relaunch`).
- Writers read app settings with `read_app_config`. An I/O error must stop the write, including the version update on startup. A default for display must never replace unreadable settings.
- **New `AppConfig` fields need `#[serde(default)]` and a matching manual `Default`.** `load_app_config` falls back to `AppConfig::default()` on any parse error, so a field without a serde default makes every older `app.json` unparseable and silently wipes the user's recent-files list. And because `check_for_updates_on_startup` defaults to `true`, `Default` is hand-written — a derived one would give `false` and diverge. Pinned by `config::tests::{app_config_default_matches_its_serde_default, pre_updater_app_config_still_parses_and_keeps_recents}`.
- **A local updater test build shares the real app's bundle identifier** (`com.tstone.dblitz`), so it writes into the real `app.json`. Clear `last_run_version` afterwards or the next real launch believes it just updated.

### Distribution and the Homebrew tap

- Pushing a `v*` tag triggers `.github/workflows/release.yml`: it runs preflight and the quality gate, creates the GitHub release, builds/uploads artifacts (macOS `.dmg` for `aarch64` + `x64`, Windows, Linux), then the `update-tap` job auto-bumps the Homebrew cask.
- The macOS app is distributed via the Homebrew cask `dblitz` in the tap repo **`tstone-1/homebrew-dblitz`** (`Casks/dblitz.rb`). The cask URL pattern is `dblitz_<version>_<arch>.dmg` with `arch arm: "aarch64", intel: "x64"`.
- `update-tap` downloads the two macOS DMGs from the release, computes their `sha256`, and uses Python to update `version` + both `sha256` lines in the tap's `Casks/dblitz.rb`, unless a newer version is already present, then commits/pushes `Bump dblitz cask to v<version>` as `tstone-1`. It pushes to a *different* repo, so it uses the **`TAP_GITHUB_TOKEN`** secret (a fine-grained PAT with Contents:read/write on `tstone-1/homebrew-dblitz`) — the default `GITHUB_TOKEN` cannot. If that secret is missing/unauthorized the `update-tap` job fails (but the build/release still succeed); re-set it with `gh secret set TAP_GITHUB_TOKEN --repo tstone-1/dblitz < <file>` (there is no `--body-file` flag; feed the value on stdin. The interactive prompt does NOT work through a non-interactive shell — it silently stores an empty value).
- **The one-line description lives in five places, and nothing checks that they agree**: the GitHub repository's About (`gh repo edit --description`), the cask's `desc` (which `update-tap` leaves alone, so it is edited in the tap repo by hand, never while a release's `update-tap` runs), `package.json`, `src-tauri/Cargo.toml` and the README's first line; SECURITY.md's scope paragraph names the formats too. When CSV and JSON support shipped in 26.10.4, only the README was updated, and the cask still said "SQLite browser" from before Parquet.
- `Casks/dblitz.rb` carries **`auto_updates true`** (added with the in-app updater). Without it Homebrew and the updater fight: `brew upgrade` reinstalls over a self-updated app, and `brew` reports the cask as outdated forever. This must survive the `update-tap` job — that job only changes the `version`/`arm:`/`intel:` lines, so it does.
- The tap is a personal/untrusted tap: first use on a machine needs `brew trust --cask tstone-1/dblitz/dblitz`. Install/upgrade the local app with `brew install --cask dblitz` / `brew upgrade --cask dblitz`. To overwrite a pre-existing non-brew install, use `brew install --cask --force dblitz` (`--adopt` only works when the on-disk version already matches).

### macOS signing and notarization

**Since 26.7.6** the macOS build is signed with a Developer ID identity and notarized by Apple. Full setup, credential storage, and the traps hit while getting there are in [BUILD.md](../BUILD.md#macos-code-signing-and-notarization). What matters when editing CI:

- The signing identity is **team-wide, not per-app**: `Developer ID Application: Timo Stein (NVX72G8SJ8)`, the same certificate and the same App Store Connect `.p8` notarization key that `screenpick` uses. A Developer ID cert certifies a team, never an app, and Apple caps the account at 5 of them — so a second app reuses the first one's material rather than minting its own. Consequence: **rotating that certificate is a two-repo event.** Both repos' `APPLE_CERTIFICATE` / `APPLE_CERTIFICATE_PASSWORD` / `APPLE_SIGNING_IDENTITY` secrets have to be updated together, or the repo you forgot silently drops to unsigned-and-blocked on its next release.
- Six repo secrets, macOS legs only: `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_API_KEY`, `APPLE_API_ISSUER`, `APPLE_API_KEY_P8`.
- **The signing vars are exported via `$GITHUB_ENV`, never listed in the build step's `env:` block.** A fork has none of these secrets; `env:` would hand the Tauri CLI an *empty* `APPLE_SIGNING_IDENTITY`, which it reads as "sign with this identity" and fails on. The conditional export step leaves them genuinely unset, so the CLI falls back to the `"signingIdentity": "-"` in `tauri.conf.json` and a fork still builds.
- **A skipped notarization exits 0.** Missing or malformed credentials make the bundler log `skipping app notarization` and succeed, shipping a signed-but-unnotarized app that Gatekeeper rejects on any machine that has never seen it — looks green, is broken. `release.yml` therefore ends each macOS leg with a verification step gating on `Authority=Developer ID Application`, the `runtime` flag, `stapler validate`, and `source=Notarized Developer ID`. Do not weaken that gate.
- **The signing gates fail CLOSED in `tstone-1/dblitz`, and that is the whole point of the shape.** Until 26.8.1 the preparation step checked two of the six Apple values and warned-and-exited-0 otherwise, while the notarization and verification steps were conditioned on `env.APPLE_SIGNING_IDENTITY != ''` — so dropping any one secret skipped precisely the gates written to catch a dropped secret, and `publish` still ran. All six are now required when `GITHUB_REPOSITORY` is `tstone-1/dblitz`, the verification step's condition also fires on `github.repository == 'tstone-1/dblitz'` so it cannot skip in its own failure case, and forks keep the ad-hoc unsigned path. **A gate that cannot run in the case it exists for is not a gate.** Pinned by `releaseWorkflow.test.ts` ("requires every Apple secret, not just the certificate and the key", "refuses to continue in the canonical repo when one is missing", "still builds ad-hoc signed in a fork", "runs the artifact verification on every canonical macOS leg").
- **The bundler notarizes the `.app`, not the `.dmg`.** After a signed build the DMG carries a Developer ID signature but no ticket, and `spctl -a -t open` rejects it as `Unnotarized Developer ID`. Since the DMG is what users download, `release.yml` notarizes and staples it in a separate step and re-uploads it over the asset `tauri-action` published (`gh release upload --clobber`, which resolves the draft by tag). That step runs **per matrix leg**, so both the `aarch64` and `x64` DMGs get their own submission — a shared/universal path would silently staple only one arch.
- Ordering that must hold: staple happens in the `build` job, `update-tap` hashes the DMG after `publish`, so the cask's `sha256` is of the **stapled** bytes. Moving the staple later, or the hash earlier, produces a cask whose checksum never matches the published asset.
- Updates inherit the signature: the updater bundler tars the already-stapled `.app` without re-signing, and the staple ticket lives at `Contents/CodeResources` (an ordinary file, not an xattr), so it survives the tar.
- Windows is signed with a different certificate by a different mechanism: see *Windows code signing* below. A Developer ID does nothing for SmartScreen.
- The tap cask's `postflight` quarantine strip (added 2026-07-07 as the free workaround for the "damaged" error) was **removed** from `Casks/dblitz.rb` on 2026-07-25, once 26.7.6 proved a notarized app passes Gatekeeper with the quarantine flag intact. Do not reintroduce it: stripping the flag discards provenance, and needing it again would mean notarization has silently broken — which is the thing to investigate, not paper over.

### Windows code signing

**Wired up 2026-10-08; the release after 26.10.0 is the first signed one.** The certificate, the method, the setup commands and the fallback by hand are in [BUILD.md](../BUILD.md#windows-code-signing), and the measurements behind the method are in `tpdf`'s `BUILD.md`, where it was worked out. What matters when editing CI:

- **The certificate is the maintainer's, not the app's**: Certum Open Source Code Signing, subject `CN=Open Source Developer Timo Stein`, valid until 2027-10-07, shared with `tpdf` and `screenpick`. The key is in Certum's SimplySign service and cannot be exported; the workflow holds a login (`CERTUM_EMAIL`, `CERTUM_OTP_URI`), not a key. Never print either value, and never write the address or the `otpauth://` URL into a file here.
- **The login lives in the GitHub environment `signing`, not in the repository secrets**, and only the two Windows legs name that environment: `environment: ${{ matrix.signs-windows && 'signing' || '' }}`. The empty string is no environment, so the Linux and macOS legs cannot read the login at all. Do not simplify that to `environment: signing`; it would hand the login to all five legs.
- **`signs-windows` is a flag in the matrix, and every path is built in the step.** `github.workspace` is empty inside a matrix, so a path assembled there starts at the drive's root.
- **The sign command is an overlay (`src-tauri/tauri.signing.conf.json`), passed with `--config` on the Windows legs only.** In `tauri.conf.json` it would make every local Windows build ask for the login.
- **`scripts/sign-windows.cmd` finds its script through `DBLITZ_SIGN_SCRIPT`, never through `%~dp0`.** makensis starts it by quoted name through `PATH` from its own folder to sign the uninstaller; with `%~dp0` that call fails, makensis prints `UninstFinalize command returned 64` and goes on, and the release ships an unsigned uninstaller with everything else signed and the build green.
- **`scripts/sign-windows.ps1` signs into a separate folder and copies back with retries.** `ssign` replaces a file by rename, which fails with "Access is denied" while Tauri still has the executable open. It also keeps the log, because Tauri prints nothing of a sign command that failed.
- **One login at a time.** A one-time code is good for one login, and repeated failed logins can lock the account. Both Windows legs and `sign-rehearsal.yml` share the concurrency group `certum-signing` with `cancel-in-progress: false`; the other three legs get a group of their own so they are not held up. The ARM leg's signing client is compiled in every release: the rehearsal runs on x64 only, and the cache key carries `runner.arch`, so it never finds an ARM copy. The group ends at the repository: a `tpdf` or `screenpick` release signing at the same moment is invisible to it.
- **`ssign` is installed into its own folder under `RUNNER_TEMP`** (`cargo install --root`), not into `~/.cargo/bin`, which `Swatinem/rust-cache` saves and restores. The built client is kept in a cache of its own (`actions/cache`, key `ssign-<os>-<arch>-<SSIGN_REV>`, no `restore-keys`), so the commit decides which copy is used and the Rust cache, whose keys do not name it, never holds it. A tag can read only a cache saved on `main`, so the copy a release uses is the one `sign-rehearsal.yml` saved there; a release that finds none builds the client. `ssign --version` and the copy of `sign-windows.cmd` run on a hit too. `SSIGN_REV` is written once in each workflow, in the job's `env:` (a step's own `env:` is not visible to the cache step), and must be the same commit in both.
- **The session file is removed in an `if: always()` step**, and the signing log is printed in another. Both must stay `always()`: the failing run is the one that needs them.
- **The verification step is the gate, and it runs before `Upload portable exe`.** It reads the installer and `src-tauri/target/release/dblitz.exe` (the file that step uploads; Tauri restores the unsigned executable after packing, so the step `Sign the portable exe` signs it after the build and before the session is removed), then installs silently, reads the install folder from the registry key the installer writes, and checks every executable file there, found by their `MZ` bytes and not by a list of names. `uninstall.exe` exists only after an install, which is why the step installs.
- **No MSI.** `src-tauri/tauri.windows.conf.json` sets `bundle.targets` to `["nsis"]` for Windows; `tauri.conf.json` keeps `"all"` for the other platforms. `ssign` signs PE files only. `updaterJsonPreferNsis: true` stays as it is.
- **The build job's checkout has `persist-credentials: false`**, because that job now compiles a program from another repository. Every step that talks to GitHub gets its token through `env`.
- All of the above is held by `src/lib/windowsSigning.test.ts`, each assertion shown to fail on its own mutation when it was written. None of it can run on a development machine; the first real proof of the leg is a tag.

### Windows on ARM is built natively on `windows-11-arm`

**Windows on ARM is built natively on `windows-11-arm`, not cross-compiled.** Without `--target` the output stays in `target/release`, which every Windows step reads, and the verify step can run the installer it checks; it also asserts the PE machine field (`0xAA64`), because a runner of the wrong architecture would otherwise publish an x64 build under the arm64 name. tauri-action names the updater entry from the runner's architecture (`windows-aarch64`). The ARM portable exe is `dblitz-arm64.exe`; x64 keeps `dblitz.exe` because existing links point at it. `checks.yml`'s backend matrix has the same runner, so an ARM compile failure shows on push rather than on a tag. Read [BUILD.md](../BUILD.md#windows-code-signing) before touching the leg, and [*Windows code signing*](#windows-code-signing) above for what must not be simplified away.

### The Visual C++ runtime is linked into the Windows program

- **`.cargo/config.toml` in the repository root sets `+crt-static` for every MSVC target, and that is what lets dblitz start without the Visual C++ Redistributable.** Through 26.12.5 both published programs imported 96 functions from `MSVCP140.dll` and nothing else from the Redistributable. Tauri's build script already links `vcruntime140` statically (`STATIC_VCRUNTIME`), but it does not touch the C++ standard library, and `cc` compiles DuckDB with `-MD` unless the target feature is set. With it, `cc` passes `-MT`.
- **Not in `src-tauri/.cargo/config.toml`: that file is gitignored.** The setting was written there first and every local check passed, while CI would have built without it. Cargo joins the two files, and a machine keeps its own linker in the ignored one.
- **The Universal CRT stays dynamic in `tauri build`** (`api-ms-win-crt-*`): it is part of Windows 10 and 11.
- **A `RUSTFLAGS` environment variable replaces the setting, and so does running cargo from outside the repository.** Nothing fails to compile then. `scripts/check-windows-imports.mjs` reads the import tables and fails instead: on the debug program in `checks.yml`, on the portable and the installed program in `release.yml`. Starting the program on a hosted runner cannot show the fault, because the runner has the runtime.
- **Installing the Redistributable from the NSIS hook was rejected.** It needs administrator rights, which the per-user setup does not, it adds a download or a bigger setup, and it does nothing for the portable exe. The cost of linking it in: a security fix in the C++ runtime reaches users only with a new dblitz release.
- Changing the flag recompiles DuckDB and every other dependency once.
- **Windows Sandbox has no Visual C++ runtime, so it shows the fault, but only for signed programs.** On 2027-01-01 the published 26.12.5 stopped there with "MSVCP140.dll was not found", portable and installed. An unsigned local build is refused by the sandbox's Application Control policy, which looks like a program that opens no window. The fixed program can therefore be tried there only once a release has signed it.
- **`cargo test` replaces `target/debug/dblitz.exe` with a program that loads its page from the dev server**, and the native smoke test then times out. Run `npx tauri build --debug --no-bundle` directly before it, as `checks.yml` does. This looked like a fault of the flag until the program was rebuilt.

### The NSIS publisher must not change

**`tauri.conf.json` sets no `bundle.publisher`, so the installer's publisher is `tstone`, taken from the identifier `com.tstone.dblitz`. Leave it that way.** Tauri's NSIS template (checked against `@tauri-apps/cli` 2.12.6) keeps the install folder under `HKCU\Software\<publisher>\dblitz` (`MANUPRODUCTKEY`). An upgrade reads that key to restore the previous install folder and passes the folder to the old uninstaller as `_?=<folder>`. With a new publisher the key is empty: the in-app updater would run the old uninstaller with an empty `_?=`, a copy installed to a custom folder would get a second copy in `%LOCALAPPDATA%\dblitz`, and the old key would stay behind. tpdf has set `"publisher": "Timo Stein"` since its first release, which is why the two apps show different publishers in Installed apps. The winget manifest shows `Publisher: Timo Stein` and declares `tstone` under `AppsAndFeaturesEntries`, so winget still matches the installed copy ([BUILD.md](../BUILD.md#6-winget)). `src/lib/nsisPublisher.test.ts` pins the identifier, the product name and the absence of `bundle.publisher` in every `src-tauri/tauri.*` config file.
