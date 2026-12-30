"""Run synthetic PipeWire checks in private Linux namespaces."""

import argparse
import os
from pathlib import Path
import runpy
import select
import stat
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
PYTHON = "/usr/bin/python3"
SERVER = "/run/server"
RELAY = "/run/relay"
REMOTE = "scout-test"
LINK_CASES = ("disconnect-first", "connect-first")
PANEL = "/panel-test"
DIAGNOSE = "/volume-scout-diagnose"
MCP = "/volume-scout-mcp"
X11 = Path("/tmp/.X11-unix")
GTK_DATA = ("/usr/share/fonts", "/usr/share/icons/Adwaita", "/usr/share/icons/hicolor",
            "/usr/share/glib-2.0/schemas")
MSGFMT = "/usr/bin/msgfmt"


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


def check_inside(runtime, outside, panel=False):
    if (len(outside) != len(namespaces()) or any(a == b for a, b in zip(namespaces(), outside))
            or os.uname().nodename != "bench" or Path("/dev/snd").exists()
            or os.environ.get("PIPEWIRE_RUNTIME_DIR") != runtime
            or os.environ.get("PIPEWIRE_REMOTE") != REMOTE
            or os.listdir("/run") != [Path(runtime).name]
            or os.environ.get("DISPLAY") != (":0" if panel else None)
            or any(name in os.environ for name in ("XAUTHORITY", "WAYLAND_DISPLAY",
                                                   "DBUS_SESSION_BUS_ADDRESS"))):
        raise RuntimeError("private namespaces and runtime required, enter through run.py")
    if panel:
        import ctypes

        if (runtime != RELAY or os.listdir(X11) != ["X0"] or not (X11 / "X0").is_socket()
                or os.environ.get("GDK_BACKEND") != "x11"
                or not ctypes.CDLL("libgtk-4.so.1").gtk_init_check()):
            raise RuntimeError("private GTK display required")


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


def client_command(program, *, probe_display=False):
    args = [*sandbox(RELAY), *readonly(RELAY), *readonly("/inputs"), *readonly(program)]
    if program == PANEL or probe_display:
        args.extend(readonly(X11))
        args.extend(readonly("/tmp/fonts.conf"))
        for path in GTK_DATA:
            args.extend(readonly(path))
        for name, value in {
            "DISPLAY": ":0", "GDK_BACKEND": "x11", "GSK_RENDERER": "cairo",
            "XDG_CACHE_HOME": "/tmp/cache",
            "GTK_IM_MODULE": "gtk-im-context-simple", "GTK_A11Y": "none", "GSETTINGS_BACKEND": "memory",
            "FONTCONFIG_FILE": "/tmp/fonts.conf", "XDG_CONFIG_HOME": "/inputs/config",
            "XDG_STATE_HOME": "/inputs/state",
        }.items():
            args.extend(["--setenv", name, value])
        # The package parent is the sandbox root. Keep it read-only.
        args.extend(readonly("/frontend"))
        args.extend(readonly("/po"))
        args.extend(readonly(MSGFMT))
        args.extend(readonly("/bench/run.py"))
        if program == PANEL:
            args.extend(readonly(PYTHON))
            args.extend(readonly("/bench/gtk.py"))
            program = PYTHON
        else:
            args.extend(readonly("/bench/frontend.py"))
            args.extend(readonly("/bench/preferences.py"))
        args.extend(["--remount-ro", "/"])
    return [*args, "--", program]


def check_client(*, panel=False):
    # Check the observer sandbox with a Python probe before starting audio.
    cmd = client_command(PYTHON, probe_display=panel)
    if panel:
        subprocess.run([*cmd, "-I", "-B", "/bench/frontend.py", *namespaces()],
                       check=True, timeout=45)
        return
    cmd[-2:-2] = readonly("/bench/run.py")
    subprocess.run([*cmd, "-IS", "-c",
                    "import runpy,sys; runpy.run_path('/bench/run.py')"
                    f"['check_inside']('/run/relay', sys.argv[1:], panel={panel})", *namespaces()],
                   check=True, timeout=5)


