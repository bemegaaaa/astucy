%global debug_package %{nil}

Name:           astucy
Version:        0.2.2
Release:        1%{?dist}
Summary:        Astucy Native Minecraft Client & Launcher

License:        MIT
URL:            https://github.com/bemegaaaa/astucy

Requires:       mesa-libEGL
Requires:       vulkan-loader
Requires:       alsa-lib
Requires:       libxkbcommon
Requires:       libwayland-client
Requires:       systemd-libs

%description
Astucy Client is a native Rust Minecraft launcher and Horizon-based client
optimized for high FPS on Linux (Wayland/X11 + Vulkan/EGL).

%install
install -Dm755 %{_sourcedir}/astucy-launcher %{buildroot}%{_bindir}/astucy-launcher
install -Dm755 %{_sourcedir}/horizon-client %{buildroot}%{_datadir}/astucy/horizon-client
install -Dm755 %{_sourcedir}/horizon-prepare %{buildroot}%{_datadir}/astucy/horizon-prepare
tar -xzf %{_sourcedir}/horizon-prepare-data.tar.gz -C %{buildroot}%{_datadir}/astucy
install -Dm644 %{_sourcedir}/astucy.desktop %{buildroot}%{_datadir}/applications/astucy.desktop
install -Dm644 %{_sourcedir}/astucy.png %{buildroot}%{_datadir}/icons/hicolor/256x256/apps/astucy.png

%files
%{_bindir}/astucy-launcher
%{_datadir}/astucy/
%{_datadir}/applications/astucy.desktop
%{_datadir}/icons/hicolor/256x256/apps/astucy.png
