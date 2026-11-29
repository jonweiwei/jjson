# jjson

JJSON is a file format that stores JSON data with a built-in directory of field locations. The `jjson` command-line tool converts regular JSON to JJSON files and lets you read or write fields without a full document scan or rewrite.

## Motivation
Applications often read or update only a couple fields in a large JSON document. A field lookup can require scanning or decompressing a large portion of the document, and a small edit can require rewriting the entire document. JJSON is a storage format that allows JSON operations to read or rewrite only the parts that it needs to.

## Goals
**1. Read one field without scanning the document.**
Regular JSON stores keys inline with their values, so a read might scan through unrelated bytes before reaching the actual target of the read.

JJSON uses a directory to find and read a field's value directly.

**2. Update one field without rewriting unrelated blocks.**
In regular JSON, if the updated value has a different length than the original, every byte after it in the document has to be shifted.

JJSON adds the new value to the end of the file and records its location in the directory.

## Implementation

### CLI

The Go CLI has 4 commands:

1. `pack` converts JSON to JJSON
   - It reads a JSON object and keeps each top-level field's value as it appears in the input.
   - Then it writes the value of each top-level field one after another and records where it starts and how many bytes it takes up in the JJSON file.
   - It writes the directory mapping each key to the start and length in bytes of its value in the file, then adds an 8-byte footer at the end of the file that points to where the directory starts.
2. `get` reads a field
   - It reads the footer at the end of the last complete version to find the directory. If a `.pending` file exists for the JJSON file, `get` uses the file size recorded there to find the footer.
   - It looks up the field by name from the directory. Then it reads the bytes for that value and prints them as JSON.
3. `set` adds or updates a field
   - It checks that the new value is valid JSON.
   - It saves the current file size in a `.pending` file so `get` can find the previous footer if a crash interrupts the update.
   - It writes the new value to the end of the JJSON file, followed by a new directory and footer. The directory adds an entry for a new field or updates the entry for an existing field.
   - It saves the changes to the JJSON file, then deletes the `.pending` file.
   - Old directories and overwritten values take up space until `vacuum` removes them.
4. `vacuum` reclaims space from overwritten values
   - It uses the current directory to copy the latest value for each field to a temporary file.
   - It writes a new directory with the new locations, and the footer. Then it saves the temporary file to disk and renames it to replace the original.

### PostgreSQL extension

- `jjson_get(payload, key)` reads a field from JJSON stored as raw bytes in a `bytea` column. It returns the field as JSONB. A missing key returns SQL `NULL`.
- C reads the 8-byte footer and uses it to find the directory. Rust looks up the key and gives C the value's start and length. C fetches those bytes and passes them to PostgreSQL to parse.

## Performance

The Rust benchmark uses the sample JSON file at `benchmark/inventory.json` with varying lengths of the `items` array and measures the time it takes to read the `currency` field.

| Inventory items | JSON lookup | JJSON lookup | JSON bytes read | JJSON bytes read |
| ---: | ---: | ---: | ---: | ---: |
| 100 | 18.2 µs | 12.5 µs | 8,789 | 107 |
| 10,000 | 655 µs | 12.1 µs | 891,466 | 107 |
| 100,000 | 6.63 ms | 12.6 µs | 9,013,967 | 107 |

JJSON read the same 107 bytes at all three sizes. At 100,000 items, it was about 520 times faster than reading and parsing the whole JSON file. Each JJSON file was 67 bytes larger than the JSON equivalent.

The times are medians from 20 trials per case on an Apple M4 with Rust 1.92.0. Both formats were measured with a warm file cache.

### Super Bowl report test

The lookup test uses a 2.1 MB report from Super Bowl LVIII. The regular JSON reader starts at the beginning and stops once it has the requested field. [Super Bowl report](benchmark/reports/super-bowl-lviii.json.gz)

- The final `score` comes after the list of plays. Regular JSON took 5.20 ms to read the whole report and find it. JJSON read 111 bytes in 12.03 µs.
- The `game` field is near the start. Regular JSON read 8,192 bytes in 9.69 µs. JJSON read 180 bytes in 12.43 µs.

A second test gives regular JSON its own 86-byte index called `report.index`. The index tells the reader where each value starts and how many bytes to read. Each lookup opens both the index and the JSON file.

| Format | Median `score` lookup | Bytes read | Median build time |
| --- | ---: | ---: | ---: |
| JSON with a separate index | 20.9 µs | 103 | 1.19 ms |
| JJSON | 12.6 µs | 111 | 1.56 ms |

The update benchmark changes `score` 20 times in each format. The JSON updater saves a full replacement file. JJSON `set` appends the new value and directory. Both times include starting the command and syncing the changes to disk.

| Operation | Median time | Bytes written per update | File growth after 20 updates |
| --- | ---: | ---: | ---: |
| JSON file rewrite | 18.0–18.3 ms | 2,102,023 | 0 bytes |
| JJSON `set` | 22.1–22.3 ms | 127 | 2,220 bytes |

The JJSON byte count includes the 16-byte `.pending` file that `set` writes for each update.

The insert test adds `"reviewed": true` to a fresh copy of the report on each trial. The JSON updater saves a full replacement file.

| Operation | Median insert | Bytes written per insert | File growth per insert |
| --- | ---: | ---: | ---: |
| JSON file rewrite | 15.1 to 16.3 ms | 2,102,039 | 16 bytes |
| JJSON `set` | 20.1 to 21.6 ms | 146 | 130 bytes |

### PostgreSQL

The benchmark stores the same 100,000-item inventory three ways on PostgreSQL 18.1.

- **JJSON** stores the whole document as uncompressed bytes. The extension reads just the parts it needs for a lookup.
- **JSONB** stores the whole document in a single JSONB value.
- **Indexed field rows** store one row per field. An index on the document ID and field name lets PostgreSQL find a field's row directly.

The test looks up `currency` by document ID with the data in PostgreSQL's cache.

| Storage | Median `currency` lookup |
| --- | ---: |
| JJSON | 4 µs |
| JSONB | 402 µs |
| Indexed field rows | 2 µs |

JJSON lookups took 4 µs at 100, 10,000, and 100,000 items. At 100,000 items, the median lookup accessed cached pages 12 times for JJSON, 59 for JSONB, and 2 for indexed field rows.

## Future Optimizations

- Compress each value separately to save space.
- Reduce the number of disk syncs `set` needs for crash recovery (the `.pending` file is a bottleneck right now because of disk sync time).
- Add `jjson_set` to the PostgreSQL extension so you can add or update a field directly from SQL.
