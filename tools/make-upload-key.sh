#!/bin/sh
# Creates Waiya's Google Play upload key, once, and points the release build at it.
#
#   sh tools/make-upload-key.sh
#
# The key goes to ~/Documents/_Secrets/android-signing/waiya/waiya-upload.jks (the master copy; nothing in the
# repository). android/key.properties (gitignored) names it, and Project Vault keeps that file paired with
# _Secrets/android-signing/waiya/keystore.properties. The password is asked for here and only written to those two
# files; it is never passed on a command line.
#
# With Play App Signing, Google keeps the key that signs what users install, and this is only the upload key: if it is
# ever lost, Play support can register a new one. Keep a copy off this machine anyway.
set -eu

repo=$(cd "$(dirname "$0")/.." && pwd)
dir="$HOME/Documents/_Secrets/android-signing/waiya"
jks="$dir/waiya-upload.jks"
props="$repo/android/key.properties"

if [ -e "$jks" ]; then echo "$jks already exists; not replacing it." >&2; exit 1; fi
if [ -e "$props" ]; then echo "$props already exists; not replacing it." >&2; exit 1; fi

ask() {
  printf '%s' "$1" >&2
  stty -echo 2>/dev/null || true
  IFS= read -r answer || true
  stty echo 2>/dev/null || true
  printf '\n' >&2
  printf '%s' "$answer"
}
pw=$(ask 'Password for the new upload key (6 characters or more): ')
again=$(ask 'The same password again: ')
if [ "$pw" != "$again" ]; then echo 'The two passwords differ; nothing was created.' >&2; exit 1; fi
if [ ${#pw} -lt 6 ]; then echo 'keytool needs 6 characters or more; nothing was created.' >&2; exit 1; fi
case $pw in *\\*) echo 'Leave out backslashes: key.properties would read them as escapes. Nothing was created.' >&2; exit 1;; esac

mkdir -p "$dir"
WAIYA_UPLOAD_PW=$pw keytool -genkeypair -keystore "$jks" -storetype PKCS12 -alias upload \
  -keyalg RSA -keysize 4096 -validity 10000 -dname 'CN=Silifton, O=Silifton, C=BD' \
  -storepass:env WAIYA_UPLOAD_PW -keypass:env WAIYA_UPLOAD_PW

umask 077
{
  echo "storeFile=$jks"
  echo "storePassword=$pw"
  echo 'keyAlias=upload'
  echo "keyPassword=$pw"
} > "$props"

# Pair key.properties with its master in _Secrets. vault may not be on a plain sh's PATH; look in its usual place too.
vault=$(command -v vault || true)
[ -n "$vault" ] || [ ! -x "$HOME/.local/bin/vault" ] || vault="$HOME/.local/bin/vault"
if [ -n "$vault" ]; then
  "$vault" adopt "$props" --to android-signing/waiya/keystore.properties
else
  echo "Project Vault (vault) was not found. The key is made; to back up key.properties, run:" >&2
  echo "  vault adopt $props --to android-signing/waiya/keystore.properties" >&2
fi

echo
echo "Created $jks"
echo "and $props (paired with _Secrets/android-signing/waiya/keystore.properties)."
WAIYA_UPLOAD_PW=$pw keytool -list -keystore "$jks" -storepass:env WAIYA_UPLOAD_PW 2>/dev/null | grep -i 'SHA-256' || true
