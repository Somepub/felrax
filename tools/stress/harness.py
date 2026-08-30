from __future__ import annotations

import argparse
import json
import os
import platform
import shlex
import shutil
import signal
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path


def command_exists(command: str) -> bool:
    return shutil.which(command) is not None


def felrax_command(args: argparse.Namespace) -> list[str]:
    if args.felrax_command:
        return shlex.split(args.felrax_command)
    local = Path(args.workspace) / "target" / "debug" / ("felrax.exe" if os.name == "nt" else "felrax")
    if local.is_file():
        return [str(local)]
    if command_exists("felrax"):
        return ["felrax"]
    return ["cargo", "run", "-p", "felrax", "--offline", "--"]


def desktop_command(args: argparse.Namespace) -> list[str]:
    if not args.felrax_command:
        return ["cargo", "run", "-p", "felrax-desktop", "--features", "stress-visual", "--offline", "--"]
    return felrax_command(args) + ["start"]


def run_headless(args: argparse.Namespace, report_path: Path, fixture_dir: Path) -> tuple[int, str]:
    command = felrax_command(args)
    command.extend(["test", "--headless", "--json", str(report_path), "--fixture", str(fixture_dir)])
    command.extend(["--mode", args.visual_mode])
    fixture_objects = args.visual_objects if args.visual_mode == "cache" else 0
    command.extend(["--fixture-objects", str(fixture_objects)])
    message_count = args.messages or str(args.visual_objects)
    command.extend(["--messages", message_count, "--object-rates", args.object_rates])
    command.extend(["--camera-steps", str(args.camera_steps)])
    command.extend(["--duration-ms", str(args.duration_ms)])
    if args.seed is not None:
        command.extend(["--seed", str(args.seed)])
    print(f"Running headless {args.visual_mode} checks ({args.visual_objects} objects)...", flush=True)
    completed = subprocess.run(
        command,
        cwd=args.workspace,
        env=os.environ | {"FELRAX_WORKSPACE": str(args.workspace)},
        text=True,
        capture_output=True,
    )
    log = completed.stdout + completed.stderr
    (report_path.parent / "headless.log").write_text(log, encoding="utf-8")
    print(
        f"Headless stress mode={args.visual_mode} exit={completed.returncode}; "
        f"log={report_path.parent / 'headless.log'}",
        flush=True,
    )
    return completed.returncode, log


def run_streamed(
    command: list[str],
    cwd: Path,
    env: dict[str, str],
    log_path: Path,
    label: str,
) -> int:
    started = time.monotonic()
    with log_path.open("w", encoding="utf-8") as log_file:
        process = subprocess.Popen(
            command,
            cwd=cwd,
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            bufsize=1,
        )
        assert process.stdout is not None
        for line in process.stdout:
            log_file.write(line)
            log_file.flush()
            stripped = line.strip()
            if stripped and (
                label == "android"
                or any(token in stripped for token in ("Compiling", "Finished", "Felrax test", "Visual stress", "BUILD", "Task :", "%"))
            ):
                elapsed = time.monotonic() - started
                print(f"[{label} +{elapsed:5.1f}s] {stripped}", flush=True)
        return_code = process.wait()
    if return_code == 0:
        print(f"{label.capitalize()} build/test complete in {time.monotonic() - started:.1f}s", flush=True)
    else:
        print(f"{label.capitalize()} failed after {time.monotonic() - started:.1f}s; see {log_path}", file=sys.stderr, flush=True)
    return return_code


