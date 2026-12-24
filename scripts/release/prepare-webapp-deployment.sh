#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
felrax_app_path="${FELRAX_APP_PATH:-${repo_root}/../felrax.app}"
destination="${FELRAX_WEBAPP_DESTINATION:-${felrax_app_path}/public/webapp}"

if [[ ! -d "${felrax_app_path}" ]]; then
  printf 'Felrax app repository not found: %s\nSet FELRAX_APP_PATH to its location.\n' "${felrax_app_path}" >&2
  exit 1
fi

(cd "${repo_root}" && felrax-cli build wasm --fast --standalone)
(cd "${repo_root}/web/felrax-web" && npm ci && npm run build)

mkdir -p "${destination}"
cp -a "${repo_root}/web/felrax-web/dist/." "${destination}/"
printf 'Felrax web app prepared at %s\n' "${destination}"
