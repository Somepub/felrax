# Felrax local release workflow

Felrax builds locally by default. No repository URL, credentials, or Cargo
registry configuration is stored in this source tree.

## Build locally

```bash
felrax build android --release --full
felrax build desktop --release
```

Android artifacts are written to `android/build/repository`. Desktop artifacts
are staged under `target/felrax-dist/desktop/<target>/full`.

Create the combined release bundle with:

```bash
python3 scripts/release/package-sdk-zip.py
```

The bundle contains the local Maven repository, the staged native Desktop SDK,
and the packaged Tauri plugin crate. Use `--platform` when only one desktop
target is available. Supported targets are `x86_64-unknown-linux-gnu`,
`aarch64-unknown-linux-gnu`, `x86_64-pc-windows-gnu`,
`x86_64-pc-windows-msvc`, and `aarch64-pc-windows-msvc`.

## Publish Maven artifacts

Supply the hosted Maven repository explicitly. The command builds the local
Android and Desktop artifacts, assembles the release bundle, and uploads the
Maven files plus the Desktop SDK ZIP:

```bash
felrax release publish maven \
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
felrax release publish cargo \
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

## CI

CI publication is intentionally disabled for now. Publishing is a local,
explicit `felrax release publish` action.
