# Benchmarks

Run these commands from the repository root.

## Inventory files

The Rust benchmark uses `inventory.json` to make files with 100, 10,000, and
100,000 items. Each lookup reads `currency`. The JSON reader parses the whole
file. The JJSON reader fetches the footer, directory, and value.

```sh
cargo run --release --locked --manifest-path benchmark/Cargo.toml
```

It reports file size, bytes read, and median lookup time. Each case runs 20
trials of at least 100 ms.

## Super Bowl LVIII report

The report uses 207 play-by-play records from Super Bowl LVIII. It puts `game`
first and `score` after the play list. The records come from
[nflverse](https://github.com/nflverse/nflverse-data/releases/tag/pbp) under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

```sh
report=$(mktemp)
gzip -dc benchmark/reports/super-bowl-lviii.json.gz > "$report"
cargo run --release --locked --manifest-path benchmark/Cargo.toml -- \
  --report "$report" game score
cargo run --release --locked --manifest-path benchmark/Cargo.toml -- \
  --report-index "$report" game score
rm "$report"
```

The Rust JSON reader reads chunks from the start of the file. It stops after
it gets the requested value. The byte count includes any bytes it reads ahead
in its 8 KiB buffer. The benchmark checks that both formats return the same
value.

These are the medians from 20 trials per case with a warm file cache.
The tests ran on macOS arm64 with Rust 1.92.0.

| Field | JSON bytes read | JJSON bytes read | JSON median (µs) | JJSON median (µs) |
| --- | ---: | ---: | ---: | ---: |
| `game` | 8,192 | 180 | 9.69 | 12.43 |
| `score` | 2,102,023 | 111 | 5,199 | 12.03 |

Packing took 3.15 ms and added 66 bytes. That time includes reading the
JSON and writing the JJSON to the OS cache.

### JSON with a separate index

The benchmark builds a temporary `report.index` so ordinary JSON can jump
straight to a field too. The index stores each value's start and length in
bytes. Each lookup opens the index and the JSON file. JJSON stores the index
and values together.

| Field | Indexed JSON bytes read | JJSON bytes read | Indexed JSON median (µs) | JJSON median (µs) |
| --- | ---: | ---: | ---: | ---: |
| `game` | 172 | 180 | 21.18 | 12.67 |
| `score` | 103 | 111 | 20.95 | 12.64 |

The separate index took 1.19 ms to build and added 86 bytes. Packing
JJSON took 1.56 ms in the same run. Both times include reading the original file.

## File updates

The benchmark changes `score` 20 times in each format on copies of the Super
Bowl report. The replacement scores have the same byte length.

The Rust JSON updater parses the file to find `score`. It saves and syncs a
full replacement file, then renames it over the original. The Go CLI appends
the JJSON value and directory. Both times include starting the command and
syncing the file changes.

```sh
work_dir=$(mktemp -d)
(cd jjson_cli && go build -o "$work_dir/jjson" .)
gzip -dc benchmark/reports/super-bowl-lviii.json.gz > "$work_dir/report.json"
cargo run --release --locked --manifest-path benchmark/Cargo.toml -- \
  --file-updates "$work_dir/jjson" "$work_dir/report.json" score \
  '{"KC":26,"SF":22}' '{"KC":25,"SF":22}'
rm -rf -- "$work_dir"
```

The time ranges show the medians from 2 runs.

| Operation | Median time | Bytes written per update | Total bytes written | File growth after 20 updates |
| --- | ---: | ---: | ---: | ---: |
| JSON file rewrite | 18.0–18.3 ms | 2,102,023 | 42,040,460 | 0 bytes |
| JJSON `set` | 22.1–22.3 ms | 127 | 2,540 | 2,220 bytes |

Each JJSON update appended 111 bytes and wrote a 16-byte `.pending` file.
`vacuum` took 15.7 to 17.0 ms and returned the file to 2,102,089 bytes.

## File inserts

The benchmark adds `"reviewed": true` to a fresh copy of the Super Bowl report
on each trial. It syncs both starting files before timing. Both times include
command startup and disk syncs. The JSON updater saves a full replacement file
and renames it into place.

```sh
work_dir=$(mktemp -d)
(cd jjson_cli && go build -o "$work_dir/jjson" .)
gzip -dc benchmark/reports/super-bowl-lviii.json.gz > "$work_dir/report.json"
cargo run --release --locked --manifest-path benchmark/Cargo.toml -- \
  --file-inserts "$work_dir/jjson" "$work_dir/report.json" reviewed true
rm -rf -- "$work_dir"
```

The ranges show the medians from 2 runs of 20 trials each.

| Operation | Median insert | Bytes written per insert | File growth per insert |
| --- | ---: | ---: | ---: |
| JSON file rewrite | 15.1 to 16.3 ms | 2,102,039 | 16 bytes |
| JJSON `set` | 20.1 to 21.6 ms | 146 | 130 bytes |

Each JJSON insert appended 130 bytes and wrote a 16-byte `.pending` file.
After `vacuum`, the packed report was 36 bytes larger than before the insert.

## PostgreSQL lookup

The benchmark stores the same inventory in 3 tables and reads `currency` from each one.

- JJSON stores the document in a `bytea` column and uses `jjson_get`.
- JSONB stores the whole document in one row and uses `payload -> 'currency'`.
- Indexed rows store one JSONB value per field and use `(document_id, key)`
  as the primary key.

You need Rust, a C compiler, and PostgreSQL 18 with server headers.

```sh
bash benchmark/postgres/run.sh
```

The script starts a temporary server. If `pg_config` is outside your `PATH`,
set `PG_CONFIG` to its full path.

JJSON uses `STORAGE EXTERNAL` to keep the value uncompressed for byte-range
reads. JSONB uses its default storage settings. The script favors index scans
and checks that all 3 queries use their primary-key indexes.

These are the medians from 20 lookups per case on an Apple M4 with PostgreSQL
18.1. The data was in PostgreSQL's cache. Table size includes indexes and
storage for large values.

| Items | Format | Table bytes | Median cached block accesses | Median time (µs) |
| ---: | --- | ---: | ---: | ---: |
| 100 | Indexed rows | 32,768 | 2 | 1 |
| 100 | JJSON | 81,920 | 8 | 4 |
| 100 | JSONB | 32,768 | 2 | 2 |
| 10,000 | Indexed rows | 114,688 | 2 | 1 |
| 10,000 | JJSON | 999,424 | 11 | 4 |
| 10,000 | JSONB | 114,688 | 9 | 47 |
| 100,000 | Indexed rows | 524,288 | 2 | 2 |
| 100,000 | JJSON | 9,428,992 | 12 | 4 |
| 100,000 | JSONB | 524,288 | 59 | 402 |

## PostgreSQL updates

The benchmark switches `currency` between `USD` and `CAD` 20 times per format
in a 100,000-item inventory. It prepares both packed JJSON values before timing.
A SQL `UPDATE` replaces the whole JJSON `bytea` value. JSONB uses `jsonb_set`.
The indexed table updates only the `currency` row.

```sh
bash benchmark/postgres/run.sh --updates
```

Both write tests use `EXPLAIN (ANALYZE, WAL)` to count the bytes each statement
adds to PostgreSQL's recovery log. They commit each change after timing and
use `jjson_get` to check the results. The script turns off background vacuum
in the temporary server to measure table growth before cleanup.

These results come from one run on PostgreSQL 18.1. Table sizes include
indexes and storage for large values.

| Format | Median update (ms) | Median WAL bytes | Total WAL bytes | Before (bytes) | After 20 updates (bytes) | After `VACUUM FULL` (bytes) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| JJSON | 43.2250 | 9,859,540 | 197,231,622 | 9,428,992 | 196,485,120 | 9,404,416 |
| JSONB | 50.4165 | 483,152 | 9,668,323 | 524,288 | 9,723,904 | 499,712 |
| Indexed rows | 0.0170 | 71 | 1,420 | 524,288 | 524,288 | 499,712 |

## PostgreSQL inserts

The test adds `"reviewed": true` to 20 copies of the 100,000-item inventory.
It uses the CLI to prepare the compact JJSON replacement before timing.
PostgreSQL replaces the whole JJSON value, uses `jsonb_set` for JSONB, and
inserts a single row for indexed fields.

```sh
bash benchmark/postgres/run.sh --inserts
```

| Format | Median insert (ms) | Median WAL bytes |
| --- | ---: | ---: |
| JJSON | 35.6300 | 9,859,686 |
| JSONB | 46.8260 | 483,172 |
| Indexed rows | 0.0125 | 149 |
