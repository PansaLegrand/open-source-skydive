#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
swiftc -swift-version 5 scripts/b10/GuideGroup.swift -o "$dir/guide"
cargo run --locked -p skydive-computer-use --example guide-group -- "$dir/guide"
