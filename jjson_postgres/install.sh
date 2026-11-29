#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 1 ]]; then
    printf 'Usage: bash jjson_postgres/install.sh <build-directory>\n' >&2
    exit 2
fi

source_dir=$(cd -- "$(dirname -- "$0")" && pwd)
build_dir=$1
pg_config=${PG_CONFIG:-pg_config}
extension_dir="${DESTDIR:-}$("$pg_config" --sharedir)/extension"
library_dir="${DESTDIR:-}$("$pg_config" --pkglibdir)"
pg_headers=$("$pg_config" --includedir-server)
library_suffix=$(sed -n 's/^#define DLSUFFIX "\([^"]*\)"/\1/p' "$pg_headers/pg_config.h")
if [[ -z "$library_suffix" ]]; then
    printf 'Could not find the PostgreSQL library suffix.\n' >&2
    exit 1
fi

bash "$source_dir/build.sh" "$build_dir"
install -d "$extension_dir" "$library_dir"
install -m 644 "$source_dir/jjson.control" "$source_dir/jjson--0.1.0.sql" "$extension_dir/"
install -m 755 "$build_dir/jjson_lookup.so" "$library_dir/jjson_lookup$library_suffix"
