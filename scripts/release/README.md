# Felrax local release workflow

Felrax builds locally by default. No repository URL, credentials, or Cargo
registry configuration is stored in this source tree.

## Build locally

```bash
felrax-cli build android --release --full
felrax-cli build desktop --release
```

Android artifacts are written to `android/build/repository`. Desktop artifacts
are staged under `target/felrax-dist/desktop/<target>`.

Create the combined release bundle with:

```bash
python3 scripts/release/package-sdk-zip.py
```

The bundle contains the local Maven repository, the staged native Desktop SDK,
and the packaged Tauri plugin crate. Use `--platform` when only one desktop
target is available. Supported targets are `x86_64-unknown-linux-gnu`,
`aarch64-unknown-linux-gnu`, `x86_64-pc-windows-gnu`,
`x86_64-pc-windows-msvc`, and `aarch64-pc-windows-msvc`.

On Arch Linux or CachyOS, build the local pacman package as your normal user:

```bash
felrax-cli build desktop-products --linux
sudo pacman -U target/desktop-products/felrax-*-linux-*.pkg.tar.zst
```

This requires `makepkg` from `base-devel`. The Linux product builder creates
`.deb` and `.rpm` files when `dpkg-deb` and `rpmbuild` are installed, and always
creates a standalone `.tar.gz`. The desktop SDK shared library is for embedding
Felrax in another application; the standalone desktop package uses the
`felrax-desktop` executable.

## Publish Maven artifacts

Supply the hosted Maven repository explicitly. The command builds the local
Android and Desktop artifacts, assembles the release bundle, and uploads the
Maven files plus the Desktop SDK ZIP:

```bash
felrax-cli release publish maven \
  --repository-url "$FELRAX_REPOSITORY_URL" \
  --username "$FELRAX_REPOSITORY_USERNAME" \
  --password "$FELRAX_REPOSITORY_PASSWORD"
```

Instead of username/password, use `--token` for a bearer token. Credentials
can also be supplied through `FELRAX_REPOSITORY_USERNAME`,
`FELRAX_REPOSITORY_PASSWORD`, and `FELRAX_REPOSITORY_TOKEN`.

Use `--skip-build` when the local artifacts already exist and `--dry-run` to
list the exact uploads without sending them.

## Publish the Tauri plugin

Supply the Cargo registry index URL and a Cargo registry token separately:

```bash
felrax-cli release publish cargo \
  --repository-url "$FELRAX_CARGO_INDEX_URL" \
  --token "$FELRAX_REPOSITORY_TOKEN"
```

The command builds and stages the local Desktop SDK first so Cargo can verify
the plugin package without contacting any SDK repository. `--allow-dirty` is
available when publishing from uncommitted local changes.

Consumers must stage the matching native SDK for their target before compiling
the plugin. The plugin package contains no repository URL and does not download
the SDK. In the companion build this is handled by the asset preparation step,
which places the library under `assets/common/felrax/lib/<target>/`.

## GitHub Actions desktop and Android releases

The `Felrax release artifacts` workflow builds Linux `.deb`, `.rpm`, Arch Linux
`.pkg.tar.zst`, and `.tar.gz` products, a Windows installer, and a signed Android
APK and AAB. The signed AAB stays in the `felrax-google-play-<version>` Actions
artifact for manual Google Play submission. The public release lists installers
and SDKs in two download tables above the generated changelog. Reruns replace
the tables and keep the text below them. Arch builds omit the separate debug package. Linux tagged releases include a GPG-signed checksum manifest, a
public release key, and a GPG signature embedded in the RPM. When the Windows
installer is unsigned, the download table also links to the signed Microsoft
Store distribution. The workflow packages the WASM SDK as a ZIP with generated
bindings, the compiled WASM module and its JavaScript API.
After a successful GitHub release on tag push, the workflow uses npm trusted
publishing for `@felrax/wasm-sdk-web`. Beta and RC tags publish to `next` and
stable tags publish to `latest`. Existing npm versions are skipped. A manual
run without inputs only builds artifacts. Use `npm_release_tag` to retry npm
publishing for an existing prerelease without rebuilding the apps.

GitHub Releases provide one SDK archive per platform. The desktop ZIPs
(`felrax-<version>-linux-sdk.zip` and `felrax-<version>-windows-sdk.zip`)
contain the plugin and embed library, matching C header, VERSION and licenses.
The Windows archive also includes the MSVC import library.

