use super::util::StrErr;
use std::path::Path;

/// Prefix for workbooks written by Open in Excel.
const EXPORT_PREFIX: &str = "dblitz_export_";

/// Age past which a previously-exported workbook is eligible for the cleanup
/// sweep. Roughly a week - long enough that a file a user re-opens the next
/// working day is never yanked out from under them.
const EXPORT_RETENTION: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 60 * 60);

/// Only the default temporary destination is eligible for cleanup.
pub(crate) fn temporary_export_dir(cache_root: &Path) -> Result<std::path::PathBuf, String> {
    let dir = cache_root.join("dblitz").join("exports");
    std::fs::create_dir_all(&dir).str_err()?;
    sweep_stale_exports(&dir);
    Ok(dir)
}
fn sweep_stale_exports(dir: &Path) {
    let now = std::time::SystemTime::now();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let timestamp = name
            .strip_prefix(EXPORT_PREFIX)
            .and_then(|s| s.strip_suffix(".xlsx"));
        if !timestamp.is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())) {
            continue;
        }
        let stale = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > EXPORT_RETENTION);
        if stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Classify a SQLite declared column type as numeric-affinity or not, using
/// the SQLite type-affinity rules (https://www.sqlite.org/datatype3.html section 3.1).
///
/// An empty type is text here, deliberately: it means nothing is known about
/// the column, and writing text such as `00123` as the number 123 loses data,
/// while writing a number as text only loses formatting. The SQL tab does not
/// send an empty type for a computed column whose values were all numbers; it
/// derives `INTEGER` or `REAL` from the values (`db::sql::ResultColumnTypes`).
pub(super) fn is_numeric_affinity(declared: &str) -> bool {
    let t = declared.to_ascii_uppercase();
    if t.contains("INT") {
        return true;
    }
    if t.contains("CHAR") || t.contains("CLOB") || t.contains("TEXT") {
        return false;
    }
    if t.contains("BLOB") || t.is_empty() || t.trim() == "ANY" {
        return false;
    }
    true
}

pub(crate) fn export_types(mut types: Vec<String>, duckdb: bool) -> Vec<String> {
    if duckdb {
        for t in &mut types {
            if !is_duckdb_numeric(t) {
                *t = "TEXT".into();
            }
        }
    }
    types
}

/// Convert DuckDB logical types into the exporter's numeric/text convention.
pub(crate) fn is_duckdb_numeric(t: &str) -> bool {
    (t.starts_with("DECIMAL(") && t.ends_with(')'))
        || matches!(
            t,
            "TINYINT"
                | "SMALLINT"
                | "INTEGER"
                | "BIGINT"
                | "HUGEINT"
                | "UTINYINT"
                | "USMALLINT"
                | "UINTEGER"
                | "UBIGINT"
                | "UHUGEINT"
                | "BIGNUM"
                | "FLOAT"
                | "DOUBLE"
        )
}

/// Every integer through this magnitude is exactly representable as f64.
/// Export larger integers as text to preserve all digits.
const F64_EXACT_INT: i64 = 1i64 << 53;

/// How a cell value should be written to the worksheet.
#[derive(Debug, PartialEq)]
enum CellValue {
    Number(f64),
    Text,
}

/// Decide whether a cell is written as a number or as text. Numeric-affinity
/// columns try i64 first (emitting values beyond ±2^53 as text to preserve
/// precision), then f64; everything else stays text.
fn classify_cell(numeric: bool, val: &str) -> CellValue {
    if !numeric {
        return CellValue::Text;
    }
    if let Ok(n) = val.parse::<i64>() {
        // `i64::MIN.abs()` overflows - there is no positive i64 representation
        // of 2^63, so `.abs()` panics in debug builds and wraps back to
        // i64::MIN in release. `unsigned_abs()` returns a u64 and sidesteps
        // the overflow entirely.
        if n.unsigned_abs() <= F64_EXACT_INT as u64 {
            CellValue::Number(n as f64)
        } else {
            CellValue::Text
        }
    } else if let Ok(n) = val.parse::<f64>() {
        // A plain integer reaching this branch exceeded i64. DuckDB's UBIGINT
        // and HUGEINT values must retain every digit. Only a decimal or
        // exponent spelling can be a floating-point value here.
        if n.is_finite() && val.contains(['.', 'e', 'E']) && fits_excel_number(n) {
            CellValue::Number(n)
        } else {
            CellValue::Text
        }
    } else {
        CellValue::Text
    }
}

