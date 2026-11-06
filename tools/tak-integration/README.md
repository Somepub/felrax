# Felrax TAK integration rig

This is a standalone end-to-end harness for the native Felrax TAK connector. It
runs two separate Felrax runtimes in one process, each with its own profile,
certificate, map, dispatcher, and `TakServerManager`. RusTAK provides the
independent CoT client. The server is the official TAK Server Compose rig used
by `icp-tak-gateway`.

The harness configures Felrax's IN/OUT group selections and tests server ACL
group routing with real CoT messages.
TAK Server ACL groups are attached to certificate identities and determine
which authenticated connections share data. CoT's `<__group>` element is team
metadata; it is not the server's access control list.

## Scenarios

The generated setup provisions five unique client certificates:

| Identity | TAK Server ACL groups |
| --- | --- |
| `felrax-alpha` | `LAB_SHARED`, `LAB_PRIVATE` |
| `felrax-bravo` | `LAB_SHARED` |
| `rustak-shared` | `LAB_SHARED` |
| `rustak-private` | `LAB_PRIVATE` |
| `rustak-isolated` | `LAB_ISOLATED` |

The runner performs these checks against the real TAK Server:

1. RusTAK sends on `LAB_SHARED`; both Felrax instances receive the marker.
2. RusTAK sends on `LAB_PRIVATE`; only Felrax Alpha receives it.
3. RusTAK sends on `LAB_ISOLATED`; neither Felrax instance receives it.
4. Felrax Alpha sends through its actual TAK transport on `LAB_SHARED`; Felrax
   Bravo receives the event through TAK Server.

Each marker uses a fresh UID. The runner observes the map objects produced by
the actual Felrax CoT parser and dispatcher, and also checks connection, group
API, and outbound-write status. A timeout or unexpected recipient fails the
run.

This matrix verifies certificate ACL membership and message routing. It does
not claim that turning a connected device's IN toggle off blocks delivery: I
tried that against the TAK 5.8 lab and the message still reached Alpha, so that
behavior remains a separate issue to investigate.

## Start an isolated lab

The helper reuses the local official TAK distribution and ICP taklab Compose
file, but gives the test server a unique Compose project, volumes, network,
container names, and host ports (`18089` CoT and `8443`/`18443` Marti API).
Port `8443` matches Felrax's default API port; `18443` remains available for
the integration harness. It does not
change the normal taklab `.env` or use the separate `/home/mkingsepp/dev/tak-server`
instance. Keep the generated certificates outside the repository.

```sh
python3 tools/tak-integration/setup-taklab.py \
  --taklab /home/mkingsepp/dev/icp/icp-tak-gateway/tools/takserver \
  --output /tmp/felrax-tak-integration
```

Add `--build` if the official TAK Server Docker images need to be built. The
first build can take 10–20 minutes. The official distribution must already be
downloaded and unpacked in the taklab checkout. Setup creates and registers the
test identities before any client connects, which matters when the server
caches certificate group membership.

The output directory is mode `0700`; generated PEM files and the TOML config
are mode `0600`. `takctl cert` is invoked with an output file so it never
prints its private-key JSON block to the terminal.

## Run the scenarios

```sh
cargo run --quiet --manifest-path tools/tak-integration/Cargo.toml -- \
  --config /tmp/felrax-tak-integration/config.toml
```

The CLI prints each check with expected and received devices, then ends with
`RESULT: PASS (5/5 checks)`. On a failure it prints `RESULT: FAIL`, explains the
failed check, and exits nonzero. Use `--timeout-seconds 45` for slower machines.
The optional `--keep-data` flag copies temporary Felrax profiles to the ignored
`tools/tak-integration/private/last-run/` directory for debugging.

## Stop the isolated server

Run Compose with the same project and override file. This keeps its test
database and certificates for the next run:

```sh
cd /home/mkingsepp/dev/icp/icp-tak-gateway/tools/takserver
COMPOSE_PROJECT_NAME=felrax-tak-integration \
COMPOSE_FILE="$PWD/docker-compose.yml:/home/mkingsepp/dev/felrax/tools/tak-integration/taklab-compose.override.yml" \
TAK_DIST_DIR="$PWD/dist/takserver-docker-hardened-5.8-RELEASE-75" \
FELRAX_TAK_INTEGRATION_CORE_CONFIG="$PWD/CoreConfig.xml" \
FELRAX_TAK_INTEGRATION_SCRIPT=/home/mkingsepp/dev/felrax/tools/tak-integration/takserver-start.sh \
docker compose down
```

To reset only this isolated lab and delete its server-side database and
certificate volumes, add `-v` to that `docker compose down` command. Do not use
`takctl reset` for this harness: the helper deliberately keeps the standard
taklab project separate.

## Use another TAK Server

Create a TOML file shaped like [`config.example.toml`](config.example.toml),
provision certificates with ACL membership matching the scenario table, then
set the server host, CoT/API ports, TLS name, and PEM paths. The required shape
has at least one shared group, one group assigned to exactly one Felrax device,
and one server group assigned to no Felrax device.

RusTAK is used as its upstream CoT/TLS client library; its public API exposes
TLS send and receive workers and CoT builders. The harness uses its mTLS TLS
sender and CoT builders for the independent test clients.
