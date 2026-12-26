#!/bin/bash
# Spike #165, throwaway: builds an AppImage from the working tree in a
# Debian 13 container. Result: target/appimage/furikaerukoto-spike.AppImage
set -euo pipefail

appid=fyi.yoroi.Furikaerukoto
image=furikaerukoto-appimage-spike

# Comes from the host: C/C++ runtime, graphics drivers' own libraries, and
# what those load. An older bundled copy could break the host's Mesa/LLVM.
host_libs='^(ld-linux.*|libc|libm|libdl|libpthread|librt|libresolv|libutil|libanl|libstdc\+\+|libgcc_s|libGL|libEGL|libGLX.*|libGLdispatch|libOpenGL|libGLESv2|libvulkan|libdrm.*|libgbm|libglapi|libgallium.*|libLLVM.*|libX.*|libxcb.*|libxshmfence|libwayland-.*|libz|libzstd|libexpat|libffi|libelf|libudev|libsystemd|libva.*)\.so'

gst_plugins=(
  app audioconvert audiomixer audiorate audioresample audioparsers
  audiotestsrc coreelements isomp4 jpeg libav pipewire playback
  typefindfunctions va videoconvertscale videoparsersbad videorate
  videotestsrc
)

in_container() {
  trap 'chown -R "$OWNER" /work' EXIT
  export CARGO_HOME=/work/cargo RUSTUP_HOME=/work/rustup CARGO_TARGET_DIR=/work/build
  local src=/work/src dir=/work/AppDir sys=/usr/lib/x86_64-linux-gnu bin p f soname
  cd "$src"
  RUSTUP_TOOLCHAIN=$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)
  export RUSTUP_TOOLCHAIN
  rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal
  cargo build --locked --release \
    -p furikaerukoto-daemon -p furikaerukoto-cli -p furikaerukoto-ui
  cargo build --locked --release -p furikaerukoto-capture --example appimage_probe

  rm -rf "$dir"
  mkdir -p "$dir"/usr/{bin,lib/gstreamer-1.0,lib/libva,lib/qt6}
  for bin in furikaerukoto furikaerukoto-daemon furikaerukoto-ui examples/appimage_probe; do
    install -m755 "$CARGO_TARGET_DIR/release/$bin" "$dir/usr/bin/"
    strip --strip-unneeded "$dir/usr/bin/${bin##*/}"
  done
  for p in "${gst_plugins[@]}"; do
    cp "$sys/gstreamer-1.0/libgst$p.so" "$dir/usr/lib/gstreamer-1.0/"
  done
  cp "$(find /usr/lib /usr/libexec -name gst-plugin-scanner | head -1)" "$dir/usr/lib/"
  cp -r "$sys/spa-0.2" "$sys/pipewire-0.3" "$dir/usr/lib/"
  cp -r "$sys/qt6/plugins" "$sys/qt6/qml" "$dir/usr/lib/qt6/"
  printf '[Paths]\nPrefix = ..\nPlugins = lib/qt6/plugins\nQmlImports = lib/qt6/qml\n' >"$dir/usr/bin/qt.conf"

  # Every library anything in the AppDir links to, except the host's.
  find "$dir" -type f \( -name '*.so*' -o -perm -u+x \) -print0 |
    xargs -0 -n1 ldd 2>/dev/null |
    awk '/=> \//{print $3} /not found/{print "MISSING " $1 > "/dev/stderr"}' | sort -u |
    while read -r f; do
      soname=$(basename "$f")
      if [[ $soname =~ $host_libs ]]; then
        echo "$soname" >>/work/host-libs.new
      elif [ ! -e "$dir/usr/lib/$soname" ]; then
        cp -L "$f" "$dir/usr/lib/$soname"
      fi
    done
  mv /work/host-libs.new /work/host-libs.txt
  cp -L "$sys"/libva.so.2 "$sys"/libva-drm.so.2 "$dir/usr/lib/libva/"

  cp spikes/appimage/AppRun "$dir/AppRun"
  chmod 755 "$dir/AppRun"
  sed 's#"@bindir@/furikaerukoto-ui"#furikaerukoto-ui#' "data/$appid.desktop.in" >"$dir/$appid.desktop"
  cp "data/icons/hicolor/scalable/apps/$appid.svg" "$dir/"
  cp crates/ui/fonts/OFL.txt LICENSE "$dir/usr/"

  # Highest glibc and libstdc++ versions anything in the AppDir asks for.
  # objdump fails on scripts; that is fine.
  { find "$dir" -type f \( -name '*.so*' -o -perm -u+x \) -exec objdump -T {} + 2>/dev/null || true; } |
    grep -oE '(GLIBC|GLIBCXX)_[0-9.]+' | sort -uV | awk -F_ '{v[$1]=$0} END{for(k in v)print v[k]}' >/work/abi.txt
}

if [ "${1:-}" = --in-container ]; then
  in_container
  exit
fi

repo=$(git -C "$(dirname "$(realpath "$0")")" rev-parse --show-toplevel)
work=$repo/target/appimage
(cd "$work/tools" && sha256sum -c SHA256SUMS)
chmod 755 "$work/tools/appimagetool"
docker build -q -t "$image" - <"$repo/spikes/appimage/Dockerfile"
rm -rf "$work/src"
mkdir -p "$work/src"
# The working tree, uncommitted files included: this is a spike.
git -C "$repo" ls-files -coz --exclude-standard |
  tar -C "$repo" --null -T - -c | tar -x -C "$work/src"
docker run --rm -e OWNER="$(id -u):$(id -g)" -v "$work:/work" "$image" \
  bash /work/src/spikes/appimage/build.sh --in-container
# appimagetool needs `file`, which the Debian image lacks and which is not an
# approved package; Arch's base image has it. No FUSE in the container.
docker run --rm --network none -v "$work:/work" -u "$(id -u):$(id -g)" -e ARCH=x86_64 \
  -w /tmp archlinux:latest /work/tools/appimagetool --appimage-extract-and-run \
  --no-appstream --runtime-file /work/tools/runtime \
  /work/AppDir /work/furikaerukoto-spike.AppImage
ls -l "$work/furikaerukoto-spike.AppImage"
