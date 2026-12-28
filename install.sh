#!/bin/sh
# Installs GitPerseus on a Mac with Apple silicon, from the latest GitHub release:
#
#   curl -fsSL https://raw.githubusercontent.com/BabbageSoftware/perseus/main/install.sh | sh
#
# It downloads the app (GitPerseus_aarch64.app.tar.gz, the package the app's updater also
# uses) and SHA256SUMS, unpacks it, and moves it into /Applications (or ~/Applications when
# /Applications is not writable). It needs no administrator rights and never opens the app.
# After that, GitPerseus updates itself.
#
# What its checks prove: the package's SHA-256 must match its line in the release's
# SHA256SUMS, and the app's ad-hoc code seal must be intact, with the bundle identifier
# com.gitperseus.app. Together they catch a damaged or altered download; they do not prove
# who made the release, since SHA256SUMS comes from the same release. What ties a file to
# this repository's release workflow is `gh attestation verify <file> -R BabbageSoftware/perseus`.
#
# An older copy is replaced only once the new one has passed every check, and is put back
# if the replacement does not finish (a failed move, Ctrl-C). Everything is inside main(),
# called on the last line, so a download cut short runs nothing.
#
# Two environment variables change where it reads and writes, for tests:
#   PERSEUS_INSTALL_FROM  the address the two files are read from, instead of the latest
#                         release's; an https:// address, or file:///a/folder
#   PERSEUS_INSTALL_DIR   the folder GitPerseus.app goes into, instead of the Applications one
set -eu

release="https://github.com/BabbageSoftware/perseus/releases/latest/download"
package="GitPerseus_aarch64.app.tar.gz"
app="GitPerseus.app"

# Set by main as it goes; read by cleanup, whenever the script ends.
work=""
target=""
staged=""
aside=""

# refuse <sentence>: says why nothing was installed, and stops.
refuse() {
  printf 'GitPerseus was not installed: %s\n' "$1" >&2
  exit 1
}

# cleanup: runs however the script ends. While the installed copy is moved aside and
# nothing is in its place, it moves it back; then it removes the download and any staged
# copy. It keeps the script's exit status.
cleanup() {
  status=$?
  if [ -n "$aside" ] && [ -e "$aside/$app" ] && [ ! -e "$target/$app" ] && [ ! -L "$target/$app" ]; then
    if mv "$aside/$app" "$target/$app"; then
      printf 'GitPerseus: the installed copy was put back in %s.\n' "$target" >&2
    else
      printf 'GitPerseus: the installed copy could not be put back; it is in %s.\n' "$aside" >&2
    fi
  fi
  if [ -n "$aside" ]; then rmdir "$aside" 2>/dev/null || true; fi
  if [ -n "$staged" ]; then rm -rf "$staged"; fi
  if [ -n "$work" ]; then rm -rf "$work"; fi
  exit "$status"
}

# fetch <name>: copies <name> from the source address into the work folder. Only https
# is allowed over the network.
fetch() {
  case "$from" in
    file://*) cp "${from#file://}/$1" "$work/$1" || refuse "cannot read $1 from $from." ;;
    *) curl -fsSL --proto '=https' --tlsv1.2 -o "$work/$1" "$from/$1" || refuse "cannot download $1 from $from." ;;
  esac
}

main() {
  from="${PERSEUS_INSTALL_FROM:-$release}"

  # The release builds GitPerseus for Apple silicon and macOS 13.3 or later only.
  [ "$(uname -s)" = "Darwin" ] || refuse "this installer is for macOS. On Windows, see https://github.com/BabbageSoftware/perseus#install."
  [ "$(uname -m)" = "arm64" ] || refuse "GitPerseus is built for Macs with Apple silicon only; on an Intel Mac, build it from source."
  macos="$(sw_vers -productVersion)"
  major="${macos%%.*}"
  case "$macos" in
    *.*) minor="${macos#*.}"; minor="${minor%%.*}" ;;
    *) minor=0 ;;
  esac
  case "$major:$minor" in
    :* | *: | *[!0-9:]*) refuse "cannot read this Mac's macOS version ($macos)." ;;
  esac
  if [ "$major" -lt 13 ] || { [ "$major" -eq 13 ] && [ "$minor" -lt 3 ]; }; then
    refuse "GitPerseus needs macOS 13.3 or later, and this Mac has macOS $macos."
  fi

  trap cleanup EXIT
  trap 'exit 1' HUP INT TERM
  work="$(mktemp -d)"

  echo "Downloading GitPerseus..."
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
  # A real folder only: a link would install whatever it points at.
  if [ -L "$new" ] || [ ! -d "$new" ]; then refuse "the download holds no $app folder."; fi
  # The ad-hoc seal shows that no file of the bundle changed after it was signed; it does
  # not show who signed it.
  codesign --verify --deep --strict "$new" 2>/dev/null || refuse "the app's code seal is broken; the download may be damaged or altered."
  identifier="$(plutil -extract CFBundleIdentifier raw -o - "$new/Contents/Info.plist" 2>/dev/null || true)"
  [ "$identifier" = "com.gitperseus.app" ] || refuse "the app's bundle identifier is not com.gitperseus.app."

  if [ -n "${PERSEUS_INSTALL_DIR:-}" ]; then
    target="${PERSEUS_INSTALL_DIR%/}"
    [ -n "$target" ] || target="/"
  elif [ -w /Applications ]; then
    target="/Applications"
  else
    target="$HOME/Applications"
  fi
  mkdir -p "$target" || refuse "cannot create $target."

  # A running copy would keep using the files being replaced. pgrep sees every user's.
  if pgrep -x perseus >/dev/null 2>&1; then
    refuse "GitPerseus is running (perhaps for another user of this Mac). Quit it, then run this installer again."
  fi

  # The new copy is moved next to its place first (a copy, when the work folder is on
  # another volume), into a folder of a name no one can guess, and checked again there.
  # Only then is the old one moved aside, the new one moved in, and the old one removed;
  # cleanup puts the old one back if the new one did not arrive.
  staged="$(mktemp -d "$target/.perseus-new.XXXXXX")" || refuse "cannot write to $target."
  mv "$new" "$staged/$app" || refuse "cannot write to $target."
  codesign --verify --deep --strict "$staged/$app" 2>/dev/null || refuse "the app's code seal is broken after the move to $target."
  if [ -e "$target/$app" ] || [ -L "$target/$app" ]; then
    aside="$(mktemp -d "$target/.perseus-old.XXXXXX")" || refuse "cannot write to $target."
    mv "$target/$app" "$aside/$app" || refuse "cannot move the installed $app aside; it is unchanged."
  fi
  mv "$staged/$app" "$target/$app" || refuse "cannot move the new $app into $target."
  # Installed: the old copy is no longer needed, and cleanup must not move it back.
  old="$aside"
  aside=""
  if [ -n "$old" ]; then rm -rf "$old"; fi

  echo "GitPerseus is installed in $target/$app."
  echo "Start it from Launchpad or Spotlight, or with: open \"$target/$app\""
}

main "$@"
