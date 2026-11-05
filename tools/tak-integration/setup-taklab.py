#!/usr/bin/env python3
"""Create an isolated ICP taklab stack and issue the integration identities."""

import argparse
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path


ROOT = Path(__file__).resolve().parent
DEFAULT_TAKLAB = Path.home() / "dev/icp/icp-tak-gateway/tools/takserver"
IDENTITIES = (
    ("rustak-shared", "LAB_SHARED"),
    ("rustak-private", "LAB_PRIVATE"),
    ("rustak-isolated", "LAB_ISOLATED"),
    ("felrax-alpha", "LAB_SHARED LAB_PRIVATE"),
    ("felrax-bravo", "LAB_SHARED"),
)


def run(args, *, env, cwd=None, capture=False):
    result = subprocess.run(
        args,
        cwd=cwd,
        env=env,
        text=True,
        stdout=subprocess.PIPE if capture else None,
        stderr=subprocess.PIPE if capture else None,
        check=False,
    )
    if result.returncode:
        if capture:
            # Certificate tooling can print private material on its default path.
            # Only print a generic failure here; never forward captured output.
            command = " ".join(Path(part).name for part in args[:2])
            print(f"Command failed ({result.returncode}): {command}", file=sys.stderr)
        raise SystemExit(result.returncode or 1)
    return result


def assign_groups(identity, group_list, env, cwd):
    pem_name = f"{identity}.pem"
    flags = " ".join(f"-g {group}" for group in group_list.split())
    command = (
        "cd /opt/tak && timeout 120 java -jar utils/UserManager.jar "
        f"certmod {flags} certs/files/{pem_name}"
    )
    docker_command = ["docker", "compose", "exec", "-T", "takserver", "bash", "-lc", command]
    deadline = time.monotonic() + 600
    last_error = ""
    while time.monotonic() < deadline:
        result = subprocess.run(
            docker_command,
            cwd=cwd,
            env=env,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            check=False,
        )
        if result.returncode == 0:
            print(f"  {identity} registered")
            return
        last_error = result.stdout
        time.sleep(5)
    safe_tail = "\n".join(last_error.splitlines()[-8:])
    safe_tail = re.sub(r"-----BEGIN[\s\S]*?-----END [^-]+-----", "[private PEM removed]", safe_tail)
    raise SystemExit(f"TAK Server did not accept group assignment for {identity} before timeout:\n{safe_tail}")


