#!/usr/bin/env bash
set -euo pipefail

mode=${1:-}
case "$mode" in
    ''|--test|--updates|--inserts) ;;
    *) printf 'Usage: bash benchmark/postgres/run.sh [--test|--updates|--inserts]\n' >&2; exit 2 ;;
esac

source_dir=$(cd -- "$(dirname -- "$0")" && pwd)
manifest="$source_dir/../Cargo.toml"
extension_dir="$source_dir/../../jjson_postgres"
pg_config=${PG_CONFIG:-pg_config}
pg_bin=$("$pg_config" --bindir)
work_dir=$(mktemp -d /tmp/jjson-pg.XXXXXXXX)
port=55432

cleanup() {
    if [[ -f "$work_dir/data/postmaster.pid" ]]; then
        "$pg_bin/pg_ctl" -D "$work_dir/data" -m fast -w stop >/dev/null
    fi
    rm -rf -- "$work_dir"
}
trap cleanup EXIT

stage="$work_dir/install"
DESTDIR="$stage" bash "$extension_dir/install.sh" "$work_dir"
extension_share="$stage$("$pg_config" --sharedir)"
extension_library="$stage$("$pg_config" --pkglibdir)"
target="$work_dir/target"
cargo build --manifest-path "$manifest" --target-dir "$target" --locked --release --bin jjson-benchmark

"$pg_bin/initdb" -D "$work_dir/data" --username=jjson_bench --auth=trust \
    --encoding=UTF8 --no-locale >/dev/null
printf "\nextension_control_path = '%s'\ndynamic_library_path = '%s'\n" \
    "$extension_share:"'$system' "$extension_library:"'$libdir' >>"$work_dir/data/postgresql.conf"
if [[ "$mode" == --updates || "$mode" == --inserts ]]; then
    printf 'autovacuum = off\n' >>"$work_dir/data/postgresql.conf"
fi
if ! "$pg_bin/pg_ctl" -D "$work_dir/data" -l "$work_dir/server.log" -w \
    -o "-k $work_dir -p $port -c listen_addresses='' -c unix_socket_permissions=0700" start >/dev/null; then
    cat "$work_dir/server.log" >&2
    exit 1
fi

psql=("$pg_bin/psql" -X -Atq -w -F $'\t' -h "$work_dir" -p "$port" -U jjson_bench -d postgres
    -v ON_ERROR_STOP=1)
fixture="$work_dir/fixture"
mkdir "$fixture"
"$target/release/jjson-benchmark" --write-inventory "$fixture" 100000
"${psql[@]}" -v fixture="$fixture" -f "$extension_dir/test.sql"
if [[ "$mode" == --test ]]; then
    printf 'JJSON extension tests passed.\n'
    exit 0
fi

"$pg_config" --version
if [[ "$mode" == --inserts ]]; then
    # Prepare the replacement with the CLI before timing the SQL statements.
    (cd "$source_dir/../../jjson_cli" && go build -o "$work_dir/jjson" .)
    cp "$fixture/inventory.jjson" "$fixture/with-field.jjson"
    "$work_dir/jjson" set "$fixture/with-field.jjson" reviewed true
    printf 'format\tinserts\tmedian_ms\tmedian_wal_bytes\n'
    "${psql[@]}" -v fixture="$fixture" -f "$source_dir/inserts.sql"
    exit 0
fi

if [[ "$mode" == --updates ]]; then
    mkdir "$fixture/alternate"
    "$target/release/jjson-benchmark" --write-inventory "$fixture/alternate" 100000 CAD
    printf 'format\tupdates\tmedian_ms\tmedian_wal_bytes\ttotal_wal_bytes\tbefore_bytes\tafter_updates_bytes\tafter_vacuum_full_bytes\n'
    "${psql[@]}" -v fixture="$fixture" -f "$source_dir/updates.sql"
    exit 0
fi

printf 'items\tformat\ttable_bytes\tmedian_shared_hits\tmedian_shared_reads\tmedian_ms\n'
for items in 100 10000 100000; do
    "$target/release/jjson-benchmark" --write-inventory "$fixture" "$items"
    "${psql[@]}" -v items="$items" -v fixture="$fixture" -f "$source_dir/lookup.sql"
done
