#!/usr/bin/python3 -ESB
"""Shared nested mounts for the diagnosis CLI, including children of the MCP server."""

import os
from pathlib import Path
import subprocess
import sys

from run import DIAGNOSE, PYTHON, RELAY, check_inside, namespaces, readonly, sandbox

DIRECTORY = Path("/capture")


def mounts(operation):
    args = [*sandbox(RELAY), *readonly(DIAGNOSE)]
    if operation == "capture":
        args.extend([*readonly(RELAY), "--bind", str(DIRECTORY), str(DIRECTORY)])
    elif operation == "read":
        args.extend(readonly(DIRECTORY))
    else:
        raise ValueError("expected capture or read")
    return args


def command(operation):
    return [*mounts(operation), "--", DIAGNOSE, operation]


def check_mounts(outside):
    check_inside(RELAY, outside)
    if not os.access(__file__, os.X_OK):
        raise RuntimeError("CLI launcher is not executable")
    probe = """
import os, runpy, sys
runpy.run_path('/bench/run.py')['check_inside']('/run/relay', sys.argv[2:])
capture = sys.argv[1] == 'capture'
readonly = bool(os.statvfs('/capture').f_flag & os.ST_RDONLY)
if readonly == capture or os.listdir('/run/relay') != (['probe'] if capture else []):
    raise RuntimeError('wrong CLI mounts')
"""
    for operation in ("capture", "read"):
        subprocess.run([*mounts(operation), *readonly(PYTHON), *readonly("/bench/run.py"),
                        "--", PYTHON, "-ISB", "-c", probe, operation, *namespaces()],
                       check=True, timeout=5)


if __name__ == "__main__":
    # Only the driver makes this file executable, inside its private sandbox.
    if __file__ != "/bench/cli_launcher.py" or os.uname().nodename != "bench":
        sys.exit("enter through run.py")
    if sys.argv[1] == "check-mounts":
        sys.exit(check_mounts(sys.argv[2:]))
    argv = [*command(sys.argv[1]), *sys.argv[2:]]
    os.execv(argv[0], argv)
