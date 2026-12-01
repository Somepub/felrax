#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
package_id="$(cargo pkgid -p felrax --manifest-path "${repo_root}/Cargo.toml")"
felrax_version="${package_id##*@}"
if [[ -z "${felrax_version}" || "${felrax_version}" == "${package_id}" ]]; then
    echo "Unable to read Felrax version from Cargo.toml" >&2
    exit 1
fi
release_root="${repo_root}/target/felrax-release"
release_dir="${release_root}/${felrax_version}"

rm -rf "${release_dir}"
mkdir -p "${release_dir}/maven" "${release_dir}/desktop"

cp -R "${repo_root}/android/build/repository/." "${release_dir}/maven/"
cp -R "${repo_root}/target/felrax-dist/desktop/." "${release_dir}/desktop/"
cp "${repo_root}/LICENSE" "${release_dir}/LICENSE"
cp "${repo_root}/THIRD_PARTY_NOTICES.md" "${release_dir}/THIRD_PARTY_NOTICES.md"
cp -R "${repo_root}/third_party_licenses" "${release_dir}/third_party_licenses"
if [[ -f "${repo_root}/android/build/android-licenses.html" ]]; then
    cp "${repo_root}/android/build/android-licenses.html" \
        "${release_dir}/THIRD_PARTY_LICENSES.html"
fi

(
    cd "${release_dir}"
    find . -type f ! -name SHA256SUMS -print0 \
        | sort -z \
        | xargs -0 sha256sum > SHA256SUMS
)

tar -C "${release_root}" -czf \
    "${release_root}/felrax-sdk-${felrax_version}.tar.gz" \
    "${felrax_version}"

echo "Collected Felrax SDK ${felrax_version} in ${release_dir}"
