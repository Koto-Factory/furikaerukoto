# Only the Debian packages listed in docs/dependencies.md.
FROM debian:trixie
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends \
  build-essential ca-certificates dpkg-dev git pkgconf rustup \
  libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
  libwayland-dev wayland-protocols \
  qt6-base-dev qt6-declarative-dev qt6-declarative-dev-tools \
  gstreamer1.0-libav gstreamer1.0-pipewire gstreamer1.0-plugins-bad \
  gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
  qml6-module-qt-labs-platform qml6-module-qtmultimedia qml6-module-qtquick \
  qml6-module-qtquick-controls qml6-module-qtquick-dialogs \
  qml6-module-qtquick-effects qml6-module-qtquick-layouts \
  qml6-module-qtquick-shapes qml6-module-qtquick-window qt6-wayland \
  qml6-module-org-kde-layershell pipewire >/dev/null
