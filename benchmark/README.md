# Lookup benchmark

The Rust benchmark repeats the 4 items in `inventory.json` with unique numeric
IDs. It writes JSON and JJSON files with 100, 10,000, and 100,000 items in a
temporary folder. Each lookup reads the `currency` field.

Run this command from the repository root.

```sh
cargo run --release --locked --manifest-path benchmark/Cargo.toml
```

The benchmark reports file size, bytes read, and median lookup time. It runs
20 trials per file size and format, with at least 100 ms per trial. The regular
JSON lookup uses `serde_json` to parse the full document. The JJSON lookup reads
the footer, directory, and requested value.

## Standalone report lookup

The Rust JSON reader uses an 8 KiB buffer and stops after it finds the field.
The byte count includes any bytes the buffer reads ahead. The JJSON reader
gets the footer, directory, and requested value. The benchmark checks that
both readers return the same value.

Each run uses a warm file cache and 20 trials per lookup and pack operation.
The reported ranges show the medians from 2 runs with Rust 1.92.0 on macOS arm64.
The pack time includes the JSON read, conversion, and write to the OS cache.

### Super Bowl LVIII report lookup

This report uses 207 nflverse play-by-play records from Super Bowl LVIII
(`2023_22_SF_KC`). It keeps the source columns and saves blank cells as
`null`. The `game` field comes first. The final `score` comes after the
play list.
[nflverse play-by-play data](https://github.com/nflverse/nflverse-data/releases/tag/pbp) ·
[Data license](https://creativecommons.org/licenses/by/4.0/)

Run this from the repository root.

```sh
report=$(mktemp)
gzip -dc benchmark/reports/super-bowl-lviii.json.gz > "$report"
cargo run --release --locked --manifest-path benchmark/Cargo.toml -- \
  --report "$report" game score
rm "$report"
```

| Field | JSON bytes read | JJSON bytes read | JSON median (µs) | JJSON median (µs) |
| --- | ---: | ---: | ---: | ---: |
| `game` | 8,192 | 180 | 9.4–9.5 | 12.6–12.9 |
| `score` | 2,102,023 | 111 | 5,339–8,429 | 13.2–20.1 |

The Rust pack operation took 1.65–1.87 ms and added 66 bytes to the file.

## PostgreSQL lookup

This benchmark reads `currency` from the same inventory in 3 tables.

- JJSON uses `jjson_get(payload, 'currency')`. Rust reads the JJSON directory.
  A small C wrapper gets the footer, directory, and value by byte range.
- JSONB stores the whole document in one row and uses `payload -> 'currency'`.
- Indexed rows store each top-level field as a JSONB value in its own row.
  The query looks up `currency` by the `(document_id, key)` primary key.

Run this command from the repository root with Rust, a C compiler, and
PostgreSQL 18 with server headers installed.

```sh
bash benchmark/postgres/run.sh
```

If `pg_config` is outside your `PATH`, set `PG_CONFIG` to its full path.
The script starts a temporary PostgreSQL server and removes it after the test.

The JJSON column uses `STORAGE EXTERNAL` so PostgreSQL can read byte ranges
from the uncompressed value. Both JSONB columns use the default storage settings.
[PostgreSQL storage](https://www.postgresql.org/docs/18/storage-toast.html)

Each case stores 1 inventory document. The script sets `enable_seqscan = off`
and checks that each query uses its primary-key index. It does 20 timed
lookups per case after an initial lookup. A shared hit means PostgreSQL found
the block in its cache. Table size includes each table's indexes and storage
for large values. [PostgreSQL query planning](https://www.postgresql.org/docs/18/runtime-config-query.html) ·
[PostgreSQL EXPLAIN](https://www.postgresql.org/docs/18/sql-explain.html)

These results come from 2 runs on an Apple M4 with PostgreSQL 18.1. The time
range shows the median from each run. The median number of blocks read from
outside the cache was 0 in every case.

| Items | Format | Table bytes | Median cached block accesses | Median time (µs) |
| ---: | --- | ---: | ---: | ---: |
| 100 | Indexed rows | 32,768 | 2 | 2–2.5 |
| 100 | JJSON | 81,920 | 8 | 4–5 |
| 100 | JSONB | 32,768 | 2 | 3 |
| 10,000 | Indexed rows | 114,688 | 2 | 2 |
| 10,000 | JJSON | 999,424 | 11 | 5–6.5 |
| 10,000 | JSONB | 114,688 | 9 | 57.5–78 |
| 100,000 | Indexed rows | 524,288 | 2 | 13–15.5 |
| 100,000 | JJSON | 9,428,992 | 12 | 24.5–25.5 |
| 100,000 | JSONB | 524,288 | 59 | 1,303–1,603.5 |
