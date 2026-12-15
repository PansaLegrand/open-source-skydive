#!/bin/sh
# Compile outside the repository. Only the built-in synthetic batch is accepted.
set -eu
if [ "$#" -eq 1 ] && [ "$1" = "--ocr" ]; then
  set -- OCR.swift
elif [ "$#" -eq 0 ]; then
  set -- CertificateReader.swift Fixture.swift
else
  printf '%s\n' 'This fixture accepts no document paths.' >&2
  exit 2
fi
cd "$(dirname "$0")"
bin=$(mktemp "${TMPDIR:-/tmp}/skydive-b09.XXXXXXXX")
trap 'unlink "$bin"' EXIT
swiftc -swift-version 5 -parse-as-library "$@" -o "$bin"
"$bin"
