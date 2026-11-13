#!/usr/bin/env bash
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "${script_dir}/../.." && pwd)"
crate_dir="${script_dir}"

profile="wasm-release"
run_wasm_opt=0
bundle_js=1
browser_target="chrome74"
esbuild_version="0.28.2"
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
        --no-bundle)
            bundle_js=0
            ;;
        --standalone)
            out_dir_name="pkg-browser"
            bundle_js=0
            ;;
        *)
            echo "usage: $(basename "$0") [--fast] [--opt] [--no-bundle] [--standalone]" >&2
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

bindgen_js="${crate_dir}/${out_dir_name}/felrax_wasm_sdk.js"
bindgen_dts="${crate_dir}/${out_dir_name}/felrax_wasm_sdk.d.ts"

resolve_esbuild() {
    if command -v esbuild >/dev/null 2>&1; then
        esbuild_cmd=(esbuild)
        return 0
    fi
    if npx --no-install esbuild --version >/dev/null 2>&1; then
        esbuild_cmd=(npx --no-install esbuild)
        return 0
    fi
    if npx --yes "esbuild@${esbuild_version}" --version >/dev/null 2>&1; then
        esbuild_cmd=(npx --yes "esbuild@${esbuild_version}")
        return 0
    fi
    return 1
}

if [[ "${bundle_js}" == "1" ]]; then
    if ! resolve_esbuild; then
        echo "error: esbuild is required to emit a single JS file." >&2
        echo "       install it (npm i -g esbuild), make it reachable to npx," >&2
        echo "       or rerun with --no-bundle to keep pkg/snippets/ and felrax-plugin.js separate." >&2
        exit 1
    fi

    out_dir="${crate_dir}/${out_dir_name}"
    echo "==> bundling glue + snippets + felrax-plugin.js into one file (target=${browser_target})"

    mv "${bindgen_js}" "${out_dir}/__glue.js"
    sed 's#\./pkg/felrax_wasm_sdk\.js#./__glue.js#' \
        "${crate_dir}/felrax-plugin.js" > "${out_dir}/__plugin.js"
    cat > "${out_dir}/__entry.js" <<'ENTRY'
export { default } from "./__glue.js";
export * from "./__glue.js";
export { FelraxPlugin } from "./__plugin.js";
ENTRY

    "${esbuild_cmd[@]}" "${out_dir}/__entry.js" \
        --bundle \
        --format=esm \
        --platform=browser \
        --target="${browser_target}" \
        --log-level=warning \
        --outfile="${bindgen_js}"

    rm -f "${out_dir}/__glue.js" "${out_dir}/__plugin.js" "${out_dir}/__entry.js"
    rm -rf "${out_dir}/snippets"

    cat "${crate_dir}/felrax-plugin.d.ts" >> "${bindgen_dts}"

    if [[ -d "${out_dir}/snippets" ]]; then
        echo "warning: snippets/ could not be removed after bundling; retaining it for the generated imports" >&2
    fi
fi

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
