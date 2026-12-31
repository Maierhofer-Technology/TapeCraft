#!/usr/bin/env bash
# CI only. No reference code, patches or binaries enter the workspace.
set -euo pipefail
test "$GITHUB_ACTIONS" = true
build=$(mktemp -d "$RUNNER_TEMP/ltfs-build.XXXXXX")
prefix=$(mktemp -d "$RUNNER_TEMP/ltfs-tools.XXXXXX")
cd "$build"
# LinearTapeFileSystem/ltfs v2.4.9.1-10524
rev=ac2db528faad7109e03c6cee772f224fd99ea1f7
git init -q
git fetch -q --depth=1 https://github.com/LinearTapeFileSystem/ltfs.git "$rev"
git checkout -q --detach "$rev"
git submodule update --init --recursive --depth=1
# Keep upstream build transcripts private to this ephemeral runner.
trap 'exec >&3; grep -Ei "configure: error|: (fatal )?error:|not found|undefined reference|no rule to make" build.log | tail -15' ERR
exec 3>&1
{
  if test -f autogen.sh; then bash ./autogen.sh; else autoreconf -fi; fi
  ./configure --prefix="$prefix" --libdir="$prefix/lib"
  make -j2
  make install
} >build.log 2>&1
trap - ERR
echo "$prefix/bin" >>"$GITHUB_PATH"
echo "$prefix/sbin" >>"$GITHUB_PATH"
echo "LD_LIBRARY_PATH=$prefix/lib" >>"$GITHUB_ENV"