def terminate_process(process: subprocess.Popen[str]) -> None:
    if process.poll() is not None:
        return
    if os.name == "nt":
        subprocess.run(
            ["taskkill", "/PID", str(process.pid), "/T", "/F"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            check=False,
        )
    else:
        try:
            os.killpg(process.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass


def desktop_process_running() -> bool:
    if os.name == "nt":
        result = subprocess.run(
            ["tasklist", "/FI", "IMAGENAME eq felrax-desktop.exe", "/FO", "CSV", "/NH"],
            capture_output=True,
            text=True,
            check=False,
        )
        return '"felrax-desktop.exe"' in result.stdout
    result = subprocess.run(
        ["pgrep", "-f", "target/(debug|release)/felrax-desktop"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        check=False,
    )
    return result.returncode == 0


def start_desktop(args: argparse.Namespace, artifact_dir: Path, data_dir: Path):
    log_path = artifact_dir / "desktop.log"
    output = log_path.open("w", encoding="utf-8")
    print(f"Starting isolated desktop sandbox; log: {log_path}", flush=True)
    command = desktop_command(args)
    environment = os.environ | {
        "FELRAX_WORKSPACE": str(args.workspace),
        "FELRAX_STRESS_VISUAL_OBJECTS": str(args.visual_objects),
        "FELRAX_STRESS_VISUAL_MODE": args.visual_mode,
        "FELRAX_STRESS_VISUAL_SEED": str(args.seed or 0x5EED),
        "FELRAX_STRESS_VISUAL_DONE_FILE": str(artifact_dir / "visual-workload.done"),
    }
    if args.sandbox:
        environment.update({
            "FELRAX_DATA_DIR": str(data_dir),
            "FELRAX_STRESS_SANDBOX": "1",
            "FELRAX_IPC_NAMESPACE": f"stress-{data_dir.name}",
        })
    elif desktop_process_running():
        raise RuntimeError("a real Felrax Desktop instance is already running; stop it before running an unsandboxed test")
    process = subprocess.Popen(
        command,
        cwd=args.workspace,
        env=environment,
        stdout=output,
        stderr=subprocess.STDOUT,
        start_new_session=os.name != "nt",
        text=True,
    )
    deadline = time.monotonic() + args.startup_timeout
    ready = False
    reported_offset = 0
    while time.monotonic() < deadline:
        if process.poll() is not None:
            break
        log_text = log_path.read_text(encoding="utf-8", errors="replace") if log_path.is_file() else ""
        new_log = log_text[reported_offset:]
        reported_offset = len(log_text)
        for line in new_log.splitlines():
            stripped = line.strip()
            if stripped and any(token in stripped for token in ("Compiling", "Finished", "Visual stress", "UI initialized", "error")):
                print(f"[desktop] {stripped}", flush=True)
        if "UI initialized" in log_text or desktop_process_running():
            ready = True
            break
        time.sleep(0.25)
    if ready:
        print("Desktop sandbox process is running; visual workload is active.", flush=True)
    else:
        detail = log_path.read_text(encoding="utf-8", errors="replace")[-1200:]
        if process.poll() is not None:
            detail = f"process exited with code {process.returncode}\n{detail}"
        print(
            f"Desktop sandbox did not initialize within {args.startup_timeout:.0f}s. "
            f"See {log_path}.\n{detail}",
            file=sys.stderr,
            flush=True,
        )
    return process, output, log_path, ready


def adb(args: list[str], capture: bool = True) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        ["adb", *args],
        text=True,
        capture_output=capture,
        check=False,
    )


def emulator_executable() -> str | None:
    candidates = []
    if command_exists("emulator"):
        candidates.append(shutil.which("emulator"))
    for root_name in ("ANDROID_HOME", "ANDROID_SDK_ROOT"):
        root = os.environ.get(root_name)
        if root:
            candidates.append(str(Path(root) / "emulator" / ("emulator.exe" if os.name == "nt" else "emulator")))
    local_app_data = os.environ.get("LOCALAPPDATA")
    if local_app_data:
        candidates.append(str(Path(local_app_data) / "Android" / "Sdk" / "emulator" / "emulator.exe"))
    return next((path for path in candidates if path and Path(path).is_file()), None)


def wait_for_emulator_boot(serial: str, timeout: float) -> None:
    os.environ["ANDROID_SERIAL"] = serial
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        boot = adb(["shell", "getprop", "sys.boot_completed"])
        if boot.returncode == 0 and boot.stdout.strip() == "1":
            print("Android emulator boot completed", flush=True)
            return
        time.sleep(2)
    raise RuntimeError(f"Android emulator {serial} connected but did not finish booting")


def ensure_android_target(args: argparse.Namespace, artifact_dir: Path) -> subprocess.Popen[str] | None:
    if not args.android_sandbox:
        devices = adb(["devices"]).stdout.splitlines()
        physical_serial = next(
            (
                line.split("\t", 1)[0]
                for line in devices
                if "\tdevice" in line and not line.startswith("emulator-")
            ),
            None,
        )
        if physical_serial is None:
            raise RuntimeError("no physical Android device is available; omit --emulator only when a device is connected")
        os.environ["ANDROID_SERIAL"] = physical_serial
        print(f"Using physical Android device serial={physical_serial}", flush=True)
        return None

    devices = adb(["devices"]).stdout.splitlines()
    emulator_serial = next(
        (line.split("\t", 1)[0] for line in devices if line.startswith("emulator-") and "\tdevice" in line),
        None,
    )
    if emulator_serial is None:
        executable = emulator_executable()
        if executable is None:
            raise RuntimeError("--emulator was requested, but the Android emulator executable was not found")
        avd = os.environ.get("FELRAX_AVD")
        if not avd:
            listed = subprocess.run([executable, "-list-avds"], capture_output=True, text=True, check=False)
            avd = next((line.strip() for line in listed.stdout.splitlines() if line.strip()), None)
        if not avd:
            raise RuntimeError("--emulator was requested, but no Android Virtual Device is configured (set FELRAX_AVD)")
        emulator_log = artifact_dir / "android-emulator.log"
        with emulator_log.open("w", encoding="utf-8") as log_file:
            process = subprocess.Popen(
                [executable, "-avd", avd, "-no-snapshot-save"],
                stdout=log_file,
                stderr=subprocess.STDOUT,
                text=True,
            )
        print(f"Starting Android emulator AVD={avd}; log: {emulator_log}", flush=True)
        deadline = time.monotonic() + args.startup_timeout
        while time.monotonic() < deadline:
            devices = adb(["devices"]).stdout.splitlines()
            emulator_serial = next(
                (line.split("\t", 1)[0] for line in devices if line.startswith("emulator-") and "\tdevice" in line),
                None,
            )
            if emulator_serial:
                break
            if process.poll() is not None:
                raise RuntimeError(f"Android emulator exited with code {process.returncode}; see {emulator_log}")
            print("Waiting for Android emulator to connect...", flush=True)
            time.sleep(2)
        if emulator_serial is None:
            raise RuntimeError(f"Android emulator did not connect within {args.startup_timeout:.0f}s; see {emulator_log}")
        print(f"Android emulator connected serial={emulator_serial}; waiting for boot...", flush=True)
        wait_for_emulator_boot(emulator_serial, args.startup_timeout)
        return process

    os.environ["ANDROID_SERIAL"] = emulator_serial
    print(f"Using already-running Android emulator serial={emulator_serial}; waiting for boot...", flush=True)
    wait_for_emulator_boot(emulator_serial, args.startup_timeout)
    return None


def build_android_stress(args: argparse.Namespace, artifact_dir: Path) -> None:
    android_dir = Path(args.workspace) / "android"
    gradle = android_dir / ("gradlew.bat" if os.name == "nt" else "gradlew")
    if not gradle.is_file():
        raise RuntimeError(f"Android Gradle wrapper not found: {gradle}")
    abi_result = adb(["shell", "getprop", "ro.product.cpu.abi"])
    abi = abi_result.stdout.strip() if abi_result.returncode == 0 else "arm64-v8a"
    if abi not in ("arm64-v8a", "x86_64", "x86"):
        abi = "arm64-v8a"
    rust_target = {
        "arm64-v8a": "aarch64-linux-android",
        "x86_64": "x86_64-linux-android",
        "x86": "i686-linux-android",
    }[abi]
    print(f"Android stress build: ABI={abi} Rust target={rust_target} mode={args.visual_mode} objects={args.visual_objects}", flush=True)
    if not command_exists("rustup"):
        raise RuntimeError(f"Android ABI {abi} requires Rust target {rust_target}; rustup is not available")
    installed_targets = subprocess.run(
        ["rustup", "target", "list", "--installed"],
        capture_output=True,
        text=True,
        check=False,
    )
    if rust_target not in installed_targets.stdout.splitlines():
        target_install = subprocess.run(
            ["rustup", "target", "add", rust_target],
            capture_output=True,
            text=True,
            check=False,
        )
        if target_install.returncode != 0:
            (artifact_dir / "android-build.log").write_text(
                target_install.stdout + target_install.stderr,
                encoding="utf-8",
            )
            raise RuntimeError(
                f"Android ABI {abi} requires Rust target {rust_target}; "
                f"automatic installation failed, see {artifact_dir / 'android-build.log'}"
            )
    android_log = artifact_dir / "android-build.log"
    return_code = run_streamed(
        [str(gradle), ":app:installDebug"],
        android_dir,
        os.environ | {
            "FELRAX_STRESS_VISUAL": "1",
            "FELRAX_ANDROID_ABI": abi,
            "FELRAX_STRESS_VISUAL_MODE": args.visual_mode,
            "FELRAX_STRESS_VISUAL_OBJECTS": str(args.visual_objects),
            "FELRAX_STRESS_VISUAL_SEED": str(args.seed or 0x5EED),
        },
        android_log,
        "android",
    )
    if return_code != 0:
        raise RuntimeError(f"Android stress build failed for {abi}; see {android_log}")


def start_android(args: argparse.Namespace, artifact_dir: Path):
    if not command_exists("adb"):
        raise RuntimeError("adb is not available on PATH")
    ensure_android_target(args, artifact_dir)
    if args.android_sandbox:
        serial = os.environ.get("ANDROID_SERIAL", "")
        emulator = adb(["shell", "getprop", "ro.kernel.qemu"])
        if not serial.startswith("emulator-") or emulator.stdout.strip() != "1":
            raise RuntimeError(
                f"Android emulator sandbox target was not selected (serial={serial or 'default'}); refusing to install on a physical device"
            )
    build_android_stress(args, artifact_dir)
    if args.android_sandbox or args.clear_android_data:
        cleared = adb(["shell", "pm", "clear", args.android_package])
        if cleared.returncode != 0:
            raise RuntimeError(f"unable to clear Android package data: {cleared.stdout}{cleared.stderr}")
    component = f"{args.android_package}/.{args.android_activity}"
    launched = adb(["shell", "am", "start", "-n", component])
    (artifact_dir / "android-launch.log").write_text(
        launched.stdout + launched.stderr,
        encoding="utf-8",
    )
    if launched.returncode != 0:
        raise RuntimeError(f"unable to start Android activity {component}")
    return component


def capture_desktop(path: Path) -> tuple[bool, str]:
    try:
        from PIL import ImageGrab
    except ImportError:
        return False, "Pillow is not installed"
    image = ImageGrab.grab()
    image.save(path)
    return path.stat().st_size > 1024, f"{path.stat().st_size} bytes"


def capture_android(path: Path) -> tuple[bool, str]:
    result = subprocess.run(["adb", "exec-out", "screencap", "-p"], capture_output=True, check=False)
    if result.returncode != 0:
        return False, result.stderr.decode(errors="replace")
    path.write_bytes(result.stdout)
    return path.stat().st_size > 1024, f"{path.stat().st_size} bytes"


def parse_report(path: Path) -> tuple[dict, bool]:
    report = json.loads(path.read_text(encoding="utf-8"))
    checks = report.get("checks", [])
    return report, bool(checks) and all(item.get("passed") for item in checks)


def visual_object_count(value: str) -> int:
    sizes = {"low": 1_000, "medium": 10_000, "high": 100_000}
    if value.lower() in sizes:
        return sizes[value.lower()]
    count = int(value)
    if count <= 0:
        raise argparse.ArgumentTypeError("visual object count must be positive")
    return count


def main() -> int:
    parser = argparse.ArgumentParser(description="Felrax isolated stress and emulator harness")
    parser.add_argument("--platform", choices=("desktop", "android"), default="desktop")
    parser.add_argument("--end-to-end", action="store_true")
    parser.add_argument("--headless-only", action="store_true")
    parser.add_argument("--screenshots", action="store_true")
    parser.add_argument("--screenshot-count", type=int, default=3)
    parser.add_argument("--output-dir", default="stress-artifacts")
    parser.add_argument("--workspace", default=str(Path(__file__).resolve().parents[2]))
    parser.add_argument("--felrax-command", default="")
    parser.add_argument("--messages", default=None, help="override the headless message count")
    parser.add_argument("--object-rates", default="10,100,1000,10000")
    parser.add_argument("--camera-steps", type=int, default=5000)
    parser.add_argument("--duration-ms", type=int, default=1000)
    parser.add_argument("--fixture-objects", type=int, default=100)
    parser.add_argument("--seed")
    parser.add_argument("--startup-timeout", type=float, default=180)
    parser.add_argument("--run-seconds", type=float, default=20)
    parser.add_argument("--keep-open", action="store_true")
    parser.add_argument("--close", action="store_true", help="close the desktop sandbox after the workload")
    parser.add_argument("--emulator", action="store_true", help="use an Android emulator and isolated data")
    parser.add_argument("--visual-objects", type=visual_object_count, default=10_000)
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--stream-burst", dest="visual_mode", action="store_const", const="stream-burst")
    modes.add_argument("--history", dest="visual_mode", action="store_const", const="history")
    modes.add_argument("--cache", dest="visual_mode", action="store_const", const="cache")
    parser.set_defaults(visual_mode="stream-burst")
    parser.add_argument("--clear-android-data", action="store_true")
    parser.add_argument("--android-sandbox", action="store_true")
    parser.add_argument("--sandbox", action="store_true")
    parser.add_argument("--android-package", default="ee.felrax.android")
    parser.add_argument("--android-activity", default="FelraxRestartActivity")
    args = parser.parse_args()
    if args.emulator:
        args.sandbox = True
        if args.platform == "android" or args.end_to_end:
            args.android_sandbox = True
    args.workspace = str(Path(args.workspace).resolve())

    stamp = datetime.now(timezone.utc).strftime("%Y%m%d-%H%M%S")
    artifact_dir = Path(args.output_dir).resolve() / f"{args.platform}-{stamp}"
    data_dir = artifact_dir / "data"
    artifact_dir.mkdir(parents=True, exist_ok=True)
    data_dir.mkdir(parents=True, exist_ok=True)
    report_path = artifact_dir / "stress-report.json"
    result = {
        "platform": args.platform,
        "end_to_end": args.end_to_end,
        "sandbox": args.sandbox or args.android_sandbox,
        "artifact_dir": str(artifact_dir),
        "data_dir": str(data_dir),
        "visual_workload": {
            "objects": args.visual_objects,
            "mode": args.visual_mode,
            "area": "Tallinn",
            "share_active_secure_groups": True,
            "create_stress_group_when_missing": True,
        },
        "headless": {},
        "checkpoints": [],
    }
    desktop_process = None
    desktop_output = None
    leave_open = args.keep_open or not args.close
    try:
        return_code, _ = run_headless(args, report_path, data_dir)
        if report_path.is_file():
            report, checks_passed = parse_report(report_path)
            result["headless"] = {
                "exit_code": return_code,
                "checks_passed": checks_passed,
                "scenarios": len(report.get("scenarios", [])),
            }
        else:
            result["headless"] = {"exit_code": return_code, "checks_passed": False}
        result["checkpoints"].append({
            "name": "headless-invariants",
            "passed": result["headless"].get("checks_passed", False),
            "detail": f"mode={args.visual_mode}; selected workload plus protobuf, PLI and map invariants",
        })
        for scenario in report.get("scenarios", []):
            result["checkpoints"].append({
                "name": f"scenario:{scenario.get('name', 'unknown')}",
                "passed": int(scenario.get("items", 0)) >= 0 and int(scenario.get("elapsed_ms", 0)) > 0,
                "detail": (
                    f"items={scenario.get('items', 0)} retained={scenario.get('retained', 0)} "
                    f"bytes={scenario.get('bytes', 0)} elapsed_ms={scenario.get('elapsed_ms', 0)}"
                ),
            })

        if not args.headless_only and (args.platform == "desktop" or args.end_to_end):
            desktop_process, desktop_output, desktop_log, desktop_ready = start_desktop(args, artifact_dir, data_dir)
            result["checkpoints"].append({
                "name": "desktop-sandbox",
                "passed": desktop_ready,
                "detail": (
                    f"isolated data directory: {data_dir}; "
                    f"ui={'ready' if desktop_ready else 'not ready'}"
                ),
            })
            result["checkpoints"].append({
                "name": "desktop-visual-workload",
                "passed": desktop_ready and args.visual_objects > 0,
                "detail": (
                    f"Tallinn objects={args.visual_objects} mode={args.visual_mode}; "
                    f"observe in the running window; log={desktop_log}"
                ),
            })
            if args.platform == "desktop" and args.screenshots:
                for index in range(max(1, args.screenshot_count)):
                    path = artifact_dir / f"desktop-{index + 1:02d}.png"
                    passed, detail = capture_desktop(path)
                    result["checkpoints"].append({
                        "name": f"desktop-screenshot-{index + 1}",
                        "passed": passed,
                        "detail": detail,
                    })
                    if index + 1 < args.screenshot_count:
                        time.sleep(1)

        if not args.headless_only and (args.platform == "android" or args.end_to_end):
            component = start_android(args, artifact_dir)
            result["checkpoints"].append({
                "name": "android-emulator",
                "passed": True,
                "detail": component,
            })
            if args.screenshots:
                for index in range(max(1, args.screenshot_count)):
                    path = artifact_dir / f"android-{index + 1:02d}.png"
                    passed, detail = capture_android(path)
                    result["checkpoints"].append({
                        "name": f"android-screenshot-{index + 1}",
                        "passed": passed,
                        "detail": detail,
                    })
                    if index + 1 < args.screenshot_count:
                        time.sleep(1)
            if command_exists("adb"):
                logs = adb(["logcat", "-d", "-v", "threadtime", "-s", "felrax-app", "felrax-plugin-network", "felrax-webview"])
                (artifact_dir / "android.log").write_text(logs.stdout + logs.stderr, encoding="utf-8")

        if not args.headless_only:
            wait_seconds = args.run_seconds
            if wait_seconds > 0:
                print(
                    f"Observing {args.visual_mode} workload for {wait_seconds:.1f}s; "
                    "the sandbox remains open afterward unless --close is set.",
                    flush=True,
                )
                started_wait = time.monotonic()
                desktop_offset = (artifact_dir / "desktop.log").stat().st_size if (artifact_dir / "desktop.log").is_file() else 0
                android_offset = 0
                next_status = 0.0
                while time.monotonic() - started_wait < wait_seconds:
                    elapsed = time.monotonic() - started_wait
                    if (artifact_dir / "desktop.log").is_file():
                        desktop_text = (artifact_dir / "desktop.log").read_text(encoding="utf-8", errors="replace")
                        for line in desktop_text[desktop_offset:].splitlines():
                            if "Visual stress workload" in line:
                                print(f"[desktop +{elapsed:5.1f}s] {line.strip()}", flush=True)
                        desktop_offset = len(desktop_text)
                    if args.platform == "android" or args.end_to_end:
                        logs = adb(["logcat", "-d", "-v", "brief", "-s", "felrax-app", "felrax-plugin-network"])
                        android_text = logs.stdout + logs.stderr
                        for line in android_text[android_offset:].splitlines():
                            if "stress workload" in line.lower() or "stress visual" in line.lower():
                                print(f"[android +{elapsed:5.1f}s] {line.strip()}", flush=True)
                        android_offset = len(android_text)
                    if elapsed >= next_status:
                        remaining = max(0.0, wait_seconds - elapsed)
                        print(f"Workload observation: {remaining:.0f}s remaining", flush=True)
                        next_status = elapsed + 5.0
                    time.sleep(min(1.0, max(0.05, wait_seconds - elapsed)))
        if desktop_process is not None and (artifact_dir / "desktop.log").is_file():
            desktop_log_text = (artifact_dir / "desktop.log").read_text(encoding="utf-8", errors="replace")
            for checkpoint in result["checkpoints"]:
                if checkpoint.get("name") == "desktop-visual-workload":
                    finished = (artifact_dir / "visual-workload.done").is_file() or (
                        "Visual stress workload finished" in desktop_log_text
                    )
                    checkpoint["passed"] = checkpoint["passed"] and finished
                    checkpoint["detail"] += f"; completed={'yes' if finished else 'no'}"
        if args.end_to_end:
            if command_exists("adb"):
                logs = adb(["logcat", "-d", "-v", "threadtime", "-s", "felrax-app", "felrax-plugin-network", "felrax-webview"])
                (artifact_dir / "android.log").write_text(logs.stdout + logs.stderr, encoding="utf-8")
            desktop_log_text = (artifact_dir / "desktop.log").read_text(encoding="utf-8", errors="replace")
            android_log_text = (artifact_dir / "android.log").read_text(encoding="utf-8", errors="replace") if (artifact_dir / "android.log").is_file() else ""
            transport_seen = any(token in desktop_log_text + android_log_text for token in ("REST TX", "GRPC", "PLUGIN→APP", "APP→PLUGIN"))
            result["checkpoints"].append({
                "name": "transport-observed",
                "passed": transport_seen,
                "detail": "both endpoints launched; transport activity is present in captured logs",
            })
    except Exception as error:
        result["error"] = str(error)
        result["checkpoints"].append({"name": "harness", "passed": False, "detail": str(error)})
    finally:
        if desktop_output is not None:
            desktop_output.close()
        if desktop_process is not None and not leave_open:
            terminate_process(desktop_process)
    result["passed"] = all(item["passed"] for item in result["checkpoints"])
    (artifact_dir / "checkpoints.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
    print(json.dumps(result, indent=2))
    return 0 if result["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
