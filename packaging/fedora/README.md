# Fedora 41+ / Nobara packaging

Files: RPM spec, rpmlint filters (each with its reason), desktop entry,
AppStream metainfo, icon, and a Flatpak manifest.

Build: `git archive --prefix=protimer-0.1.0/` as Source0, then `rpmbuild -ba protimer.spec`. Builds from source with Fedora rust and webkit2gtk4.1, so Requires use Fedora names. Needs network in %build (crates, npm); vendor sources before COPR or Flathub.

Verified locally on Nov 9 2026 (not in CI): rpmbuild on Fedora 45, rpmlint
0 errors, dnf install, run and remove on clean Fedora 41, 43 and 45 roots,
and the Flatpak built, installed and run on Fedora 45. Nothing is
published: no COPR, no Flathub.
