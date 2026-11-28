#!/usr/bin/env bash
set -euo pipefail

source_dir=$(cd -- "$(dirname -- "$0")" && pwd)
manifest="$source_dir/../Cargo.toml"
pg_config=${PG_CONFIG:-pg_config}
pg_bin=$("$pg_config" --bindir)
pg_headers=$("$pg_config" --includedir-server)
read -r -a pg_cppflags <<< "$("$pg_config" --cppflags)"
work_dir=$(mktemp -d /tmp/jjson-pg.XXXXXXXX)
port=55432

cleanup() {
    if [[ -f "$work_dir/data/postmaster.pid" ]]; then
        "$pg_bin/pg_ctl" -D "$work_dir/data" -m fast -w stop >/dev/null
    fi
    rm -rf -- "$work_dir"
}
trap cleanup EXIT

# PostgreSQL loads the C entry point and the Rust parser from one library.
case "$(uname -s)" in
    Darwin) link_flags=(-bundle -undefined dynamic_lookup) ;;
    Linux) link_flags=(-shared -fPIC) ;;
    *) printf 'This benchmark supports macOS and Linux.\n' >&2; exit 1 ;;
esac
target="$work_dir/target"
if ! cargo rustc --manifest-path "$manifest" --target-dir "$target" --locked \
    --release --features postgres --lib -- --print native-static-libs 2>"$work_dir/build.log"; then
    cat "$work_dir/build.log" >&2
    exit 1
fi
read -r -a rust_libs <<< "$(sed -n 's/^.*note: native-static-libs: //p' "$work_dir/build.log")"
"${CC:-cc}" "${link_flags[@]}" "${pg_cppflags[@]}" -O2 -I"$pg_headers" "$source_dir/lookup.c" \
    "$target/release/libjon_json_benchmark.a" "${rust_libs[@]}" -o "$work_dir/jjson_lookup.so"
cargo build --manifest-path "$manifest" --target-dir "$target" --locked --release --bin jon-json-benchmark

"$pg_bin/initdb" -D "$work_dir/data" --username=jjson_bench --auth=trust \
    --encoding=UTF8 --no-locale >/dev/null
if ! "$pg_bin/pg_ctl" -D "$work_dir/data" -l "$work_dir/server.log" -w \
    -o "-k $work_dir -p $port -c listen_addresses='' -c unix_socket_permissions=0700" start >/dev/null; then
    cat "$work_dir/server.log" >&2
    exit 1
fi

"$pg_config" --version
printf 'items\tformat\ttable_bytes\tmedian_shared_hits\tmedian_shared_reads\tmedian_ms\n'
mkdir "$work_dir/fixture"
for items in 100 10000 100000; do
    "$target/release/jon-json-benchmark" --write-inventory "$work_dir/fixture" "$items"
    "$pg_bin/psql" -X -Atq -w -F $'\t' -h "$work_dir" -p "$port" -U jjson_bench -d postgres \
        -v ON_ERROR_STOP=1 -v items="$items" -v fixture="$work_dir/fixture" \
        -v library="$work_dir/jjson_lookup.so" -f "$source_dir/lookup.sql"
done
