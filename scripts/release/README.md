# Felrax release notes

The Android SDK is distributed from the public binary-only repository
<https://github.com/Somepub/felrax-maven>. The Felrax source repository stays
private. Consumers use the anonymous Maven URL
`https://somepub.github.io/felrax-maven/` and the coordinate
`io.github.somepub:felrax-android-sdk:0.1.0-beta1` for the first release.
The six `-sources.jar` files contain the license and release notes, not source.

The public repository includes the proprietary `LICENSE`, third-party license
notices, AARs, POMs, Gradle metadata, checksums, and beta1 signatures. Review
the license terms and notices for each future release. Keep the release GPG
private key and revocation certificate outside this repository. Beta1 used
fingerprint `7FB8CE4ECA5BEB3FD419069D2A87362970BE841B`.

## Beta2 and later

1. Run `felrax release prepare 0.1.0-beta2`, review the changes, commit them,
   and create/push a matching `0.1.0-beta2` tag. The release command updates
   Cargo, npm, and Gradle versions together.
2. In the private Felrax repository, add GitHub Actions secret
   `FELRAX_ARTIFACTS_TOKEN`: a fine-grained GitHub token with **Contents:
   read/write** only for `Somepub/felrax-maven`. This is a publisher credential;
   consumers need no token. Also add `CARGO_REGISTRY_TOKEN` if Rust crate
   publishing is desired. Local `cargo login` does not configure GitHub Actions.
3. Manually run **Felrax SDK CI** on the release tag. Select
   `publish_maven_pages` only after reviewing the release. Select
   `publish_crates` only when every crate can package and build from registry
   dependencies. Merely pushing a tag builds artifacts but publishes neither.

The Maven publishing job refuses to overwrite an existing version, copies
the six modules to the public repository, updates Maven metadata, and deploys
GitHub Pages. Its third-party notice is generated from the Android Rust
dependency graph. The public Pages repository is appropriate for these early
betas, but GitHub Pages has size and bandwidth limits; revisit hosting if
distribution grows.

## Maven Central (optional later)

The local `prepare-maven-central.ps1` script builds, validates, signs, and
creates a Sonatype upload ZIP. It does **not** upload it. Publishing a
commercial SDK to Maven Central currently requires Publisher Pro, so do not
submit the ZIP under a noncommercial classification merely to bypass that
requirement. The Central Portal token previously pasted into chat should be
revoked and replaced before any future Central upload.
