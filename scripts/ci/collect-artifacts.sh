#!/usr/bin/env bash
set -euo pipefail

: "${FELRAX_VERSION:?FELRAX_VERSION must be set}"

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
release_root="${repo_root}/target/felrax-release"
release_dir="${release_root}/${FELRAX_VERSION}"

rm -rf "${release_dir}"
mkdir -p "${release_dir}/npm" "${release_dir}/maven" "${release_dir}/desktop"

cp "${repo_root}"/target/felrax-dist/npm/*.tgz "${release_dir}/npm/"
cp -R "${repo_root}/android/build/repository/." "${release_dir}/maven/"
cp -R "${repo_root}/target/felrax-dist/desktop/." "${release_dir}/desktop/"

(
    cd "${release_dir}"
    find . -type f ! -name SHA256SUMS -print0 \
        | sort -z \
        | xargs -0 sha256sum > SHA256SUMS
)

tar -C "${release_root}" -czf \
    "${release_root}/felrax-sdk-${FELRAX_VERSION}.tar.gz" \
    "${FELRAX_VERSION}"

echo "Collected Felrax SDK ${FELRAX_VERSION} in ${release_dir}"
