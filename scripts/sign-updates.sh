#!/bin/sh
# Sign the exact tag, platform filename and SHA-256 accepted by the desktop.
set -eu
umask 077
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
printf '%s\n' "${MICO_UPDATE_PRIVATE_KEY:?missing Ed25519 signing key}" > "$tmp/key"
unset MICO_UPDATE_PRIVATE_KEY
openssl pkey -in "$tmp/key" -pubout -outform DER -out "$tmp/public"
public=$(od -An -tx1 -v "$tmp/public" | tr -d ' \n')
# Ed25519 SubjectPublicKeyInfo header followed by the 32 raw key bytes.
test "$public" = "302a300506032b6570032100${MICO_UPDATE_PUBLIC_KEY:?missing public key}" || {
    echo 'Release signing key does not match the pinned public key' >&2
    exit 1
}
for file do
    hash=$(sha256sum "$file" | cut -d' ' -f1)
    printf 'mico-update-v1\n%s\n%s\n%s\n' "${RELEASE_TAG:?missing tag}" "${file##*/}" "$hash" > "$tmp/message"
    openssl pkeyutl -sign -rawin -inkey "$tmp/key" -in "$tmp/message" -out "$file.sig"
done
