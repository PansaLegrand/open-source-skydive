#!/bin/sh
# Compile outside the repository. Only the built-in synthetic batch is accepted.
set -eu
if [ "$#" -ne 0 ]; then
  printf '%s\n' 'This fixture accepts no document paths.' >&2
  exit 2
fi
cd "$(dirname "$0")"
bin=$(mktemp "${TMPDIR:-/tmp}/skydive-b09.XXXXXXXX")
trap 'unlink "$bin"' EXIT
swiftc -swift-version 5 -parse-as-library CertificateReader.swift Fixture.swift -o "$bin"
"$bin"