/// The longest number Excel reads in a cell, in characters, the sign included.
const EXCEL_MAX_NUMBER_CHARS: usize = 254;

/// Whether the workbook can hold `n` as a number. `rust_xlsxwriter` writes
/// every number without an exponent, so `1e300` takes 301 characters, and Excel
/// refuses the whole file over one that is too long. The writer reports
/// nothing. Fixed upstream after 0.107.0 (jmcnamara/rust_xlsxwriter#253):
/// `the_writer_still_spells_out_long_numbers` fails with the release that has
/// the fix, and this check goes then.
fn fits_excel_number(n: f64) -> bool {
    n.to_string().len() <= EXCEL_MAX_NUMBER_CHARS
}

/// Excel retains 15 significant decimal digits. DuckDB renders DECIMAL in
/// fixed-point notation, including the trailing zeros from its declared scale.
fn fits_excel_decimal(value: &str) -> bool {
    let digits: String = value.chars().filter(char::is_ascii_digit).collect();
    digits.trim_matches('0').len() <= 15
}

fn dedupe_headers(headers: &[String]) -> Vec<String> {
    use std::collections::HashSet;

    let mut used: HashSet<String> = HashSet::with_capacity(headers.len());
    headers
        .iter()
        .enumerate()
        .map(|(index, header)| {
            let header = if header.is_empty() {
                format!("Column{}", index + 1)
            } else {
                header.clone()
            };
            if used.insert(header.to_lowercase()) {
                return header;
            }
            // Keep bumping the suffix until it lands on a name nothing else
            // has claimed - a straight `_{count}` collided when a later
            // duplicate's generated name matched a header that was already
            // present verbatim (e.g. `["a", "a", "a_2"]` naively produced
            // `["a", "a_2", "a_2"]`, a fresh collision).
            let mut n = 2;
            loop {
                let candidate = format!("{header}_{n}");
                if used.insert(candidate.to_lowercase()) {
                    return candidate;
                }
                n += 1;
            }
        })
        .collect()
}

/// Excel's limit on the text of one cell, in UTF-16 units: an emoji or any
/// other character outside the Basic Multilingual Plane counts twice.
/// `rust_xlsxwriter` refuses a longer string, and that one refusal used to
/// fail the whole export: no workbook was written because of a single long
/// cell.
const EXCEL_MAX_CELL_UNITS: usize = 32_767;

/// `value` cut to [`EXCEL_MAX_CELL_UNITS`] UTF-16 units, or `None` when it
/// fits. Counted as `rust_xlsxwriter` counts since 0.102 (before, it counted
/// characters), and cut on a character boundary.
fn truncate_for_excel(value: &str) -> Option<&str> {
    let mut units = 0;
    for (end, c) in value.char_indices() {
        units += c.len_utf16();
        if units > EXCEL_MAX_CELL_UNITS {
            return Some(&value[..end]);
        }
    }
    None
}

/// A written workbook. Serialized as the `export_to_xlsx` command's answer;
/// `XlsxExport` in `src/lib/ipc.ts` mirrors the field names.
#[derive(Debug, serde::Serialize)]
pub struct XlsxExport {
    pub path: String,
    /// Cells whose text was cut to Excel's per-cell limit.
    pub truncated_cells: usize,
}

