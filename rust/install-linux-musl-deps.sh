#!/bin/sh
set -eu

if [ "$#" -ne 1 ]; then
    echo "Usage: $0 <resolved-source-manifest>" >&2
    exit 1
fi
case "$(cat /etc/alpine-release 2>/dev/null || true):$(id -u)" in
    3.24.*:0) ;;
    *) echo 'Install static host dependencies as root in a disposable Alpine 3.24 container.' >&2; exit 1 ;;
esac
musl_source_manifest=$1
script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
set --
for package in $(awk -F '\t' 'NF == 5 && $1 !~ /^#/ && $2 !~ /^xorg-/ { print $2 }' \
    "$script_dir/linux-musl-static-sources.tsv" | sort -u); do
    set -- "$@" "$package"
done
# apk authenticates packages; allow security updates, including base-image dependencies.
apk add --no-cache --upgrade "$@" \
    build-base clang21 cmake gn meson samurai \
    binutils ca-certificates curl git icu-libs pkgconf python3 xorgproto
python3 "$script_dir/resolve-linux-musl-sources.py" \
    "$script_dir/linux-musl-static-sources.tsv" "$musl_source_manifest"

RUSTOLONIA_MUSL_SOURCE_CACHE=${RUSTOLONIA_MUSL_SOURCE_CACHE:-"$(dirname "$musl_source_manifest")/sources"}
export RUSTOLONIA_MUSL_SOURCE_CACHE
. "$script_dir/linux-musl-static-source.sh"
# Check every distfile before spending time building Skia or publishing NativeAOT.
awk -F '\t' 'NF == 5 && $1 !~ /^#/ { print $4, $5 }' "$musl_source_manifest" |
    while read -r source checksum; do
        fetch_musl_source "$source" "$checksum" >/dev/null
    done
