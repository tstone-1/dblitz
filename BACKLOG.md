# Strategic recommendations

## Deep review, 2026-12-12

Ranked by expected benefit to users, then by implementation effort. Each item can ship independently.

All five are done; nothing from this review is open.

| Rank | Added value | Effort | Round | Recommendation and acceptance check |
| --- | --- | --- | --- | --- |
| 1 (done) | Very high | Medium | 1, 2 | Compare Browse, SQL and exported cells with known values for SQLite, Parquet, CSV and JSON. Include conflicting folder keys, mixed SQLite storage classes, quoted names, nulls and numeric-looking text. Fail when two views agree on the same wrong answer. |
| 2 (done) | High | Medium | 2 | Mount the Browse screen and drive filters, pins, visibility, presets and file switches together. Assert the displayed rows and the request sent to the backend after each change. This catches stale results that helper tests miss. |
| 3 (done) | High | Small | 1 | Remove one required command or signing check at a time in disposable workflow copies. Require the test for the affected job to fail even when another job still contains the command. This guards against false passes before publication. |
| 4 (done) | Medium | Medium | 1 | Separate Browse and SQL cancellation. Stop a long query while the other tab loads and verify it completes. Switching files must still retire both operations. The benefit is concentrated in concurrent use. |
| 5 (done) | Medium | Large | 2 | Exercise a real webview request in packaged builds, starting with the existing Linux smoke job. Open a synthetic file and verify a known cell. Extend to Windows and macOS where the platform-specific coverage justifies runner cost. |
