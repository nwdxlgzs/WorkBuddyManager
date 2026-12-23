#!/usr/bin/env bash
# Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
# SPDX-License-Identifier: AGPL-3.0-only
# See LICENSE for terms and warranty disclaimer.
# Build a glibc 2.28-compatible release. Use native 2.28 or supply a 2.28
# sysroot with Debian libc6, libc6-dev and libgcc1 extracted into it.
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
export LC_ALL=C
[[ $(uname -s) == Linux ]] || { echo 'Use a Linux build host.' >&2; exit 1; }
arch=${WBM_ARCH:-$(uname -m)}
case "$arch" in
  x86_64|aarch64) ;;
  *) echo 'Expected WBM_ARCH=x86_64 or aarch64.' >&2; exit 1 ;;
esac
triple=$arch-linux-gnu
if [[ $arch != "$(uname -m)" ]]; then
  export CARGO_BUILD_TARGET=$arch-unknown-linux-gnu
  key=CARGO_TARGET_${arch^^}_UNKNOWN_LINUX_GNU_LINKER
  export "$key=${!key:-$triple-gcc}"
  export "CC_${arch}_unknown_linux_gnu=$triple-gcc" "AR_${arch}_unknown_linux_gnu=$triple-ar"
fi
# Keep build paths out of panic messages, including those in dependencies.
flags=()
if [[ -n ${CARGO_ENCODED_RUSTFLAGS:-} ]]; then
  IFS=$'\x1f' read -r -a flags <<< "$CARGO_ENCODED_RUSTFLAGS"
elif [[ -n ${RUSTFLAGS:-} ]]; then
  read -r -a flags <<< "$RUSTFLAGS"
fi
map_path() {
  if [[ -n $1 ]]; then
    flags+=("--remap-path-prefix=$(realpath -m -- "$1")=/wbm/$2")
  fi
}
map_path "${HOME:-}" home
map_path "${RUSTUP_HOME:-}" rust
map_path "${CARGO_HOME:-}" cargo
map_path "$PWD" project
map_path "${CARGO_TARGET_DIR:-}" build
export CARGO_ENCODED_RUSTFLAGS
printf -v CARGO_ENCODED_RUSTFLAGS '%s\x1f' "${flags[@]}"
CARGO_ENCODED_RUSTFLAGS=${CARGO_ENCODED_RUSTFLAGS%$'\x1f'}
if [[ -n ${WBM_SYSROOT:-} ]]; then
  root=$(realpath -- "$WBM_SYSROOT")
  [[ -f $root/lib/$triple/libc-2.28.so && -f $root/usr/lib/$triple/libc_nonshared.a ]]
  out=$(realpath -m -- "${CARGO_TARGET_DIR:-target}")/wbm-glibc-2.28-$arch
  mkdir -p "$out"
  for lib in libdl.so.2 libm.so.6 libgcc_s.so.1 libpthread.so.0 libresolv.so.2 librt.so.1 libutil.so.1;do
    test -f "$root/lib/$triple/$lib"
    ln -sfn "$root/lib/$triple/$lib" "$out/${lib%.*}"
  done
  printf 'GROUP ( "%s/lib/%s/libc.so.6" "%s/usr/lib/%s/libc_nonshared.a" AS_NEEDED ( "%s/lib/%s/ld-2.28.so" ) )\n' \
    "$root" "$triple" "$root" "$triple" "$root" "$triple" > "$out/libc.so"
  export WBM_LINUX_LIB_DIR="$out"
fi
cargo build --locked --release "$@"
exe=${CARGO_TARGET_DIR:-target}/${CARGO_BUILD_TARGET:+$CARGO_BUILD_TARGET/}release/workbuddy-manager
versions=$(readelf --version-info "$exe" | grep -oE 'GLIBC_[0-9.]*' | sort -Vu)
highest=$(printf '%s\n' "$versions" | tail -1)
if [[ -z $highest || $(printf '%s\n' "$highest" GLIBC_2.28 | sort -V | tail -1) != GLIBC_2.28 ]]; then
  echo "Incompatible glibc requirement $highest. Build on glibc 2.28 or configure WBM_SYSROOT." >&2; exit 2
fi
printf 'Verified %s (%s)\n' "$exe" "$highest"