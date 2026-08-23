#!/usr/bin/env bash
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "${script_dir}/../.." && pwd)"
crate_dir="${script_dir}"

profile="wasm-release"
run_wasm_opt=0
out_dir_name="pkg"
cargo_features=()

while [[ $# -gt 0 ]]; do
    case "$1" in
        --fast|--dev)
            profile="wasm-dev"
            ;;
        --opt)
            run_wasm_opt=1
            ;;
        *)
            echo "usage: $(basename "$0") [--fast] [--opt]" >&2
            exit 2
            ;;
    esac
    shift
done

feature_args=()
if [[ ${#cargo_features[@]} -gt 0 ]]; then
    feature_args=(--features "$(IFS=,; echo "${cargo_features[*]}")")
fi

cd "${repo_root}"

echo "==> building felrax-wasm-sdk for wasm32-unknown-unknown (${profile}, out=${out_dir_name})"
cargo build -p felrax-wasm-sdk --target wasm32-unknown-unknown --profile "${profile}" "${feature_args[@]+"${feature_args[@]}"}"

wasm_file="${repo_root}/target/wasm32-unknown-unknown/${profile}/felrax_wasm_sdk.wasm"
if [[ ! -f "${wasm_file}" ]]; then
    echo "error: expected build output not found at ${wasm_file}" >&2
    exit 1
fi

locked_version="$(grep -A2 '^name = "wasm-bindgen"$' "${repo_root}/Cargo.lock" | grep '^version' | head -1 | sed -E 's/version = "([^"]+)"/\1/')"
if [[ -z "${locked_version}" ]]; then
    echo "error: could not find wasm-bindgen's locked version in Cargo.lock" >&2
    exit 1
fi

installed_version=""
if command -v wasm-bindgen >/dev/null 2>&1; then
    installed_version="$(wasm-bindgen --version | awk '{print $2}')"
fi

if [[ "${installed_version}" != "${locked_version}" ]]; then
    echo "==> installing wasm-bindgen-cli ${locked_version} (found '${installed_version:-none}', need exact match with Cargo.lock)"
    cargo install wasm-bindgen-cli --version "${locked_version}" --locked
fi

echo "==> running wasm-bindgen (target=web)"
rm -rf "${crate_dir}/${out_dir_name}"
wasm-bindgen "${wasm_file}" \
    --target web \
    --out-dir "${crate_dir}/${out_dir_name}" \
    --out-name felrax_wasm_sdk \
    --remove-name-section \
    --remove-producers-section

bindgen_wasm="${crate_dir}/${out_dir_name}/felrax_wasm_sdk_bg.wasm"

if [[ "${run_wasm_opt}" == "1" ]]; then
    if command -v wasm-opt >/dev/null 2>&1; then
        echo "==> running wasm-opt -Oz ($(du -h "${bindgen_wasm}" | cut -f1) input; expect 10+ minutes)"
        wasm-opt -Oz "${bindgen_wasm}" -o "${bindgen_wasm}.opt"
        mv "${bindgen_wasm}.opt" "${bindgen_wasm}"
    else
        echo "==> wasm-opt not found on PATH; skipping (npm i -g binaryen, or cargo binstall wasm-opt)"
    fi
fi

echo "==> done: ${crate_dir}/${out_dir_name} ($(du -h "${bindgen_wasm}" | cut -f1))"
