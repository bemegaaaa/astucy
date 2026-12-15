#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

if [[ "${1:-}" == "--install-deps" ]]; then
  echo "Installing Fedora build dependencies..."
  sudo dnf install -y \
    rust cargo gcc gcc-c++ pkg-config cmake rpm-build \
    alsa-lib-devel systemd-devel libxkbcommon-devel wayland-devel \
    mesa-libGL-devel libX11-devel libXcursor-devel libXi-devel libXrandr-devel \
    openssl-devel gtk3-devel webkit2gtk4.1-devel libsoup3-devel \
    javascriptcoregtk4.1-devel libayatana-appindicator-gtk3-devel
fi

echo "==> Building Horizon Rust Client & Prepare (release)..."
(
  cd horizon
  cargo build --release -p horizon-client --bin horizon-client -p horizon-prepare --bin horizon-prepare
)

echo "==> Building Astucy Native Launcher (release)..."
(
  cd launcher/src-tauri
  cargo build --release --bin launcher
)

echo "==> Staging Linux binaries & Fedora RPM..."
mkdir -p dist
cp horizon/target/release/horizon-client dist/horizon-client-linux-x64
cp horizon/target/release/horizon-prepare dist/horizon-prepare-linux-x64
cp launcher/src-tauri/target/release/launcher dist/Astucy-Launcher-linux-x64
chmod +x dist/horizon-client-linux-x64 dist/horizon-prepare-linux-x64 dist/Astucy-Launcher-linux-x64

RPM_TOP="$ROOT_DIR/target/rpmbuild"
rm -rf "$RPM_TOP"
mkdir -p "$RPM_TOP"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}

cp dist/Astucy-Launcher-linux-x64 "$RPM_TOP/SOURCES/astucy-launcher"
cp dist/horizon-client-linux-x64 "$RPM_TOP/SOURCES/horizon-client"
cp dist/horizon-prepare-linux-x64 "$RPM_TOP/SOURCES/horizon-prepare"
PREP_PATHS=(research-lock.json mods/horizon/src/test/java)
if [[ -d horizon/exporters ]]; then
  PREP_PATHS+=(exporters)
fi
tar -czf "$RPM_TOP/SOURCES/horizon-prepare-data.tar.gz" -C horizon "${PREP_PATHS[@]}"
cp packaging/fedora/astucy.desktop "$RPM_TOP/SOURCES/astucy.desktop"
cp launcher/src-tauri/icons/128x128@2x.png "$RPM_TOP/SOURCES/astucy.png"

rpmbuild --define "_topdir $RPM_TOP" -bb packaging/fedora/astucy.spec
find "$RPM_TOP/RPMS" -name '*.rpm' -exec cp {} dist/ \;

echo "==> Done! Artifacts in $ROOT_DIR/dist:"
ls -lh dist/