pub fn export_to_xlsx(
    headers: &[String],
    rows: &[Vec<String>],
    column_types: &[String],
    dest_dir: &Path,
) -> Result<XlsxExport, String> {
    use rust_xlsxwriter::*;

    if headers.is_empty() {
        return Err("No data to export".to_string());
    }

    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();

    let numeric: Vec<bool> = (0..headers.len())
        .map(|i| column_types.get(i).is_none_or(|t| is_numeric_affinity(t)))
        .collect();
    if rows.iter().any(|row| row.len() > headers.len()) {
        return Err("Export row has more cells than headers".to_string());
    }

    let exact_decimal: Vec<bool> = (0..headers.len())
        .map(|i| {
            column_types
                .get(i)
                .is_some_and(|t| t.to_ascii_uppercase().starts_with("DECIMAL"))
        })
        .collect();
    let table_headers = dedupe_headers(headers);

    let mut truncated_cells = 0usize;
    for (ri, row) in rows.iter().enumerate() {
        for (ci, val) in row.iter().enumerate() {
            match classify_cell(
                numeric[ci] && (!exact_decimal[ci] || fits_excel_decimal(val)),
                val,
            ) {
                CellValue::Number(n) => {
                    ws.write_number((ri + 1) as u32, ci as u16, n).str_err()?;
                }
                CellValue::Text => {
                    let text = match truncate_for_excel(val) {
                        Some(cut) => {
                            truncated_cells += 1;
                            cut
                        }
                        None => val,
                    };
                    ws.write_string((ri + 1) as u32, ci as u16, text)
                        .str_err()?;
                }
            }
        }
    }

    let last_row = rows.len() as u32;
    let last_col = (headers.len() - 1) as u16;
    let columns: Vec<TableColumn> = table_headers
        .iter()
        .map(|h| TableColumn::new().set_header(h))
        .collect();
    let table = Table::new()
        .set_style(TableStyle::Medium2)
        .set_columns(&columns);
    ws.add_table(0, 0, last_row, last_col, &table).str_err()?;
    ws.autofit();

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    // Reserve the destination across threads and application instances. Keep
    // the timestamp-only format understood by temporary-export cleanup.
    let mut stamp = ts;
    let (path, file) = loop {
        let path = dest_dir.join(format!("{EXPORT_PREFIX}{stamp}.xlsx"));
        match std::fs::File::create_new(&path) {
            Ok(file) => break (path, file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => stamp += 1,
            Err(e) => return Err(e.to_string()),
        }
    };
    if let Err(error) = wb.save_to_writer(file) {
        let _ = std::fs::remove_file(&path);
        return Err(error.to_string());
    }
    let path_str = path.to_string_lossy().into_owned();

    Ok(XlsxExport {
        path: path_str,
        truncated_cells,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_exports_keep_separate_files() {
        use std::collections::HashSet;
        use std::sync::Barrier;
        let root = tempfile::tempdir().unwrap();
        for dir in [
            root.path().to_owned(),
            temporary_export_dir(root.path()).unwrap(),
        ] {
            let barrier = Barrier::new(12);
            std::thread::scope(|scope| {
                let writers: Vec<_> = (0..12)
                    .map(|i| {
                        let (dir, barrier) = (&dir, &barrier);
                        scope.spawn(move || {
                            barrier.wait();
                            export_to_xlsx(
                                &["id".into()],
                                &[vec![i.to_string()]],
                                &["INTEGER".into()],
                                dir,
                            )
                            .unwrap()
                            .path
                        })
                    })
                    .collect();
                let paths: HashSet<_> = writers.into_iter().map(|t| t.join().unwrap()).collect();
                assert_eq!(paths.len(), 12);
                assert!(paths
                    .iter()
                    .all(|p| std::fs::metadata(p).unwrap().len() > 0));
            });
        }
    }

    #[test]
    fn numeric_affinity_classifies_declared_types() {
        for t in ["INTEGER", "BIGINT", "REAL", "NUMERIC", "DOUBLE", "int"] {
            assert!(is_numeric_affinity(t), "{t} should be numeric");
        }
        for t in ["VARCHAR(20)", "TEXT", "CLOB", "CHARACTER", "BLOB", ""] {
            assert!(!is_numeric_affinity(t), "{t} should not be numeric");
        }
    }

    #[test]
    fn non_numeric_columns_always_stay_text() {
        assert_eq!(classify_cell(false, "123"), CellValue::Text);
        assert_eq!(classify_cell(false, "1.5"), CellValue::Text);
    }

    #[test]
    fn numeric_columns_emit_integers_and_floats_as_numbers() {
        assert_eq!(classify_cell(true, "42"), CellValue::Number(42.0));
        assert_eq!(classify_cell(true, "-7"), CellValue::Number(-7.0));
        assert_eq!(classify_cell(true, "1.5"), CellValue::Number(1.5));
    }

    #[test]
    fn numeric_columns_keep_non_numeric_text_as_text() {
        assert_eq!(classify_cell(true, ""), CellValue::Text);
        assert_eq!(classify_cell(true, "N/A"), CellValue::Text);
    }

    #[test]
    fn non_finite_floats_stay_text() {
        assert_eq!(classify_cell(true, "inf"), CellValue::Text);
        assert_eq!(classify_cell(true, "-inf"), CellValue::Text);
        assert_eq!(classify_cell(true, "nan"), CellValue::Text);
    }

    #[test]
    fn bigints_beyond_f64_exact_range_stay_text() {
        for n in [
            u64::MAX.to_string(),
            i128::MIN.to_string(),
            i128::MAX.to_string(),
        ] {
            assert_eq!(classify_cell(true, &n), CellValue::Text);
        }
        // 2^53 is exactly representable; 2^53 + 1 is not.
        assert_eq!(
            classify_cell(true, "9007199254740992"),
            CellValue::Number(9007199254740992.0)
        );
        assert_eq!(classify_cell(true, "9007199254740993"), CellValue::Text);
        assert_eq!(classify_cell(true, "-9007199254740993"), CellValue::Text);
    }

    #[test]
    fn i64_min_does_not_overflow_and_stays_text() {
        // i64::MIN.abs() has no positive i64 representation and would panic
        // (debug) or wrap (release) via the old `.abs()` check. It's also far
        // beyond F64_EXACT_INT, so the correct classification is Text.
        assert_eq!(classify_cell(true, "-9223372036854775808"), CellValue::Text);
    }

    #[test]
    fn duckdb_integer_cells_keep_exact_values_in_the_exported_worksheet() {
        use std::io::Read;
        use std::sync::atomic::AtomicU64;

        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("one.csv");
        std::fs::write(&source, "id\n1\n").unwrap();
        let session = crate::pq::ParquetSession::open(source.to_str().unwrap()).unwrap();
        let result = session.execute_sql(
            "SELECT id, '-9223372036854775808'::BIGINT AS lo, \
             '9223372036854775807'::BIGINT AS hi, \
             '18446744073709551615'::UBIGINT AS u, \
             '-170141183460469231731687303715884105728'::HUGEINT AS h, 9007199254740993.25::DECIMAL(18,2) AS exact_price, 1.25::DECIMAL(8,2) AS price FROM data",
            &AtomicU64::new(0),
        );
        assert_eq!(result.error, None);
        let rows: Vec<Vec<String>> = result
            .rows
            .into_iter()
            .map(|row| row.into_iter().map(Option::unwrap).collect())
            .collect();
        let export =
            export_to_xlsx(&result.columns, &rows, &result.column_types, dir.path()).unwrap();
        let mut archive = zip::ZipArchive::new(std::fs::File::open(export.path).unwrap()).unwrap();
        let mut sheet = String::new();
        archive
            .by_name("xl/worksheets/sheet1.xml")
            .unwrap()
            .read_to_string(&mut sheet)
            .unwrap();
        let mut strings = String::new();
        archive
            .by_name("xl/sharedStrings.xml")
            .unwrap()
            .read_to_string(&mut strings)
            .unwrap();

        assert!(
            sheet.contains(r#"<c r="A2"><v>1</v></c>"#),
            "ordinary integer should be numeric"
        );
        assert!(sheet.contains(r#"<c r="G2"><v>1.25</v></c>"#));
        for (reference, expected) in [
            ("B2", i64::MIN.to_string()),
            ("C2", i64::MAX.to_string()),
            ("D2", u64::MAX.to_string()),
            ("E2", i128::MIN.to_string()),
            ("F2", "9007199254740993.25".to_string()),
        ] {
            let prefix = format!(r#"<c r="{reference}" t="s"><v>"#);
            let (_, remainder) = sheet
                .split_once(&prefix)
                .expect("expected a shared-string cell");
            let (index, _) = remainder.split_once("</v>").unwrap();
            let item = strings
                .split("<si>")
                .skip(1)
                .nth(index.parse().unwrap())
                .unwrap();
            assert!(
                item.starts_with(&format!("<t>{expected}</t></si>")),
                "{reference} lost digits"
            );
        }
    }

    #[test]
    fn export_rejects_empty_data() {
        let err = export_to_xlsx(&[], &[], &[], &std::env::temp_dir()).unwrap_err();
        assert_eq!(err, "No data to export");
    }

    #[test]
    fn export_rejects_row_wider_than_headers() {
        let headers = vec!["id".to_string()];
        let rows = vec![vec!["a".to_string(), "b".to_string()]];
        let err = export_to_xlsx(&headers, &rows, &[], &std::env::temp_dir()).unwrap_err();
        assert!(err.contains("more cells than headers"), "got: {err}");
    }

    #[test]
    fn empty_header_uses_its_positional_name_before_deduplication() {
        let headers = vec![String::new(), "Column1".to_owned()];
        assert_eq!(dedupe_headers(&headers), ["Column1", "Column1_2"]);
        let dir = tempfile::tempdir().unwrap();
        export_to_xlsx(&headers, &[vec!["1".into(), "2".into()]], &[], dir.path()).unwrap();
    }

    #[test]
    fn export_allows_duplicate_headers() {
        let dir = tempfile::TempDir::new().unwrap();
        let headers = vec!["a".to_string(), "a".to_string()];
        let rows = vec![vec!["1".to_string(), "2".to_string()]];
        let path = export_to_xlsx(
            &headers,
            &rows,
            &["INTEGER".to_string(), "INTEGER".to_string()],
            dir.path(),
        )
        .unwrap()
        .path;

        assert!(std::path::Path::new(&path).exists());
        // The file lands in the requested destination directory, not temp.
        assert_eq!(std::path::Path::new(&path).parent(), Some(dir.path()));
    }

    /// Run `sql` in the SQL tab against a small synthetic database and return
    /// how the export would write each cell of its rows, column type and value
    /// exactly as the frontend passes them through.
    fn exported_cells(sql: &str) -> Vec<Vec<CellValue>> {
        let path = crate::db::util::unique_temp_path("dblitz_export_types", ".sqlite");
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT);
                 INSERT INTO users (name) VALUES ('alice'), ('bob'), ('alice');",
            )
            .unwrap();
        }
        let state = crate::db::DbState::new();
        crate::db::open_database(&state, path.to_str().unwrap()).unwrap();
        let result = crate::db::execute_sql(&state, sql);
        crate::db::close_database(&state);
        let _ = std::fs::remove_file(&path);
        assert!(result.error.is_none(), "{sql}: {:?}", result.error);
        result
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .zip(&result.column_types)
                    .map(|(value, t)| {
                        classify_cell(is_numeric_affinity(t), value.as_deref().unwrap_or(""))
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn mixed_result_and_duckdb_labels_preserve_text() {
        let cells = exported_cells("SELECT id FROM users WHERE id=1 UNION ALL SELECT '00123'");
        assert_eq!(cells, vec![vec![CellValue::Text], vec![CellValue::Text]]);
        for (t, val) in [
            ("ENUM('00123','00456')", "00123"),
            ("BIT", "00101"),
            ("INTEGER[]", "00123"),
        ] {
            assert_eq!(classify_cell(is_duckdb_numeric(t), val), CellValue::Text);
        }
        assert_eq!(
            classify_cell(is_duckdb_numeric("INTEGER"), "123"),
            CellValue::Number(123.0)
        );
    }

    #[test]
    fn computed_integer_column_exports_as_number() {
        // `COUNT(*)` has no declared type. It used to reach the export as "",
        // which is text, so the counts landed in Excel as text cells that SUM
        // ignores - while CHANGELOG and three comments said the opposite.
        let cells = exported_cells(
            "SELECT name, COUNT(*) AS n, AVG(id) AS mean FROM users GROUP BY name ORDER BY name",
        );
        assert_eq!(
            cells,
            vec![
                vec![
                    CellValue::Text,
                    CellValue::Number(2.0),
                    CellValue::Number(2.0)
                ],
                vec![
                    CellValue::Text,
                    CellValue::Number(1.0),
                    CellValue::Number(2.0)
                ],
            ]
        );
    }

    #[test]
    fn computed_text_column_that_looks_numeric_stays_text() {
        // The reason an empty type is not simply treated as numeric: `00123`
        // written as the number 123 loses the leading zeros. A column mixing
        // numbers and text stays text as a whole, as does a column with only
        // NULLs, where nothing is known.
        let cells = exported_cells(
            "SELECT '00123' AS code, CASE WHEN id = 1 THEN 'x' ELSE id END AS mixed, \
             NULL AS blank FROM users ORDER BY id",
        );
        for row in &cells {
            assert_eq!(
                row,
                &vec![CellValue::Text, CellValue::Text, CellValue::Text]
            );
        }
        assert_eq!(cells.len(), 3);
    }

    #[test]
    fn a_cell_over_excels_limit_is_cut_and_counted_instead_of_failing_the_export() {
        let dir = tempfile::TempDir::new().unwrap();
        let headers = vec!["long".to_string(), "short".to_string()];
        // Multi-byte characters, so a cut by bytes instead of characters would
        // either panic off a char boundary or keep the wrong length.
        let long = "\u{e4}".repeat(EXCEL_MAX_CELL_UNITS + 10);
        let exact = "x".repeat(EXCEL_MAX_CELL_UNITS);
        // Fewer characters than the limit, but two UTF-16 units each: Excel
        // and rust_xlsxwriter count those, so a cut by characters keeps it
        // whole and the export fails.
        let emoji = "\u{1F600}".repeat(EXCEL_MAX_CELL_UNITS / 2 + 10);
        let rows = vec![
            vec![long.clone(), "a".to_string()],
            vec![exact.clone(), "b".to_string()],
            vec![emoji.clone(), "c".to_string()],
        ];
        let export = export_to_xlsx(&headers, &rows, &[], dir.path()).unwrap();
        assert!(std::path::Path::new(&export.path).exists());
        assert_eq!(
            export.truncated_cells, 2,
            "a cell at exactly the limit fits"
        );
        assert_eq!(
            truncate_for_excel(&long).map(|s| s.chars().count()),
            Some(EXCEL_MAX_CELL_UNITS)
        );
        assert_eq!(truncate_for_excel(&exact), None);
        // An emoji that would cross the limit is left out whole.
        assert_eq!(
            truncate_for_excel(&emoji).map(|s| s.encode_utf16().count()),
            Some(EXCEL_MAX_CELL_UNITS - 1)
        );
    }

    #[test]
    fn case_insensitive_header_suffixes_avoid_existing_names() {
        let headers = ["code", "Code_2", "Code"].map(str::to_owned);
        assert_eq!(dedupe_headers(&headers), ["code", "Code_2", "Code_3"]);
        assert!(!is_numeric_affinity("ANY"));
    }

    #[test]
    fn dedupe_headers_suffixes_repeats() {
        let headers = vec![
            "a".to_string(),
            "a".to_string(),
            "b".to_string(),
            "a".to_string(),
        ];

        assert_eq!(dedupe_headers(&headers), vec!["a", "a_2", "b", "a_3"]);
    }

    #[test]
    fn dedupe_headers_bumps_past_pre_existing_suffixed_name() {
        // "a_2" is a real header on its own here, not a generated one - the
        // naive `_{count}` scheme collided with it and produced
        // ["a", "a_2", "a_2"], a fresh duplicate. The fix must keep bumping
        // until it finds a name nothing else has claimed.
        let headers = vec!["a".to_string(), "a".to_string(), "a_2".to_string()];

        let deduped = dedupe_headers(&headers);

        assert_eq!(deduped, vec!["a", "a_2", "a_2_2"]);
        let unique: std::collections::HashSet<_> = deduped.iter().collect();
        assert_eq!(
            unique.len(),
            deduped.len(),
            "deduped headers must all be unique"
        );
    }

    #[test]
    fn cleanup_is_confined_to_generated_names_in_the_temporary_export_folder() {
        let temp = tempfile::tempdir().unwrap();
        let managed = temporary_export_dir(temp.path()).unwrap();
        let custom = tempfile::tempdir().unwrap();
        let generated = "dblitz_export_123.xlsx";
        let renamed = "dblitz_export_reviewed.xlsx";
        let old =
            std::time::SystemTime::now() - EXPORT_RETENTION - std::time::Duration::from_secs(60);
        for dir in [managed.as_path(), custom.path()] {
            for name in [generated, renamed, "dblitz_export_333.txt", "report.xlsx"] {
                std::fs::File::create(dir.join(name))
                    .unwrap()
                    .set_modified(old)
                    .unwrap();
            }
        }
        std::fs::File::create(managed.join("dblitz_export_456.xlsx")).unwrap();
        let store = crate::config::ConfigStore::new(temp.path().join("config"));
        store
            .set_export_dir(Some(custom.path().to_str().unwrap().into()))
            .unwrap();
        let dest = store.resolve_export_dir().unwrap();
        assert_eq!(dest, custom.path());
        export_to_xlsx(&["v".into()], &[vec!["1".into()]], &[], &dest).unwrap();
        temporary_export_dir(temp.path()).unwrap();
        assert!(!managed.join(generated).exists());
        assert!(managed.join("dblitz_export_456.xlsx").exists());
        assert!(custom.path().join(generated).exists());
        for name in [renamed, "dblitz_export_333.txt", "report.xlsx"] {
            assert!(managed.join(name).exists());
            assert!(custom.path().join(name).exists());
        }
    }
}

#[cfg(test)]
mod fidelity {
    use super::*;
    use crate::{db, pq};
    use std::io::Read;

    // Check coordinates and cell types in the saved workbook, independently of
    // both engines. In particular, "007" must survive as a string.
    fn check_workbook(path: &str) {
        let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
        let mut xml = |name| {
            let mut s = String::new();
            zip.by_name(name).unwrap().read_to_string(&mut s).unwrap();
            s
        };
        let sheet = xml("xl/worksheets/sheet1.xml");
        let strings = xml("xl/sharedStrings.xml");
        for (addr, value) in [("A2", 2023), ("A3", 2024)] {
            assert!(
                sheet.contains(&format!(r#"<c r="{addr}"><v>{value}</v></c>"#)),
                "{sheet}"
            );
        }
        assert!(!sheet.contains(r#"<c r="C2""#));
        for (addr, value) in [
            ("A1", "year"),
            ("B1", "item code"),
            ("C1", "note"),
            ("B2", "007"),
            ("B3", "7"),
            ("C3", "present"),
        ] {
            let prefix = format!(r#"<c r="{addr}" t="s"><v>"#);
            let (_, rest) = sheet
                .split_once(&prefix)
                .unwrap_or_else(|| panic!("{addr}: {sheet}"));
            let index: usize = rest.split_once("</v>").unwrap().0.parse().unwrap();
            let item = strings.split("<si>").skip(1).nth(index).unwrap();
            assert!(
                item.starts_with(&format!("<t>{value}</t></si>")),
                "{addr}: {item}"
            );
        }
    }

    #[test]
    fn known_cells_survive_browse_sql_and_both_exports() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("year=2099");
        std::fs::create_dir(&dir).unwrap();
        let sqlite = dir.join("sample.sqlite");
        rusqlite::Connection::open(&sqlite)
            .unwrap()
            .execute_batch(
                "CREATE TABLE data(year INTEGER, [item code] ANY, note TEXT) STRICT;
             INSERT INTO data VALUES(2023,'007',NULL),(2024,7,'present');",
            )
            .unwrap();
        std::fs::write(
            dir.join("sample.csv"),
            "year,item code,note\n2023,007,\n2024,7,present\n",
        )
        .unwrap();
        std::fs::write(dir.join("sample.json"),r#"[{"year":2023,"item code":"007","note":null},{"year":2024,"item code":"7","note":"present"}]"#).unwrap();
        duckdb::Connection::open_in_memory().unwrap().execute_batch(&format!(
            r#"COPY (SELECT * FROM (VALUES (2023,'007',NULL),(2024,'7','present')) AS t(year,"item code",note)) TO {} (FORMAT parquet)"#,
            pq::sql_literal(dir.join("sample.parquet").to_str().unwrap()))).unwrap();
        for ext in ["sqlite", "csv", "json", "parquet"] {
            let file = dir.join(format!("sample.{ext}"));
            let path = file.to_str().unwrap();
            let state = db::DbState::new();
            let req = db::QueryRequest {
                table: "data".into(),
                offset: 0,
                limit: 10,
                filters: vec![],
                global_filter: String::new(),
                sort_column: Some("year".into()),
                sort_asc: true,
            };
            let sql = r#"SELECT year,"item code",note FROM data ORDER BY year"#;
            let duck = ext != "sqlite";
            let (page, cols, result) = if duck {
                db::open_parquet(&state, path).unwrap();
                let session = state.parquet_session().unwrap();
                (
                    pq::query_table(&session, &req, state.generation()).unwrap(),
                    session.get_columns("data").unwrap(),
                    session.execute_sql(sql, state.generation()),
                )
            } else {
                db::open_database(&state, path).unwrap();
                (
                    db::query_table(&state, &req).unwrap(),
                    db::get_columns(&state, "data").unwrap(),
                    db::execute_sql(&state, sql),
                )
            };
            assert_eq!(result.error, None, "{ext}");
            let browse_types = cols.into_iter().map(|c| c.col_type).collect();
            for (headers, rows, types) in [
                (page.columns, page.rows, browse_types),
                (result.columns, result.rows, result.column_types),
            ] {
                assert_eq!(headers, ["year", "item code", "note"], "{ext}");
                assert_eq!(
                    rows,
                    vec![
                        vec![Some("2023".to_owned()), Some("007".into()), None],
                        vec![
                            Some("2024".into()),
                            Some("7".into()),
                            Some("present".into())
                        ]
                    ],
                    "{ext}"
                );
                let values: Vec<Vec<_>> = rows
                    .into_iter()
                    .map(|r| r.into_iter().map(Option::unwrap_or_default).collect())
                    .collect();
                let book =
                    export_to_xlsx(&headers, &values, &export_types(types, duck), temp.path())
                        .unwrap();
                check_workbook(&book.path);
            }
        }
    }

    /// Excel refuses a whole workbook over one number of more than 254
    /// characters, and the writer reports nothing. Both engines, through SQL and
    /// the real export, read back from the saved file.
    #[test]
    fn a_number_too_long_for_excel_is_text_and_its_neighbours_stay_numbers() {
        let sql = "SELECT 1e300 AS a, -1e300 AS b, 1e-300 AS c, -1e-300 AS d, 1e254 AS e, \
                   1e-253 AS f, 1e253 AS g, 1e-252 AS h, 42.5 AS i";
        let expected = [
            (1e300, false),
            (-1e300, false),
            (1e-300, false),
            (-1e-300, false),
            (1e254, false),
            (1e-253, false),
            (1e253, true),
            (1e-252, true),
            (42.5, true),
        ];
        let temp = tempfile::tempdir().unwrap();
        let sqlite = temp.path().join("sample.sqlite");
        rusqlite::Connection::open(&sqlite)
            .unwrap()
            .execute_batch("CREATE TABLE t(x)")
            .unwrap();
        let state = db::DbState::new();
        db::open_database(&state, sqlite.to_str().unwrap()).unwrap();
        let from_sqlite = db::execute_sql(&state, sql);
        db::close_database(&state);
        let csv = temp.path().join("one.csv");
        std::fs::write(&csv, "id\n1\n").unwrap();
        let from_duckdb = pq::ParquetSession::open(csv.to_str().unwrap())
            .unwrap()
            .execute_sql(sql, &std::sync::atomic::AtomicU64::new(0));

        for (engine, result) in [("SQLite", from_sqlite), ("DuckDB", from_duckdb)] {
            assert_eq!(result.error, None, "{engine}");
            let rows: Vec<Vec<String>> = result
                .rows
                .into_iter()
                .map(|r| r.into_iter().map(Option::unwrap).collect())
                .collect();
            let types = export_types(result.column_types, engine == "DuckDB");
            let book = export_to_xlsx(&result.columns, &rows, &types, temp.path()).unwrap();
            let mut zip = zip::ZipArchive::new(std::fs::File::open(&book.path).unwrap()).unwrap();
            let mut xml = |name| {
                let mut s = String::new();
                zip.by_name(name).unwrap().read_to_string(&mut s).unwrap();
                s
            };
            let sheet = xml("xl/worksheets/sheet1.xml");
            let strings = xml("xl/sharedStrings.xml");
            for (column, (value, is_number)) in ('A'..).zip(expected) {
                let at = format!("{engine} {column}2 ({value:e})");
                let (_, cell) = sheet
                    .split_once(&format!(r#"<c r="{column}2""#))
                    .unwrap_or_else(|| panic!("{at}: no cell"));
                let (attributes, rest) = cell.split_once("><v>").unwrap();
                let stored = rest.split_once("</v>").unwrap().0;
                assert_eq!(attributes.is_empty(), is_number, "{at}: {attributes}");
                let text = if is_number {
                    assert!(stored.len() <= 254, "{at}: {} characters", stored.len());
                    stored
                } else {
                    let item = strings
                        .split("<si><t>")
                        .nth(stored.parse::<usize>().unwrap() + 1);
                    item.unwrap().split_once("</t>").unwrap().0
                };
                assert_eq!(text.parse::<f64>().unwrap(), value, "{at}");
            }
        }
    }

    /// Not a wish: this pins the defect `fits_excel_number` works around. When it
    /// fails after an update of the writer, remove that function and expect all
    /// nine values above as numbers.
    #[test]
    fn the_writer_still_spells_out_long_numbers() {
        let mut book = rust_xlsxwriter::Workbook::new();
        book.add_worksheet().write_number(0, 0, 1e300).unwrap();
        let bytes = std::io::Cursor::new(book.save_to_buffer().unwrap());
        let mut sheet = String::new();
        zip::ZipArchive::new(bytes)
            .unwrap()
            .by_name("xl/worksheets/sheet1.xml")
            .unwrap()
            .read_to_string(&mut sheet)
            .unwrap();
        assert!(sheet.contains(&format!("<v>1{}</v>", "0".repeat(300))));
    }
}