def start_display(stack):
    # The outer sandbox owns a fresh /tmp and network namespace. The nested
    # client can reach only this filesystem socket, never an abstract host one.
    if X11.exists():
        raise RuntimeError("expected an empty private display namespace")
    X11.mkdir(mode=0o700)
    X11.chmod(0o1777)
    Path("/tmp/fonts.conf").write_text(
        "<fontconfig><dir>/usr/share/fonts</dir><cachedir>/tmp/cache</cachedir></fontconfig>"
    )
    display = stack.enter_context(subprocess.Popen(
        ["Xvfb", "-displayfd", "1", "-nolisten", "tcp", "-noreset",
         "-screen", "0", "1280x900x24"], stdout=subprocess.PIPE,
    ))
    stack.callback(display.terminate)
    ready, _, _ = select.select([display.stdout], [], [], 5)
    if not ready or os.read(display.stdout.fileno(), 32) != b"0\n":
        raise RuntimeError("private Xvfb failed to initialize on :0")
    check_client(panel=True)
    print("Private Xvfb and nested GTK display verified.", flush=True)


def interactive(cmd, witness, *, mcp=False):
    # Only pipes enter the sandbox. In particular, don't inherit a host tty
    # or give the driver a descriptor for the supervisor's evidence file.
    trigger = Path(str(witness) + ".reproduce")
    if mcp and os.path.lexists(trigger):
        raise ValueError("expected a fresh supervisor trigger path")
    fd = os.open(witness, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "wb", buffering=0) as evidence:
        if not mcp:
            return supervise(cmd, evidence)
        # A one-way control pipe is separate from the client's MCP stream.
        # Neither host path is mounted. Only the supervisor watches the trigger.
        reader, writer = os.pipe()
        with os.fdopen(reader, "rb"), os.fdopen(writer, "wb", buffering=0) as control:
            return supervise([*cmd, str(reader)], evidence, (reader,), control, trigger)


