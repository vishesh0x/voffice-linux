# RPM spec for Voffice (Fedora, RHEL 10+, openSUSE).
#
# packaging/build-rpm.sh drives this file: it builds the program, stages
# the install tree, and passes two macros:
#   --define "voffice_version X.Y.Z"   from Cargo.toml
#   --define "voffice_stage /path"     the staged tree (usr/bin, usr/share)
# Run by hand the same way after staging a tree yourself. For a Fedora
# review build, replace the %install copy with a cargo build from the
# release tarball; the %files list and dependencies stay as they are.
#
# Runtime needs match the .deb: GTK 4.14 and libadwaita 1.5 set the floor
# (Fedora 40+, RHEL 10+). Build-time on Fedora:
#   sudo dnf install rust cargo gtk4-devel libadwaita-devel \
#       librsvg2-devel rpm-build

%global app_id in.visheshraghuvanshi.Voffice
%{!?voffice_version:%global voffice_version 0.5.1}

Name:           voffice
Version:        %{voffice_version}
Release:        1%{?dist}
Summary:        Documents, sheets, slides and PDF files, offline
License:        Apache-2.0
URL:            https://github.com/vishesh0x/voffice-linux
# No Source tarball: build-rpm.sh stages a prebuilt tree (see above).
BuildRequires:  gtk4-devel >= 4.14
BuildRequires:  libadwaita-devel >= 1.5
Requires:       gtk4 >= 4.14
Requires:       libadwaita >= 1.5
Requires:       librsvg2
Requires:       adwaita-icon-theme
Requires:       fontconfig
Recommends:     google-noto-sans-fonts
Recommends:     google-noto-emoji-color-fonts
Recommends:     xdg-desktop-portal
# Dictionaries of other languages have the names hunspell-de, hunspell-hi and so on.
Recommends:     hunspell-en
# Scanners, and the words on scanned pages.
Recommends:     sane-backends
Recommends:     tesseract

%description
Voffice opens, edits and saves Word, Excel and PowerPoint files, their
OpenDocument versions, and PDF files. It is a native GNOME program
(Rust, GTK 4, libadwaita). It works offline and needs no account.

%prep
# Nothing to unpack: the staged tree is the input.

%build
# The binary is built by packaging/build-rpm.sh before rpmbuild runs.

%install
%{!?voffice_stage:%{error:pass --define "voffice_stage /path/to/staged/tree" (packaging/build-rpm.sh does this)}}
mkdir -p %{buildroot}
cp -a %{voffice_stage}/. %{buildroot}/

%files
%license /usr/share/licenses/voffice/LICENSE
%doc /usr/share/doc/voffice/changelog.md
/usr/bin/voffice
/usr/share/applications/%{app_id}.desktop
/usr/share/metainfo/%{app_id}.metainfo.xml
/usr/share/dbus-1/services/%{app_id}.service
/usr/share/icons/hicolor/scalable/apps/%{app_id}.svg
/usr/share/icons/hicolor/symbolic/apps/%{app_id}-symbolic.svg
/usr/share/man/man1/voffice.1.gz
/usr/share/doc/voffice/*.txt
/usr/share/voffice/

%changelog
# Release notes live in CHANGELOG.md in the source tree and on the
# GitHub release; keep this section for distro rebuild entries.
