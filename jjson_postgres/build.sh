#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 1 ]]; then
    printf 'Usage: bash jjson_postgres/build.sh <build-directory>\n' >&2
    exit 2
fi

source_dir=$(cd -- "$(dirname -- "$0")" && pwd)
build_dir=$1
target="$build_dir/target"
pg_config=${PG_CONFIG:-pg_config}
pg_headers=$("$pg_config" --includedir-server)
read -r -a pg_cppflags <<< "$("$pg_config" --cppflags)"

# PostgreSQL loads the C entry point and the Rust parser from one library.
case "$(uname -s)" in
    Darwin) link_flags=(-bundle -undefined dynamic_lookup) ;;
    Linux) link_flags=(-shared -fPIC) ;;
    *) printf 'This build supports macOS and Linux.\n' >&2; exit 1 ;;
esac

mkdir -p -- "$build_dir"
if ! cargo rustc --manifest-path "$source_dir/Cargo.toml" --target-dir "$target" --locked \
    --release --lib -- --print native-static-libs 2>"$build_dir/build.log"; then
    cat "$build_dir/build.log" >&2
    exit 1
fi
read -r -a rust_libs <<< "$(sed -n 's/^.*note: native-static-libs: //p' "$build_dir/build.log")"
"${CC:-cc}" "${link_flags[@]}" "${pg_cppflags[@]}" -O2 -I"$pg_headers" "$source_dir/lookup.c" \
    "$target/release/libjjson_postgres.a" "${rust_libs[@]}" -o "$build_dir/jjson_lookup.so"