def supervise(cmd, evidence, pass_fds=(), control=None, trigger=None):
    with subprocess.Popen(
        cmd, env={}, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        pass_fds=pass_fds,
    ) as child:
        deadline = time.monotonic() + 420
        remaining = 1048576 if control else 4096
        inputs = [child.stdout, child.stderr, sys.stdin]
        try:
            while child.stdout in inputs or child.stderr in inputs:
                if trigger and os.path.lexists(trigger):
                    info = trigger.lstat()
                    if not stat.S_ISREG(info.st_mode) or info.st_size != 0:
                        raise ValueError("expected an empty supervisor trigger file")
                    control.write(b"1")
                    trigger = None
                ready, _, _ = select.select(inputs, [], [], .1)
                if time.monotonic() >= deadline:
                    raise TimeoutError("interactive trial timed out")
                for source in ready:
                    data = os.read(source.fileno(), 4096)
                    if not data:
                        inputs.remove(source)
                        if source is sys.stdin:
                            child.stdin.close()
                    elif source is sys.stdin:
                        remaining -= len(data)
                        if remaining < 0:
                            raise RuntimeError("trial input limit exceeded")
                        child.stdin.write(data)
                        child.stdin.flush()
                    elif source is child.stdout:
                        sys.stdout.buffer.write(data)
                        sys.stdout.buffer.flush()
                    else:
                        evidence.write(data)
            return child.wait(timeout=5)
        finally:
            if child.poll() is None:
                child.kill()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("binary", type=Path, nargs="?")
    mode.add_argument("--self-test", action="store_true", help="exercise the driver alone")
    mode.add_argument("--wireplumber", action="store_true", help="check private persistence alone")
    mode.add_argument("--panel", type=Path, help="run the GTK test executable on private Xvfb")
    mode.add_argument("--diagnose", type=Path, help="exercise the diagnosis CLI on a private server")
    parser.add_argument("--mcp", type=Path, help="use this MCP server with --diagnose")
    parser.add_argument("--trial", choices=("1", "2", "3"), help="interactive diagnosis trial")
    parser.add_argument("--witness", type=Path, help="new supervisor log for --trial")
    parser.add_argument("--xvfb", type=Path, help="override /usr/bin/Xvfb for --panel")
    parser.add_argument("--case", choices=("C1", "B0", "R1", *LINK_CASES, "diagnosis"),
                        help="run one subscription or direct-link check")
    options = parser.parse_args()
    if options.mcp and not options.diagnose:
        parser.error("--mcp requires --diagnose")
    if options.xvfb and not options.panel:
        parser.error("--xvfb requires --panel")
    if (options.trial or options.witness) and not (options.trial and options.witness and options.diagnose):
        parser.error("use --trial and --witness together with --diagnose")
    if options.case == "diagnosis" and not options.self_test:
        parser.error("--case diagnosis requires --self-test")
    if options.case and not options.binary and not (options.self_test and options.case in (*LINK_CASES, "diagnosis")):
        parser.error("--case requires a client executable")
    system_tree("/usr/lib64")
    cmd = sandbox(SERVER)
    for name in ["bwrap", "pipewire", "pw-cat", "pw-cli", "pw-dump", "python3"]:
        cmd.extend(readonly("/usr/bin/" + name))
    for name in ["run.py", "scenario.py", "relay.py", "trace.py", "links.py"]:
        cmd.extend(readonly(HERE / name, "/bench/" + name))
    if options.diagnose or options.case == "diagnosis":
        cmd.extend(readonly(HERE / "diagnosis.py", "/bench/diagnosis.py"))
        cmd.extend(readonly(HERE / "cli_launcher.py", "/bench/cli_launcher.py"))
    if options.mcp:
        binary = options.mcp.resolve()
        if not binary.is_file() or not os.access(binary, os.X_OK):
            parser.error("expected an executable volume-scout-mcp file")
        cmd.extend(readonly(binary, MCP))
        for script in ("mcp_client.py", "mcp_trial.py"):
            cmd.extend(readonly(HERE / script, "/bench/" + script))
    if options.diagnose:
        binary = options.diagnose.resolve()
        if not binary.is_file() or not os.access(binary, os.X_OK):
            parser.error("expected an executable volume-scout-diagnose file")
        cmd.extend(readonly(binary, DIAGNOSE))
    if options.panel:
        for script in ("panel.py", "gtk.py", "frontend.py", "preferences.py"):
            cmd.extend(readonly(HERE / script, "/bench/" + script))
        cmd.extend(readonly(MSGFMT))
        # Bind only the reviewed source and test files, never caches or
        # unrelated files under the developer's frontend directory.
        inventory = runpy.run_path(str(HERE.parent / "tools/check"))["inventory"]
        for name in inventory("panel", HERE.parent):
            if name.startswith(("panel/frontend/", "panel/po/")):
                cmd.extend(readonly(HERE.parent / name, name.removeprefix("panel")))
        for path in (*GTK_DATA, "/usr/share/X11/xkb"):
            system_tree(path)
            cmd.extend(readonly(path))
        cmd.extend(["--dir", "/var/lib/xkb"])
        cmd.extend(readonly("/usr/bin/xkbcomp"))
        cmd.extend(readonly("/usr/bin/pw-metadata"))
        cmd.extend(readonly("/usr/bin/sh", "/bin/sh"))
        for source, target in [(options.xvfb or Path("/usr/bin/Xvfb"), "/usr/bin/Xvfb"),
                               (options.panel, PANEL)]:
            if not source.is_file() or not os.access(source, os.X_OK):
                parser.error(f"expected an executable file: {source}")
            cmd.extend(readonly(source.resolve(), target))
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
    if options.diagnose:
        cmd.append("--mcp" if options.mcp else "--diagnose")
        if options.trial:
            return interactive([*cmd, options.trial], options.witness, mcp=bool(options.mcp))
    if options.panel:
        cmd.append("--panel")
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
    except (OSError, RuntimeError, ValueError, subprocess.TimeoutExpired) as exc:
        sys.exit(f"Bench unavailable: {exc}")
