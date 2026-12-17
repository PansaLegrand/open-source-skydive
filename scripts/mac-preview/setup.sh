#!/bin/bash
# Called only by setup:preview:mac. Key and certificate go directly into
# the login Keychain over a pipe. No trust settings or TCC grants change.
set -euo pipefail
umask 077
cd "$(dirname "$0")"
login="$HOME/Library/Keychains/login.keychain-db"
test -f "$login" || { echo "No login Keychain found." >&2; exit 1; }
name='Open Source Skydive Local Preview'
if /usr/bin/security find-certificate -c "$name" "$login" >/dev/null 2>&1; then
  echo "The preview certificate exists but no matching private key was found. Check Keychain Access." >&2
  exit 1
fi
scratch=$(mktemp -d)
trap 'rm -r "$scratch"' EXIT
/usr/bin/xcrun swiftc -swift-version 5 -suppress-warnings import.swift -o "$scratch/import"
/usr/bin/openssl req -batch -newkey rsa:3072 -sha256 -nodes -x509 -days 3650 \
  -subj "/CN=$name" -addext 'basicConstraints=critical,CA:FALSE' \
  -addext 'keyUsage=critical,digitalSignature' -addext 'extendedKeyUsage=critical,codeSigning' \
  -keyout /dev/stdout 2>/dev/null | "$scratch/import" "$login"
