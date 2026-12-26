#!/bin/bash
# Builds a Debian package of furikaerukoto from the git checkout this file
# lives in. Install layout as in ADR 0010; only committed changes are packaged
# (git archive of HEAD).
#
#   packaging/debian/build-deb.sh                          on Debian
#   packaging/debian/build-deb.sh --docker [debian:trixie] anywhere with Docker
#
# The package lands in target/debian/<codename>/. Build it on (or in an image
# of) the oldest release it should run on: it needs at least the library
# versions it was built with, so an Arch build does not run on Debian.

set -euo pipefail

name=furikaerukoto
appid=fyi.yoroi.Furikaerukoto

build_deps=(
  build-essential ca-certificates dpkg-dev git pkgconf rustup
  libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev
  libwayland-dev wayland-protocols
  qt6-base-dev qt6-declarative-dev qt6-declarative-dev-tools
)

# Loaded at run time, so dpkg-shlibdeps cannot see them.
runtime_deps=(
  gstreamer1.0-libav gstreamer1.0-pipewire gstreamer1.0-plugins-bad
  gstreamer1.0-plugins-base gstreamer1.0-plugins-good
  qml6-module-qt-labs-platform qml6-module-qtmultimedia qml6-module-qtquick
  qml6-module-qtquick-controls qml6-module-qtquick-dialogs
  qml6-module-qtquick-effects qml6-module-qtquick-layouts
  qml6-module-qtquick-shapes qml6-module-qtquick-window
  qt6-wayland
)
# layershell: the save popup; without it there is only the notification.
recommends=(
  pipewire qml6-module-org-kde-layershell va-driver-all wireplumber
  xdg-desktop-portal
)
# x264enc, only for encoder = "software" (ADR 0023).
suggests=(gstreamer1.0-plugins-ugly)

die() {
  echo "build-deb.sh: $*" >&2
  exit 1
}

usage() {
  echo "usage: $0 [--docker [IMAGE]]" >&2
  exit 2
}

join() { # words... -> "a, b, c"
  local IFS=,
  echo "$*" | sed 's/,/, /g'
}

# Data files carry @bindir@ for the absolute program path (ADR 0005).
install_bindir() { # src dst
  install -Dm644 /dev/null "$2"
  sed 's#@bindir@#/usr/bin#g' "$1" >"$2"
}

compile() { # src
  cd "$1"
  if command -v rustup >/dev/null; then
    RUSTUP_TOOLCHAIN=$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)
    export RUSTUP_TOOLCHAIN
    rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal
  fi
  export CARGO_TARGET_DIR=$1/target
  # Keeps build paths (__FILE__ in cxx-qt's headers) out of the UI binary.
  export CXXFLAGS="${CXXFLAGS:-} -ffile-prefix-map=$1=."
  cargo build --locked --release \
    -p furikaerukoto-daemon -p furikaerukoto-cli -p furikaerukoto-ui
}

