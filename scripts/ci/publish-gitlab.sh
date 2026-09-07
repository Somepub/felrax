#!/usr/bin/env bash
set -euo pipefail

: "${CI_API_V4_URL:?CI_API_V4_URL must be set}"
: "${CI_PROJECT_ID:?CI_PROJECT_ID must be set}"
: "${CI_JOB_TOKEN:?CI_JOB_TOKEN must be set}"
: "${FELRAX_VERSION:?FELRAX_VERSION must be set}"

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
release_root="${repo_root}/target/felrax-release"
release_dir="${release_root}/${FELRAX_VERSION}"
npm_registry="${CI_API_V4_URL}/projects/${CI_PROJECT_ID}/packages/npm/"
maven_registry="${CI_API_V4_URL}/projects/${CI_PROJECT_ID}/packages/maven"
generic_registry="${CI_API_V4_URL}/projects/${CI_PROJECT_ID}/packages/generic"

shopt -s nullglob
npm_packages=("${release_dir}"/npm/*.tgz)
if [[ ${#npm_packages[@]} -gt 1 ]]; then
    echo "error: expected at most one optional npm package, found ${#npm_packages[@]}" >&2
    exit 1
fi
if [[ ${#npm_packages[@]} -eq 1 ]]; then
    npmrc="$(mktemp)"
    trap 'rm -f "${npmrc}"' EXIT
    npm_auth_path="${npm_registry#https:}"
    npm_auth_path="${npm_auth_path#http:}"
    printf '@felrax:registry=%s\n%s:_authToken=%s\n' \
        "${npm_registry}" "${npm_auth_path}" "${CI_JOB_TOKEN}" > "${npmrc}"
    NPM_CONFIG_USERCONFIG="${npmrc}" npm publish \
        "${npm_packages[0]}" \
        --registry "${npm_registry}"
fi

while IFS= read -r -d '' file; do
    relative="${file#"${release_dir}/maven/"}"
    curl --fail-with-body --silent --show-error \
        --request PUT \
        --header "JOB-TOKEN: ${CI_JOB_TOKEN}" \
        --upload-file "${file}" \
        "${maven_registry}/${relative}"
done < <(find "${release_dir}/maven" -type f -print0)

upload_generic() {
    local package_name="$1"
    local source="$2"
    local destination_name="$3"
    curl --fail-with-body --silent --show-error \
        --request PUT \
        --header "JOB-TOKEN: ${CI_JOB_TOKEN}" \
        --upload-file "${source}" \
        "${generic_registry}/${package_name}/${FELRAX_VERSION}/${destination_name}"
}

linux_dir="${release_dir}/desktop/x86_64-unknown-linux-gnu"
windows_dir="${release_dir}/desktop/x86_64-pc-windows-msvc"
upload_generic "felrax-desktop-sdk" \
    "${linux_dir}/full/libfelrax_desktop_sdk.so" \
    "felrax-desktop-sdk-linux-x86_64.so"
upload_generic "felrax-desktop-sdk" \
    "${windows_dir}/full/felrax_desktop_sdk.dll" \
    "felrax-desktop-sdk-windows-x86_64.dll"
upload_generic "felrax-desktop-sdk" \
    "${linux_dir}/full/felrax_sdk.h" \
    "felrax_sdk.h"

upload_generic "felrax-plugin-sdk" \
    "${linux_dir}/plugin/libfelrax_plugin_sdk.so" \
    "felrax-plugin-sdk-linux-x86_64.so"
upload_generic "felrax-plugin-sdk" \
    "${windows_dir}/plugin/felrax_plugin_sdk.dll" \
    "felrax-plugin-sdk-windows-x86_64.dll"
upload_generic "felrax-plugin-sdk" \
    "${linux_dir}/plugin/felrax_plugin_sdk.h" \
    "felrax_plugin_sdk.h"

for import_library in \
    "${windows_dir}/full/felrax_desktop_sdk.dll.lib" \
    "${windows_dir}/full/felrax_desktop_sdk.lib"; do
    if [[ -f "${import_library}" ]]; then
        upload_generic "felrax-desktop-sdk" \
            "${import_library}" \
            "felrax-desktop-sdk-windows-x86_64.lib"
        break
    fi
done

for import_library in \
    "${windows_dir}/plugin/felrax_plugin_sdk.dll.lib" \
    "${windows_dir}/plugin/felrax_plugin_sdk.lib"; do
    if [[ -f "${import_library}" ]]; then
        upload_generic "felrax-plugin-sdk" \
            "${import_library}" \
            "felrax-plugin-sdk-windows-x86_64.lib"
        break
    fi
done

bundle="${release_root}/felrax-sdk-${FELRAX_VERSION}.tar.gz"
upload_generic "felrax-sdk-bundle" "${bundle}" "$(basename "${bundle}")"

echo "Published Felrax SDK ${FELRAX_VERSION} to the GitLab Package Registry"