def wait_for_takserver(env, cwd):
    print("Waiting for TAK Server health before issuing the test identities", flush=True)
    deadline = time.monotonic() + 600
    while time.monotonic() < deadline:
        result = subprocess.run(
            ["docker", "compose", "ps", "--all", "--format", "json"],
            cwd=cwd,
            env=env,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            check=False,
        )
        rows = []
        for line in result.stdout.splitlines():
            try:
                item = json.loads(line)
                rows.extend(item if isinstance(item, list) else [item])
            except ValueError:
                continue
        server = next((row for row in rows if row.get("Service") == "takserver"), None)
        if server and server.get("State") == "running" and server.get("Health") == "healthy":
            print("TAK Server is healthy", flush=True)
            return
        if server and server.get("State") == "exited":
            raise SystemExit("isolated TAK Server exited during startup; inspect its Compose logs")
        time.sleep(5)
    raise SystemExit("isolated TAK Server did not become healthy within 10 minutes")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--taklab", type=Path, default=DEFAULT_TAKLAB, help="ICP taklab checkout")
    parser.add_argument("--output", type=Path, default=Path("/tmp/felrax-tak-integration"), help="private output directory (kept outside the repo)")
    parser.add_argument("--project", default="felrax-tak-integration", help="isolated Docker Compose project name")
    parser.add_argument("--build", action="store_true", help="rebuild the official TAK Server images")
    parser.add_argument("--skip-up", action="store_true", help="use an already-started isolated taklab stack")
    args = parser.parse_args()

    taklab = args.taklab.expanduser().resolve()
    takctl = taklab / "takctl"
    compose = taklab / "docker-compose.yml"
    for required in (takctl, compose, taklab / ".env"):
        if not required.is_file():
            raise SystemExit(f"required taklab file is missing: {required}")
    dist_root = taklab / "dist"
    distributions = sorted(path for path in dist_root.iterdir() if path.is_dir()) if dist_root.is_dir() else []
    if not distributions:
        raise SystemExit(f"TAK Server distribution is not unpacked under {dist_root}")
    if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_-]*", args.project):
        raise SystemExit("Docker project name may contain only letters, digits, underscores and dashes")

    output = args.output.expanduser().resolve()
    output.mkdir(parents=True, exist_ok=True, mode=0o700)
    output.chmod(0o700)
    cert_root = output / "certs"
    cert_root.mkdir(mode=0o700, exist_ok=True)
    cert_root.chmod(0o700)
    env = os.environ.copy()
    env["COMPOSE_PROJECT_NAME"] = args.project
    env["COMPOSE_FILE"] = os.pathsep.join((str(compose), str(ROOT / "taklab-compose.override.yml")))
    env["TAK_DIST_DIR"] = str(distributions[-1])
    env["FELRAX_TAK_INTEGRATION_SCRIPT"] = str(ROOT / "takserver-start.sh")
    env["FELRAX_TAK_INTEGRATION_CORE_CONFIG"] = str(taklab / "CoreConfig.xml")

    if not args.skip_up:
        command = ["docker", "compose", "up", "-d"]
        if args.build:
            command.append("--build")
        print("Starting the isolated TAK Server lab; its data volumes are separate from the normal taklab project.")
        run(command, env=env, cwd=taklab)
        run(["docker", "compose", "ps"], env=env, cwd=taklab)
    wait_for_takserver(env, taklab)

    for identity, _ in IDENTITIES:
        pem_dir = cert_root / identity
        pem_dir.mkdir(mode=0o700, exist_ok=True)
        pem_dir.chmod(0o700)
        expected_files = (
            pem_dir / f"{identity}.pem",
            pem_dir / f"{identity}.key.pem",
            pem_dir / "ca.pem",
        )
        if all(path.is_file() and path.stat().st_size > 0 for path in expected_files):
            print(f"Reusing existing private test identity {identity}", flush=True)
            continue
        print(f"Issuing test identity {identity}")
        # --out avoids takctl's default behavior of printing a JSON block containing the private key.
        run(
            [str(takctl), "cert", "--name", identity, "--pem-dir", str(pem_dir), "--out", os.devnull],
            env=env,
            cwd=taklab,
            capture=True,
        )
        for path in pem_dir.iterdir():
            if path.is_file():
                path.chmod(0o600)

    print("Assigning certificate identities to isolated server ACL groups")
    for identity, group_list in IDENTITIES:
        assign_groups(identity, group_list, env, taklab)

    config = f'''[server]
host = "127.0.0.1"
cot_port = 18089
api_port = 18443
tls_server_name = "takserver"
ca_certificate_pem = "certs/rustak-shared/ca.pem"

settle_seconds = 3

[[devices]]
name = "felrax-alpha"
client_certificate_pem = "certs/felrax-alpha/felrax-alpha.pem"
client_private_key_pem = "certs/felrax-alpha/felrax-alpha.key.pem"
inbound_groups = ["LAB_SHARED", "LAB_PRIVATE"]

[[devices]]
name = "felrax-bravo"
client_certificate_pem = "certs/felrax-bravo/felrax-bravo.pem"
client_private_key_pem = "certs/felrax-bravo/felrax-bravo.key.pem"
inbound_groups = ["LAB_SHARED"]

[[sources]]
name = "rustak-shared"
group = "LAB_SHARED"
client_certificate_pem = "certs/rustak-shared/rustak-shared.pem"
client_private_key_pem = "certs/rustak-shared/rustak-shared.key.pem"

[[sources]]
name = "rustak-private"
group = "LAB_PRIVATE"
client_certificate_pem = "certs/rustak-private/rustak-private.pem"
client_private_key_pem = "certs/rustak-private/rustak-private.key.pem"

[[sources]]
name = "rustak-isolated"
group = "LAB_ISOLATED"
client_certificate_pem = "certs/rustak-isolated/rustak-isolated.pem"
client_private_key_pem = "certs/rustak-isolated/rustak-isolated.key.pem"
'''
    config_path = output / "config.toml"
    config_path.write_text(config, encoding="utf-8")
    config_path.chmod(0o600)
    print(f"Wrote private test configuration to {config_path}")
    print("The stack is running with its own Compose project. Keep certs and config private.")
    print("Run the harness with:")
    print(f"  cargo run --manifest-path {ROOT / 'Cargo.toml'} -- --config {config_path}")


if __name__ == "__main__":
    main()
