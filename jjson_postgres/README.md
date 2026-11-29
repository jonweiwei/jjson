# JJSON for PostgreSQL

Build and install with Rust, a C compiler, and the server headers for your
PostgreSQL installation. Set `PG_CONFIG` if you need to select a specific
PostgreSQL installation.

```sh
bash jjson_postgres/install.sh jjson_postgres/target/install
```

The script copies the library and extension files to the directories from
`pg_config`. Create the extension in the database where you want to use it.

```sql
CREATE EXTENSION jjson;
```

`jjson_get(payload, key)` takes a JJSON `bytea` and a field name. It returns
JSONB, or SQL `NULL` for a missing key. Use `STORAGE EXTERNAL` on the
`bytea` column to keep large values uncompressed for byte-range reads.

Run the tests on a temporary PostgreSQL 18 server.

```sh
bash benchmark/postgres/run.sh --test
```