Extract `felrax-<version>-android-sdk.zip` and add its `maven/` directory as a
Gradle Maven repository. Use `ee.felrax:felrax-android-plugin-api:<version>`
for plugins or `ee.felrax:felrax-android-sdk:<version>` for embedding. All six
native SDK modules are included. The optional WebView SDK is excluded.

Running the workflow manually uploads
products as workflow artifacts; creating a matching version tag publishes the public assets
to a GitHub Release. A manual dispatch can produce unsigned Linux artifacts when
the GPG secrets are not configured; every version tag requires Linux signing.
Beta and RC tags create GitHub prereleases. Product builds do not run on
ordinary branch pushes.

Use `0.1.0-beta1` tags from a commit on a `beta/*` branch and `0.1.0-rc1`
tags from a commit on an `rc/*` branch. Stable tags such as `0.1.0` must point
to `main`. The tag must match `workspace.package.version` in `Cargo.toml`.
PRs to `main` require Linux metadata, Rust dependency audit, WASM and Linux
checks. Add release notes in `scripts/release/notes/<version>.md` before merging.
The first publication inserts them between the tables and generated changelog.
After merging, tag the merged commit on `main` and push the matching version
tag to start the full cross-platform checks and publication.

Configure these GitHub repository secrets for Android signing:

- `ANDROID_KEYSTORE_BASE64`: base64 encoding of the long lived release JKS.
- `ANDROID_KEYSTORE_PASSWORD`
- `ANDROID_KEY_ALIAS`
- `ANDROID_KEY_PASSWORD`

The Android signing key must remain the same for app updates. Store a secure
backup outside GitHub.

Configure these GitHub repository secrets for Linux release signing:

- `LINUX_SIGNING_PRIVATE_KEY`: armored export of the dedicated GPG private key.
- `LINUX_SIGNING_PASSPHRASE`: passphrase protecting that private key.

Configure this repository variable with the full key fingerprint:

- `LINUX_SIGNING_KEY_FINGERPRINT`

Create a dedicated release key locally and keep its private-key backup offline:

```bash
gpg --quick-generate-key "Felrax Linux Release <releases@felrax.app>" rsa4096 sign 2y
fingerprint="$(gpg --list-secret-keys --with-colons releases@felrax.app | awk -F: '$1 == "fpr" { print $10; exit }')"
gpg --armor --export-secret-keys "$fingerprint" > "$HOME/felrax-linux-release-private.asc"
chmod 600 "$HOME/felrax-linux-release-private.asc"
gpg --armor --export "$fingerprint" > "$HOME/FELRAX-LINUX-RELEASE-KEY.asc"
```

Paste the private-key file contents into `LINUX_SIGNING_PRIVATE_KEY`, enter the
passphrase in `LINUX_SIGNING_PASSPHRASE`, and set the fingerprint as the
`LINUX_SIGNING_KEY_FINGERPRINT` repository variable. Never commit the private
key or its backup. Each tagged release contains `SHA256SUMS`, its detached
`SHA256SUMS.asc` signature, and `FELRAX-LINUX-RELEASE-KEY.asc`. Users verify
those downloads with:

```bash
gpg --import FELRAX-LINUX-RELEASE-KEY.asc
gpg --verify SHA256SUMS.asc SHA256SUMS
sha256sum --check SHA256SUMS
```

Publish the full public-key fingerprint separately on `felrax.app` so users
can check the release key's identity independently of the GitHub release.

To check the RPM's embedded signature after importing the same public key into
the RPM keyring, run `rpm --checksig felrax-*.rpm`. A future APT repository
would need signed repository metadata; the current GitHub Release downloads
use the signed checksum manifest for `.deb` and `.tar.gz` verification.

To enable Windows signing, configure these repository secrets:

- `AZURE_TENANT_ID`
- `AZURE_CLIENT_ID`
- `AZURE_CLIENT_SECRET`

Configure these repository variables with the Azure Artifact Signing resource
names:

- `AZURE_ARTIFACT_SIGNING_ENDPOINT`
- `AZURE_SIGNING_ACCOUNT`
- `AZURE_CERTIFICATE_PROFILE`

When Azure signing is configured, the workflow signs both the Felrax executable
and installer. With all six settings absent, GitHub releases including stable
tags use an installer marked `unsigned`. Partial configuration or a failed
signing step stops the Windows build.