package() { # src version outdir
  local src=$1 version=$2 outdir=$3
  local root=$src/target/deb-root arch doc shlibs deb bin
  arch=$(dpkg --print-architecture)
  doc=$root/usr/share/doc/$name
  rm -rf "$root"
  install -d -m755 "$root/DEBIAN" "$doc"

  for bin in furikaerukoto furikaerukoto-daemon furikaerukoto-ui; do
    install -Dm755 "$src/target/release/$bin" "$root/usr/bin/$bin"
    strip --strip-unneeded "$root/usr/bin/$bin"
  done
  install_bindir "$src/data/systemd/app-$appid.service" \
    "$root/usr/lib/systemd/user/app-$appid.service"
  install_bindir "$src/data/dbus/$appid.service" \
    "$root/usr/share/dbus-1/services/$appid.service"
  install_bindir "$src/data/$appid.desktop.in" \
    "$root/usr/share/applications/$appid.desktop"
  install -Dm644 "$src/data/icons/hicolor/scalable/apps/$appid.svg" \
    "$root/usr/share/icons/hicolor/scalable/apps/$appid.svg"

  {
    echo "$name is licensed under GPL-3.0-or-later. On Debian systems the"
    echo "license is in /usr/share/common-licenses/GPL-3."
    echo
    echo "The fonts bundled in furikaerukoto-ui are licensed as follows:"
    echo
    cat "$src/crates/ui/fonts/OFL.txt"
  } >"$doc/copyright"
  chmod 644 "$doc"/*

  # dpkg-shlibdeps insists on a debian/control in the current directory.
  mkdir -p "$src/target/shlibdeps/debian"
  cd "$src/target/shlibdeps"
  printf 'Source: %s\n\nPackage: %s\nArchitecture: any\n' "$name" "$name" >debian/control
  shlibs=$(dpkg-shlibdeps -O "$root"/usr/bin/*)
  shlibs=${shlibs#shlibs:Depends=}
  [ -n "$shlibs" ] || die "dpkg-shlibdeps found no libraries"

  cat >"$root/DEBIAN/control" <<CONTROL
Package: $name
Version: $version
Architecture: $arch
Maintainer: Daniel Fürst
Installed-Size: $(du -sk --exclude=DEBIAN "$root" | cut -f1)
Depends: $shlibs, $(join "${runtime_deps[@]}")
Recommends: $(join "${recommends[@]}")
Suggests: $(join "${suggests[@]}")
Section: video
Priority: optional
Homepage: https://github.com/Koto-Factory/furikaerukoto
Description: Instant replay for Wayland
 Keeps the last minute of your screen and audio in memory and saves it as a
 clip when you press a hotkey. Records through xdg-desktop-portal and
 PipeWire and encodes on the GPU through VA-API.
CONTROL
  (cd "$root" && find usr -type f -print0 | sort -z | xargs -0 md5sum) >"$root/DEBIAN/md5sums"
  chmod 644 "$root"/DEBIAN/*

  mkdir -p "$outdir"
  deb=$outdir/${name}_${version}_$arch.deb
  dpkg-deb --root-owner-group -Zxz --build "$root" "$deb"
}

build() { # src version outdir
  local dep missing=() codename
  codename=$(. /etc/os-release && echo "${VERSION_CODENAME:-${ID:-unknown}}")
  for dep in "${build_deps[@]}"; do
    # With a rustup from rustup.rs, Debian's package is not needed.
    [ "$dep" = rustup ] && command -v cargo >/dev/null && continue
    [ "$(dpkg-query -W -f '${db:Status-Status}' "$dep" 2>/dev/null)" = installed ] ||
      missing+=("$dep")
  done
  [ ${#missing[@]} -eq 0 ] || die "missing build dependencies, install them with:
  sudo apt install ${missing[*]}"
  (compile "$1")
  (package "$1" "$2" "$3/$codename")
}

# Runs as root in the container; /work holds src/ and out/.
build_in_container() { # version uid:gid
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -qq
  apt-get install -y -qq --no-install-recommends "${build_deps[@]}" >/dev/null
  # Compile inside the container's own file system, not the mount.
  cp -r /work/src /build
  build /build "$1" /work/out
  chown -R "$2" /work/out
}

if [ "${1:-}" = --in-container ]; then
  shift
  build_in_container "$@"
  exit
fi

image=
case ${1:-} in
  '') [ $# -eq 0 ] || usage ;;
  --docker) [ $# -le 2 ] || usage; image=${2:-debian:trixie} ;;
  *) usage ;;
esac

self=$(realpath "$0")
repo=$(git -C "$(dirname "$self")" rev-parse --show-toplevel)
# v0.1.0-135-ga222319 -> 0.1.0+r135.ga222319-1; the tag itself -> 0.1.0-1
version=$(git -C "$repo" describe --long --tags --match 'v*' --abbrev=7 |
  sed -E 's/^v//; s/-0-g[0-9a-f]+$//; s/-([0-9]+)-(g[0-9a-f]+)$/+r\1.\2/')-1
export_src() { # dir
  mkdir -p "$1"
  # -m: with the commit's file times, cargo could take an older build in
  # target/ for current.
  git -C "$repo" archive --format=tar HEAD | tar -xm -C "$1"
}

out=$repo/target/debian
mkdir -p "$out"

if [ -n "$image" ]; then
  command -v docker >/dev/null || die "docker not found"
  work=$(mktemp -d "$out/work.XXXXXX")
  trap 'rm -rf "$work"' EXIT
  mkdir "$work/out"
  export_src "$work/src"
  docker run --rm -v "$work:/work" -v "$self:/build-deb.sh:ro" "$image" \
    bash /build-deb.sh --in-container "$version" "$(id -u):$(id -g)"
  cp -r "$work/out/." "$out/"
else
  command -v dpkg-deb >/dev/null || die "not a Debian system; use --docker"
  # Keeps target/ between runs, so a rebuild is incremental.
  find "$out/build" -mindepth 1 -maxdepth 1 ! -name target -exec rm -rf {} + 2>/dev/null || true
  export_src "$out/build"
  build "$out/build" "$version" "$out"
fi
echo "packages in $out:"
find "$out" -maxdepth 2 -name "${name}_${version}_*.deb"
