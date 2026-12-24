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
    "${install_root}/usr/share/icons/hicolor/512x512/apps" \
    "${install_root}/usr/share/metainfo" \
    "${install_root}/usr/share/doc/felrax" \
    "${install_root}/usr/share/doc/felrax/third_party_licenses" \
    "${install_root}/DEBIAN"

install -m 0755 "${binary}" "${install_root}/usr/bin/felrax"
install -m 0644 "${repo_root}/crates/felrax-core/assets/imgs/felrax-logo.png" \
    "${install_root}/usr/share/icons/hicolor/512x512/apps/app.felrax.Felrax.png"
install -m 0644 "${repo_root}/desktop/packaging/linux/app.felrax.Felrax.metainfo.xml" \
    "${install_root}/usr/share/metainfo/app.felrax.Felrax.metainfo.xml"
install -m 0644 "${repo_root}/LICENSE" \
    "${install_root}/usr/share/doc/felrax/LICENSE"
install -m 0644 "${repo_root}/THIRD_PARTY_NOTICES.md" \
    "${install_root}/usr/share/doc/felrax/THIRD_PARTY_NOTICES.md"
install -m 0644 "${repo_root}"/third_party_licenses/* \
    "${install_root}/usr/share/doc/felrax/third_party_licenses/"

install -m 0644 "${repo_root}/desktop/packaging/linux/felrax.desktop" \
    "${install_root}/usr/share/applications/felrax.desktop"

sed -i -e 's|^Exec=felrax$|Exec=/usr/bin/felrax|' \
    -e 's|^TryExec=felrax$|TryExec=/usr/bin/felrax|' \
    "${install_root}/usr/share/applications/felrax.desktop"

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
Depends: libc6 (>= 2.35), libgcc-s1, libudev1, libfreetype6, libfontconfig1, libvulkan1, libdbus-1-3
Description: Felrax field map and position sharing
 Felrax is a field map application for position, groups, markers, and video.
EOF

mkdir -p "${output}"
output="$(cd "${output}" && pwd)"

if command -v dpkg-deb >/dev/null 2>&1; then
    dpkg-deb --build --root-owner-group "${install_root}" \
        "${output}/felrax-${version}-linux-${arch}.deb" >/dev/null
else
    echo "Skipping .deb: dpkg-deb is not installed."
fi

if command -v rpmbuild >/dev/null 2>&1; then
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
License: AGPL-3.0-only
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
mkdir -p %{buildroot}/usr/share/icons/hicolor/512x512/apps
mkdir -p %{buildroot}/usr/share/metainfo
mkdir -p %{buildroot}/usr/share/doc/felrax
install -m 0755 usr/bin/felrax %{buildroot}/usr/bin/felrax
install -m 0644 usr/share/applications/felrax.desktop %{buildroot}/usr/share/applications/felrax.desktop
install -m 0644 usr/share/icons/hicolor/512x512/apps/app.felrax.Felrax.png %{buildroot}/usr/share/icons/hicolor/512x512/apps/app.felrax.Felrax.png
install -m 0644 usr/share/metainfo/app.felrax.Felrax.metainfo.xml %{buildroot}/usr/share/metainfo/app.felrax.Felrax.metainfo.xml
install -m 0644 usr/share/doc/felrax/LICENSE %{buildroot}/usr/share/doc/felrax/LICENSE
mkdir -p %{buildroot}/usr/share/doc/felrax/third_party_licenses
install -m 0644 usr/share/doc/felrax/THIRD_PARTY_NOTICES.md %{buildroot}/usr/share/doc/felrax/THIRD_PARTY_NOTICES.md
install -m 0644 usr/share/doc/felrax/third_party_licenses/* %{buildroot}/usr/share/doc/felrax/third_party_licenses/

%files
/usr/bin/felrax
/usr/share/applications/felrax.desktop
/usr/share/icons/hicolor/512x512/apps/app.felrax.Felrax.png
/usr/share/metainfo/app.felrax.Felrax.metainfo.xml
%doc /usr/share/doc/felrax/THIRD_PARTY_NOTICES.md
%license /usr/share/doc/felrax/LICENSE
%doc /usr/share/doc/felrax/third_party_licenses/*
EOF

    rpmbuild --define "_topdir ${rpm_root}" --target "${rpm_arch}" -bb "${rpm_root}/SPECS/felrax.spec" >/dev/null
    rpm_path="$(find "${rpm_root}/RPMS" -type f -name '*.rpm' -print -quit)"
    [[ -n "${rpm_path}" ]] || { echo "rpmbuild produced no RPM" >&2; exit 1; }
    cp "${rpm_path}" "${output}/felrax-${version}-linux-${arch}.rpm"
else
    echo "Skipping .rpm: rpmbuild is not installed."
fi

if command -v makepkg >/dev/null 2>&1; then
    if (( EUID == 0 )); then
        echo "makepkg must run as an unprivileged user; rerun this script without sudo." >&2
        exit 1
    fi

    arch_pkgver="${version//-/_}"
    arch_root="${work_dir}/arch"
    mkdir -p "${arch_root}"
    tar -C "${install_root}" --exclude=./DEBIAN -czf "${arch_root}/felrax.tar.gz" .
    source_checksum="$(sha256sum "${arch_root}/felrax.tar.gz" | cut -d ' ' -f 1)"

    cat > "${arch_root}/PKGBUILD" <<EOF
pkgname=felrax
pkgver=${arch_pkgver}
pkgrel=1
pkgdesc='Field map and position sharing'
arch=('${arch}')
url='https://felrax.app'
license=('AGPL-3.0-only')
options=('!debug')
depends=('fontconfig' 'vulkan-icd-loader' 'dbus')
source=('felrax.tar.gz')
sha256sums=('${source_checksum}')

package() {
    cd "\$srcdir"
    install -Dm755 ./usr/bin/felrax "\$pkgdir/usr/bin/felrax"
    install -Dm644 ./usr/share/applications/felrax.desktop \\
        "\$pkgdir/usr/share/applications/felrax.desktop"
    install -Dm644 ./usr/share/icons/hicolor/512x512/apps/app.felrax.Felrax.png \\
        "\$pkgdir/usr/share/icons/hicolor/512x512/apps/app.felrax.Felrax.png"
    install -Dm644 ./usr/share/metainfo/app.felrax.Felrax.metainfo.xml \\
        "\$pkgdir/usr/share/metainfo/app.felrax.Felrax.metainfo.xml"
    install -Dm644 ./usr/share/doc/felrax/LICENSE \\
        "\$pkgdir/usr/share/licenses/felrax/LICENSE"
    install -Dm644 ./usr/share/doc/felrax/THIRD_PARTY_NOTICES.md \\
        "\$pkgdir/usr/share/doc/felrax/THIRD_PARTY_NOTICES.md"
    install -d "\$pkgdir/usr/share/doc/felrax/third_party_licenses"
    install -m644 ./usr/share/doc/felrax/third_party_licenses/* \\
        "\$pkgdir/usr/share/doc/felrax/third_party_licenses/"
}
EOF

    (
        cd "${arch_root}"
        PKGDEST="${arch_root}" makepkg --noconfirm --nodeps
    )
    arch_package="${arch_root}/felrax-${arch_pkgver}-1-${arch}.pkg.tar.zst"
    [[ -f "${arch_package}" ]] || {
        echo "makepkg did not produce ${arch_package}" >&2
        exit 1
    }
    cp "${arch_package}" "${output}/felrax-${version}-linux-${arch}.pkg.tar.zst"
    rm -f "${arch_package}"
else
    echo "Skipping Arch package: makepkg is not installed."
fi

tar_root="${work_dir}/felrax-${version}-linux-${arch}"
mkdir -p "${tar_root}"
cp "${install_root}/usr/bin/felrax" "${tar_root}/felrax"
cp "${repo_root}/desktop/packaging/linux/felrax.desktop" "${tar_root}/felrax.desktop"
cp "${install_root}/usr/share/icons/hicolor/512x512/apps/app.felrax.Felrax.png" \
    "${tar_root}/app.felrax.Felrax.png"
cp "${install_root}/usr/share/metainfo/app.felrax.Felrax.metainfo.xml" "${tar_root}/app.felrax.Felrax.metainfo.xml"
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

echo "Created available Linux Felrax products in ${output}"
