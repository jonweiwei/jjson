# jon-json

`jon-json` is a Go CLI that converts JSON documents into JJSON files so you can read or update individual JSON fields without processing the whole document.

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

## Performance

The Rust benchmark uses the sample JSON file at `benchmark/inventory.json` with varying lengths of the `items` array and measures the time it takes to read the `currency` field.

| Inventory items | JSON lookup | JJSON lookup | JSON bytes read | JJSON bytes read |
| ---: | ---: | ---: | ---: | ---: |
| 100 | 56.8 µs | 32.3 µs | 8,789 | 107 |
| 10,000 | 2.16 ms | 48.1 µs | 891,466 | 107 |
| 100,000 | 16.7 ms | 32.1 µs | 9,013,967 | 107 |

JJSON read the field faster at all three sizes. At 100,000 items, it was about 520 times faster than reading and parsing the whole JSON file. Each packed file was 67 bytes larger than the JSON equivalent.

The times are medians from 20 trials per case on an Apple M4 with Rust 1.92.0. Both formats were measured with a warm file cache. See the [benchmark instructions](benchmark/README.md) to run it yourself.

## Future Optimizations
- Block compression
