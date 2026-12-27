#!/bin/sh
# Installs memegit on a Mac with Apple silicon, from the latest GitHub release:
#
#   curl -fsSL https://raw.githubusercontent.com/BabbageSoftware/memegit/main/install.sh | sh
#
# It downloads the app (memegit_aarch64.app.tar.gz, the package the app's updater also
# uses) and SHA256SUMS, checks the package's SHA-256 against its line in SHA256SUMS,
# unpacks it, checks the app's signature and bundle identifier, and moves it into
# /Applications (or ~/Applications when /Applications is not writable). An older copy is
# replaced only once the new one has passed every check, and is put back if the move
# fails. It needs no administrator rights and never opens the app. After that, memegit
# updates itself.
#
# Two environment variables change where it reads and writes, for tests:
#   MEMEGIT_INSTALL_FROM  the address the two files are read from, instead of the latest
#                         release's; an https:// address, or file:///a/folder
#   MEMEGIT_INSTALL_DIR   the folder memegit.app goes into, instead of the Applications one
set -eu

release="https://github.com/BabbageSoftware/memegit/releases/latest/download"
from="${MEMEGIT_INSTALL_FROM:-$release}"
package="memegit_aarch64.app.tar.gz"
app="memegit.app"

# refuse <sentence>: says why nothing was installed, and stops.
refuse() {
  printf 'memegit was not installed: %s\n' "$1" >&2
  exit 1
}

# The release builds memegit for Apple silicon and macOS 13.3 or later only.
[ "$(uname -s)" = "Darwin" ] || refuse "this installer is for macOS. On Windows, see https://github.com/BabbageSoftware/memegit#install."
[ "$(uname -m)" = "arm64" ] || refuse "memegit is built for Macs with Apple silicon only; on an Intel Mac, build it from source."
macos="$(sw_vers -productVersion)"
major="${macos%%.*}"
case "$macos" in
  *.*) minor="${macos#*.}"; minor="${minor%%.*}" ;;
  *) minor=0 ;;
esac
if [ "$major" -lt 13 ] || { [ "$major" -eq 13 ] && [ "$minor" -lt 3 ]; }; then
  refuse "memegit needs macOS 13.3 or later, and this Mac has macOS $macos."
fi

# The download and the unpacked app live in a folder of their own, removed however the
# script ends; so does a half-moved copy in the target folder (staged, below).
work="$(mktemp -d)"
staged=""
cleanup() {
  rm -rf "$work"
  if [ -n "$staged" ]; then rm -rf "$staged"; fi
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

# fetch <name>: copies <name> from the source address into the work folder. Only https
# is allowed over the network.
fetch() {
  case "$from" in
    file://*) cp "${from#file://}/$1" "$work/$1" || refuse "cannot read $1 from $from." ;;
    *) curl -fsSL --proto '=https' --tlsv1.2 -o "$work/$1" "$from/$1" || refuse "cannot download $1 from $from." ;;
  esac
}

echo "Downloading memegit..."
fetch "$package"
fetch SHA256SUMS

# The package's sum must be on exactly one line of SHA256SUMS and match the file.
expected="$(awk -v name="$package" '$2 == name { print $1 }' "$work/SHA256SUMS")"
case "$expected" in
  "") refuse "SHA256SUMS has no line for $package." ;;
  *[!0-9a-f]*) refuse "SHA256SUMS has more than one line, or a malformed one, for $package." ;;
esac
actual="$(shasum -a 256 "$work/$package" | awk '{ print $1 }')"
[ "$actual" = "$expected" ] || refuse "the download's SHA-256 does not match SHA256SUMS; it may be damaged or altered."

mkdir "$work/unpacked"
tar -xzf "$work/$package" -C "$work/unpacked" || refuse "the download could not be unpacked."
new="$work/unpacked/$app"
[ -d "$new" ] || refuse "the download holds no $app."
# The app is signed ad hoc: the seal shows that no file of it changed after the build.
codesign --verify --deep --strict "$new" 2>/dev/null || refuse "the app's signature does not verify; it may be damaged or altered."
identifier="$(plutil -extract CFBundleIdentifier raw -o - "$new/Contents/Info.plist" 2>/dev/null || true)"
[ "$identifier" = "com.memegit.app" ] || refuse "the app's bundle identifier is not com.memegit.app."

if [ -n "${MEMEGIT_INSTALL_DIR:-}" ]; then
  target="$MEMEGIT_INSTALL_DIR"
elif [ -w /Applications ]; then
  target="/Applications"
else
  target="$HOME/Applications"
fi
mkdir -p "$target" || refuse "cannot create $target."

# A running copy would keep using the files being replaced.
if pgrep -x memegit >/dev/null 2>&1; then
  refuse "memegit is running. Quit it, then run this installer again."
fi

# The new copy is moved next to its place first (a copy, when the work folder is on
# another volume) and checked again there; only then is the old one moved aside, the new
# one moved in, and the old one removed. A failed move puts the old one back.
staged="$target/.memegit-new.$$"
rm -rf "$staged"
mv "$new" "$staged" || refuse "cannot write to $target."
codesign --verify --deep --strict "$staged" 2>/dev/null || refuse "the app's signature does not verify after the move to $target."
old=""
if [ -e "$target/$app" ]; then
  old="$target/.memegit-old.$$"
  mv "$target/$app" "$old" || refuse "cannot move the installed $app aside."
fi
if ! mv "$staged" "$target/$app"; then
  if [ -n "$old" ]; then mv "$old" "$target/$app"; fi
  refuse "cannot move the new $app into $target; the installed copy is unchanged."
fi
staged=""
if [ -n "$old" ]; then rm -rf "$old"; fi

echo "memegit is installed in $target/$app."
echo "Start it from Launchpad or Spotlight, or with: open \"$target/$app\""
