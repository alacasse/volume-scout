"""Run synthetic PipeWire checks in private Linux namespaces."""

import argparse
import os
from pathlib import Path
import stat
import subprocess
import sys

HERE = Path(__file__).resolve().parent
PYTHON = "/usr/bin/python3"
SERVER = "/run/server"
RELAY = "/run/relay"
REMOTE = "scout-test"
LINK_CASES = ("disconnect-first", "connect-first")


def readonly(source, target=None):
    if not (Path(source).is_file() or Path(source).is_dir()):
        raise RuntimeError(f"missing or invalid sandbox input: {source}")
    return ["--ro-bind", str(source), str(target or source)]


def system_tree(path):
    # Mount only trusted system libraries (and optional vendor scripts).
    # Reject special files, including any pathname sockets, before binding.
    def fail(error):
        raise error

    for root, _, files in os.walk(path, onerror=fail):
        for name in files:
            mode = os.lstat(os.path.join(root, name)).st_mode
            if not (stat.S_ISREG(mode) or stat.S_ISLNK(mode)):
                raise RuntimeError(f"unexpected special file under {path}")


def namespaces():
    return [os.readlink("/proc/self/ns/" + kind)
            for kind in ("user", "mnt", "net", "pid", "ipc", "uts")]


def check_inside(runtime, outside):
    if (len(outside) != len(namespaces()) or any(a == b for a, b in zip(namespaces(), outside))
            or os.uname().nodename != "bench" or Path("/dev/snd").exists()
            or os.environ.get("PIPEWIRE_RUNTIME_DIR") != runtime
            or os.environ.get("PIPEWIRE_REMOTE") != REMOTE
            or os.listdir("/run") != [Path(runtime).name]
            or any(name in os.environ for name in ("DISPLAY", "WAYLAND_DISPLAY",
                                                   "DBUS_SESSION_BUS_ADDRESS"))):
        raise RuntimeError("private namespaces and runtime required, enter through run.py")


def sandbox(runtime):
    args = [
        "/usr/bin/bwrap", "--unshare-all", "--die-with-parent", "--new-session",
        "--hostname", "bench", "--clearenv", "--proc", "/proc", "--dev", "/dev",
        "--tmpfs", "/tmp", "--dir", "/home/bench", "--dir", runtime, "--chdir", "/tmp",
        "--symlink", "usr/lib64", "lib64", *readonly("/usr/lib64"),
        *readonly("/usr/share/pipewire/client.conf"),
    ]
    for name, value in {
        "HOME": "/home/bench", "PATH": "/usr/bin", "XDG_RUNTIME_DIR": runtime,
        "PIPEWIRE_RUNTIME_DIR": runtime, "PIPEWIRE_REMOTE": REMOTE,
        "LANG": "C", "USER": "bench",
    }.items():
        args.extend(["--setenv", name, value])
    return args


def client_command(program):
    return [
        *sandbox(RELAY), *readonly(RELAY), *readonly("/inputs"),
        *readonly(program), "--", program,
    ]


def check_client():
    # Check the observer sandbox with a Python probe before starting audio.
    cmd = client_command(PYTHON)
    cmd[-2:-2] = readonly("/bench/run.py")
    subprocess.run([*cmd, "-IS", "-c",
                    "import runpy,sys; runpy.run_path('/bench/run.py')"
                    "['check_inside']('/run/relay', sys.argv[1:])", *namespaces()],
                   check=True, timeout=5)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("binary", type=Path, nargs="?")
    mode.add_argument("--self-test", action="store_true", help="exercise the driver alone")
    mode.add_argument("--wireplumber", action="store_true", help="check private persistence alone")
    parser.add_argument("--case", choices=("C1", "B0", "R1", *LINK_CASES),
                        help="run one subscription or direct-link check")
    options = parser.parse_args()
    if options.case and not options.binary and not (options.self_test and options.case in LINK_CASES):
        parser.error("--case requires a client executable")
    system_tree("/usr/lib64")
    cmd = sandbox(SERVER)
    for name in ["bwrap", "pipewire", "pw-cat", "pw-cli", "pw-dump", "python3"]:
        cmd.extend(readonly("/usr/bin/" + name))
    for name in ["run.py", "scenario.py", "relay.py", "trace.py", "links.py"]:
        cmd.extend(readonly(HERE / name, "/bench/" + name))
    if options.wireplumber:
        system_tree("/usr/share/wireplumber/scripts")
        for path in ["/usr/bin/wireplumber", "/usr/share/wireplumber/wireplumber.conf",
                     "/usr/share/wireplumber/scripts"]:
            cmd.extend(readonly(path))
    if options.binary:
        binary = options.binary.resolve()
        if not binary.is_file() or not os.access(binary, os.X_OK):
            parser.error("expected an executable scout-bench file")
        cmd.extend(readonly(binary, "/scout-bench"))
    cmd.extend(["--", PYTHON, "-ESB", "/bench/scenario.py", *namespaces()])
    if options.self_test:
        cmd.append("--self-test")
    if options.wireplumber:
        cmd.append("--wireplumber")
    if options.case:
        cmd.append(options.case)
    result = subprocess.run(cmd, env={}, stdin=subprocess.DEVNULL,
                            capture_output=True, timeout=90)
    sys.stdout.buffer.write(result.stdout)
    sys.stderr.buffer.write(result.stderr)
    return result.returncode


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, RuntimeError, subprocess.TimeoutExpired) as exc:
        sys.exit(f"Bench unavailable: {exc}")
