# Fedora 41+ / Nobara native build of ProTimer (Tauri 2 desktop app).
# Builds from source with the system Rust and webkit2gtk4.1, so the
# resulting Requires use Fedora package names (auto-generated from ELF).
# Network note: the build section fetches crates and npm packages. That is fine for a
# local rpmbuild; a COPR or Koji build needs vendored sources first.

%global commit  92d2c9f
%global appid   com.protimer.app

Name:           protimer
Version:        0.1.0
Release:        1.git%{commit}%{?dist}
Summary:        Professional speaker timer for live events
License:        MIT
URL:            https://github.com/tech-specs/protimer
Source0:        protimer-%{version}-%{commit}.tar.gz
Source1:        %{appid}.desktop
Source2:        %{appid}.metainfo.xml

ExclusiveArch:  x86_64 aarch64
BuildRequires:  cargo
BuildRequires:  rust
BuildRequires:  rust-srpm-macros
BuildRequires:  gcc
BuildRequires:  nodejs
BuildRequires:  npm
BuildRequires:  pkgconfig(webkit2gtk-4.1)
BuildRequires:  pkgconfig(gtk+-3.0)
BuildRequires:  pkgconfig(librsvg-2.0)
BuildRequires:  pkgconfig(openssl)
BuildRequires:  desktop-file-utils
BuildRequires:  libappstream-glib
Requires:       hicolor-icon-theme

%description
Rundown-driven speaker timer for professional event production:
count-down and count-up with color thresholds, TRT and schedule diff,
operator messaging, and multi-monitor confidence displays. Fully
offline; optional closed-LAN remote control and OSC.

%prep
%autosetup -n protimer-%{version}

%build
pushd ui
npm ci --no-audit --no-fund
npm run build
popd
# custom-protocol is what "cargo tauri build" adds: serve the embedded
# frontend instead of the dev server URL.
export RUSTFLAGS="%{build_rustflags}"
cargo build --release --locked -p protimer-app --features tauri/custom-protocol

%install
install -Dpm0755 target/release/protimer-app %{buildroot}%{_bindir}/protimer
install -Dpm0644 %{SOURCE1} %{buildroot}%{_datadir}/applications/%{appid}.desktop
install -Dpm0644 %{SOURCE2} %{buildroot}%{_metainfodir}/%{appid}.metainfo.xml
install -Dpm0644 crates/protimer-app/icons/32x32.png      %{buildroot}%{_datadir}/icons/hicolor/32x32/apps/%{appid}.png
install -Dpm0644 crates/protimer-app/icons/128x128.png    %{buildroot}%{_datadir}/icons/hicolor/128x128/apps/%{appid}.png
install -Dpm0644 crates/protimer-app/icons/128x128@2x.png %{buildroot}%{_datadir}/icons/hicolor/256x256/apps/%{appid}.png
install -Dpm0644 crates/protimer-app/icons/icon.png        %{buildroot}%{_datadir}/icons/hicolor/512x512/apps/%{appid}.png

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/%{appid}.desktop
appstream-util validate-relax --nonet %{buildroot}%{_metainfodir}/%{appid}.metainfo.xml
export RUSTFLAGS="%{build_rustflags}"
cargo test --release --locked -p protimer-core

%files
%license LICENSE
%doc README.md docs/INSTALL.md
%{_bindir}/protimer
%{_datadir}/applications/%{appid}.desktop
%{_metainfodir}/%{appid}.metainfo.xml
%{_datadir}/icons/hicolor/*/apps/%{appid}.png

%changelog
* Mon Nov 09 2026 tech-specs <727687+tech-specs@users.noreply.github.com> - 0.1.0-1.git92d2c9f
- First Fedora/Nobara spec, built from source on Fedora
