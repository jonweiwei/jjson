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
