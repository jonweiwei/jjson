# jon-json

`jon-json` is a CLI that converts JSON documents into JJSON files so you can read or update individual JSON fields without processing the whole document.

## Motivation
Applications often read or update only a couple fields in a large JSON document. A field lookup can require scanning or decompressing a large portion of the document, and a small edit can require rewriting it. `jon-json` is a storage format that allows JSON operations to read or rewrite only the parts that it needs to.

## Goals
**1. Read one field without scanning the document.**
Regular JSON stores keys inline with their values, so a read might scan through unrelated bytes before reaching the actual target of the read.

`jon-json` uses a directory to jump to the block that holds the field.

**2. Update one field without rewriting unrelated blocks.**
If the updated value has a different length than the original, every byte after it in regular JSON has to be shifted.

`jon-json` appends the replacement block and updates its directory entry, so the other blocks stay in place.

## Implementation
TODO

- Explain how I changed the recovery info to be in the same file after benchmarking

More optimizations
- ...

## Performance

The Rust benchmark uses the sample JSON file at `benchmark/inventory.json` with varying lengths of the `items` array and measures the time it takes to read the `currency` field.

| Inventory items | JSON lookup | JJSON lookup | JSON bytes read | JJSON bytes read |
| ---: | ---: | ---: | ---: | ---: |
| 100 | 21.0 µs | 16.1 µs | 8,789 | 155 |
| 10,000 | 711 µs | 14.9 µs | 891,466 | 155 |
| 100,000 | 7.12 ms | 14.4 µs | 9,013,967 | 155 |

JJSON read the same 155 bytes at all three sizes. At 100,000 items, it was about 490 times faster than reading and parsing the whole JSON file. Each packed file was 12,355 bytes larger than the JSON equivalent, including the 12 KiB header.

The times are medians from 20 trials per case on an Apple M4 with Rust 1.92.0. Both formats were measured with a warm file cache. See the [benchmark instructions](benchmark/README.md) to run it yourself.

### Super Bowl report

The 2.1 MB [Super Bowl report](benchmark/reports/super-bowl-lviii.json.gz) has the final `score` after the play list. Streaming JSON reads the file in chunks from the start. The benchmark reader stops after it gets the requested value. It read the whole file to get the score and took 5.32 ms. It found `game` near the start in 10.8 µs.

| Format | Median `score` lookup | Bytes read | Median build time |
| --- | ---: | ---: | ---: |
| JSON with a separate index | 21.3 µs | 103 | 1.15 ms |
| JJSON | 13.8 µs | 159 | 1.30 ms |

The benchmark builds a temporary `report.index` so ordinary JSON can jump straight to a field too. The index records where each value starts and how many bytes to read. Each lookup opens the index and the JSON file. JJSON stores the index and values together.

The update benchmark changes `score` 20 times in each format. The JSON updater saves a full replacement file. JJSON `set` appends the new value and directory. Both times include starting the command and syncing the changes to disk.

| Operation | Median time | Bytes written per update | File growth after 20 updates |
| --- | ---: | ---: | ---: |
| JSON file rewrite | 14.8–16.1 ms | 2,102,023 | 0 bytes |
| JJSON `set` | 10.7–11.3 ms | 131 | 2,220 bytes |

The old JJSON layout took 21.4 ms in a separate run of the same test. New files use two syncs per update. `set` saves the append, then saves a record in the header that points to the new footer. The JJSON byte count includes that record. `vacuum` returned the file to its original size.

### PostgreSQL

The PostgreSQL 18.1 benchmark reads `currency` from an inventory with 100,000 items. All three queries use their primary-key indexes. The update test changes the same field 20 times. It times the SQL statements and uses prepacked JJSON replacements.

| Format | Median lookup | Median update | Median recovery log bytes per update | Table size before and after 20 updates |
| --- | ---: | ---: | ---: | ---: |
| JJSON | 6 µs | 34.62 ms | 9,873,050 | 9.44 → 196.76 MB |
| JSONB | 388 µs | 46.26 ms | 483,152 | 0.52 → 9.72 MB |
| Indexed field rows | 1 µs | 14.5 µs | 71 | 0.52 → 0.52 MB |

The benchmark stored JJSON uncompressed so PostgreSQL could read byte ranges. PostgreSQL rewrote the whole value on each update. The update test ran with background vacuum off to measure table growth before cleanup. `VACUUM FULL` brought the JJSON table back to 9.41 MB.

## Future Optimizations
- Block compression
