#!/usr/bin/env bash
set -euo pipefail

usage() {
    echo "usage: $0 --binary PATH --version VERSION --arch ARCH --output DIR" >&2
    exit 2
}

binary=""
version=""
arch=""
output=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --binary) binary="$2"; shift 2 ;;
        --version) version="$2"; shift 2 ;;
        --arch) arch="$2"; shift 2 ;;
        --output) output="$2"; shift 2 ;;
        *) usage ;;
    esac
done

[[ -f "${binary}" && -n "${version}" && -n "${arch}" && -n "${output}" ]] || usage

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
work_dir="$(mktemp -d)"
trap 'rm -rf "${work_dir}"' EXIT

install_root="${work_dir}/felrax-${version}"
mkdir -p \
    "${install_root}/usr/bin" \
    "${install_root}/usr/share/applications" \
    "${install_root}/usr/share/icons/hicolor/256x256/apps" \
    "${install_root}/usr/share/doc/felrax" \
    "${install_root}/usr/share/doc/felrax/third_party_licenses" \
    "${install_root}/DEBIAN"

install -m 0755 "${binary}" "${install_root}/usr/bin/felrax"
install -m 0644 "${repo_root}/desktop/assets/felrax-logo.png" \
    "${install_root}/usr/share/icons/hicolor/256x256/apps/felrax.png"
install -m 0644 "${repo_root}/LICENSE" \
    "${install_root}/usr/share/doc/felrax/LICENSE"
install -m 0644 "${repo_root}/THIRD_PARTY_NOTICES.md" \
    "${install_root}/usr/share/doc/felrax/THIRD_PARTY_NOTICES.md"
install -m 0644 "${repo_root}"/third_party_licenses/* \
    "${install_root}/usr/share/doc/felrax/third_party_licenses/"

cat > "${install_root}/usr/share/applications/felrax.desktop" <<EOF
[Desktop Entry]
Name=Felrax
Comment=Felrax field map and position sharing
TryExec=/usr/bin/felrax
Exec=/usr/bin/felrax
Icon=/usr/share/icons/hicolor/256x256/apps/felrax.png
Terminal=false
Type=Application
Categories=Network;
StartupNotify=true
StartupWMClass=felrax
EOF

case "${arch}" in
    x86_64) deb_arch="amd64"; rpm_arch="x86_64" ;;
    aarch64) deb_arch="arm64"; rpm_arch="aarch64" ;;
    *) echo "unsupported architecture: ${arch}" >&2; exit 1 ;;
esac

cat > "${install_root}/DEBIAN/control" <<EOF
Package: felrax
Version: ${version}
Section: net
Priority: optional
Architecture: ${deb_arch}
Maintainer: Felrax <info@felrax.app>
Depends: libfontconfig1, libvulkan1, libdbus-1-3
Description: Felrax field map and position sharing
 Felrax is a field map application for position, groups, markers, and video.
EOF

mkdir -p "${output}"
dpkg-deb --build --root-owner-group "${install_root}" \
    "${output}/felrax-${version}-linux-${arch}.deb" >/dev/null

rpm_version="${version%%-*}"
rpm_release="1"
if [[ "${version}" == *-* ]]; then
    rpm_release="${version#*-}"
    rpm_release="${rpm_release//-/.}"
    rpm_release="0.${rpm_release}.1"
fi

rpm_root="${work_dir}/rpm"
mkdir -p "${rpm_root}/BUILD" "${rpm_root}/RPMS/${rpm_arch}" "${rpm_root}/SOURCES" \
    "${rpm_root}/SPECS" "${rpm_root}/SRPMS"
tar -C "${work_dir}" -czf "${rpm_root}/SOURCES/felrax.tar.gz" "felrax-${version}"

cat > "${rpm_root}/SPECS/felrax.spec" <<EOF
Name: felrax
Version: ${rpm_version}
Release: ${rpm_release}%{?dist}
Summary: Felrax field map and position sharing
License: LicenseRef-Felrax-Internal-Use-1.0
BuildArch: ${rpm_arch}
Source0: felrax.tar.gz
Requires: fontconfig, dbus-libs, vulkan-loader

%description
Felrax is a field map application for position, groups, markers, and video.

%prep
%setup -q -n felrax-${version}

%build

%install
mkdir -p %{buildroot}/usr/bin
mkdir -p %{buildroot}/usr/share/applications
mkdir -p %{buildroot}/usr/share/icons/hicolor/256x256/apps
mkdir -p %{buildroot}/usr/share/doc/felrax
install -m 0755 usr/bin/felrax %{buildroot}/usr/bin/felrax
install -m 0644 usr/share/applications/felrax.desktop %{buildroot}/usr/share/applications/felrax.desktop
install -m 0644 usr/share/icons/hicolor/256x256/apps/felrax.png %{buildroot}/usr/share/icons/hicolor/256x256/apps/felrax.png
install -m 0644 usr/share/doc/felrax/LICENSE %{buildroot}/usr/share/doc/felrax/LICENSE
mkdir -p %{buildroot}/usr/share/doc/felrax/third_party_licenses
install -m 0644 usr/share/doc/felrax/THIRD_PARTY_NOTICES.md %{buildroot}/usr/share/doc/felrax/THIRD_PARTY_NOTICES.md
install -m 0644 usr/share/doc/felrax/third_party_licenses/* %{buildroot}/usr/share/doc/felrax/third_party_licenses/

%files
/usr/bin/felrax
/usr/share/applications/felrax.desktop
/usr/share/icons/hicolor/256x256/apps/felrax.png
%doc /usr/share/doc/felrax/THIRD_PARTY_NOTICES.md
%license /usr/share/doc/felrax/LICENSE
%doc /usr/share/doc/felrax/third_party_licenses/*
EOF

rpmbuild --define "_topdir ${rpm_root}" --target "${rpm_arch}" -bb "${rpm_root}/SPECS/felrax.spec" >/dev/null
rpm_path="$(find "${rpm_root}/RPMS" -type f -name '*.rpm' -print -quit)"
[[ -n "${rpm_path}" ]] || { echo "rpmbuild produced no RPM" >&2; exit 1; }
cp "${rpm_path}" "${output}/felrax-${version}-linux-${arch}.rpm"

tar_root="${work_dir}/felrax-${version}-linux-${arch}"
mkdir -p "${tar_root}"
cp "${install_root}/usr/bin/felrax" "${tar_root}/felrax"
cp "${install_root}/usr/share/applications/felrax.desktop" "${tar_root}/felrax.desktop"
cp "${install_root}/usr/share/icons/hicolor/256x256/apps/felrax.png" "${tar_root}/felrax.png"
cp "${repo_root}/LICENSE" "${tar_root}/LICENSE"
cp "${repo_root}/THIRD_PARTY_NOTICES.md" "${tar_root}/THIRD_PARTY_NOTICES.md"
cp -R "${repo_root}/third_party_licenses" "${tar_root}/third_party_licenses"
cat > "${tar_root}/README.txt" <<EOF
Felrax ${version}

Run ./felrax to start the application.
Install the desktop file and icon manually if your desktop environment does not index them.

See LICENSE and THIRD_PARTY_NOTICES.md for licensing terms and component notices.
EOF
tar -C "${work_dir}" -czf "${output}/felrax-${version}-linux-${arch}.tar.gz" \
    "felrax-${version}-linux-${arch}"

echo "Created Linux Felrax products in ${output}"
