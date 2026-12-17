#!/usr/bin/env bash
set -euo pipefail

usage() {
    echo "usage: $0 PRODUCTS_DIR" >&2
    exit 2
}

[[ $# -eq 1 && -d "$1" ]] || usage

: "${LINUX_SIGNING_PRIVATE_KEY:?set LINUX_SIGNING_PRIVATE_KEY}"
: "${LINUX_SIGNING_PASSPHRASE:?set LINUX_SIGNING_PASSPHRASE}"
: "${LINUX_SIGNING_KEY_FINGERPRINT:?set LINUX_SIGNING_KEY_FINGERPRINT}"

products_dir="$(cd "$1" && pwd)"
work_dir="$(mktemp -d)"
trap 'rm -rf "$work_dir"' EXIT

export GNUPGHOME="${work_dir}/gnupg"
mkdir -m 0700 "$GNUPGHOME"

printf '%s\n' "$LINUX_SIGNING_PRIVATE_KEY" \
    | gpg --batch --import

fingerprint="${LINUX_SIGNING_KEY_FINGERPRINT//[[:space:]]/}"
if [[ ! "$fingerprint" =~ ^[[:xdigit:]]{40,64}$ ]]; then
    echo "LINUX_SIGNING_KEY_FINGERPRINT must be a full OpenPGP fingerprint." >&2
    exit 1
fi
fingerprint="${fingerprint^^}"

secret_fingerprint="$(gpg --batch --with-colons --list-secret-keys "$fingerprint" \
    | awk -F: '$1 == "fpr" { print toupper($10); exit }')"
if [[ "$secret_fingerprint" != "$fingerprint" ]]; then
    echo "The imported private key does not match LINUX_SIGNING_KEY_FINGERPRINT." >&2
    exit 1
fi

public_key="${products_dir}/FELRAX-LINUX-RELEASE-KEY.asc"
gpg --batch --armor --export "$fingerprint" > "$public_key"
[[ -s "$public_key" ]] || { echo "Failed to export the Linux release public key." >&2; exit 1; }

mapfile -t rpm_files < <(find "$products_dir" -maxdepth 1 -type f -name '*.rpm' -print | sort)
if (( ${#rpm_files[@]} > 0 )); then
    command -v rpmsign >/dev/null || {
        echo "rpmsign is required to sign the Linux RPM package." >&2
        exit 1
    }

    rpm_home="${work_dir}/rpm-home"
    mkdir -m 0700 "$rpm_home"
    gpg_wrapper="${work_dir}/gpg-for-rpm"
    cat > "$gpg_wrapper" <<'WRAPPER'
#!/usr/bin/env bash
exec /usr/bin/gpg --batch --yes --pinentry-mode loopback --passphrase-fd 3 "$@" \
    3< <(printf '%s\n' "${LINUX_SIGNING_PASSPHRASE}")
WRAPPER
    chmod 0700 "$gpg_wrapper"

    cat > "${rpm_home}/.rpmmacros" <<EOF
%__gpg ${gpg_wrapper}
%_gpg_path ${GNUPGHOME}
%_gpg_name ${fingerprint}
%_openpgp_sign_id ${fingerprint}
EOF

    for rpm_file in "${rpm_files[@]}"; do
        HOME="$rpm_home" rpmsign --addsign "$rpm_file"
    done
    rpm --import "$public_key"
    for rpm_file in "${rpm_files[@]}"; do
        rpm --checksig --verbose "$rpm_file"
    done
fi

mapfile -t release_files < <(
    find "$products_dir" -maxdepth 1 -type f \
        \( -name '*.deb' -o -name '*.rpm' -o -name '*.pkg.tar.zst' -o -name '*.tar.gz' -o -name '*.so' -o -name 'felrax_sdk.h' \) \
        -printf '%f\n' | sort
)
if (( ${#release_files[@]} == 0 )); then
    echo "No Linux release products found in ${products_dir}." >&2
    exit 1
fi

(
    cd "$products_dir"
    sha256sum "${release_files[@]}" > SHA256SUMS
)

gpg --batch --yes --pinentry-mode loopback --passphrase-fd 3 \
    --local-user "$fingerprint" --armor --detach-sign \
    --output "${products_dir}/SHA256SUMS.asc" "${products_dir}/SHA256SUMS" \
    3< <(printf '%s\n' "$LINUX_SIGNING_PASSPHRASE")

gpg --batch --verify "${products_dir}/SHA256SUMS.asc" "${products_dir}/SHA256SUMS"
(
    cd "$products_dir"
    sha256sum --check SHA256SUMS
)
