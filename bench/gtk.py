"""Wire the two test executables to the independent driver inside the sandbox."""

import json
import os
from pathlib import Path
import runpy
import subprocess
import sys


def main():
    # stdin carries the driver's commands. Both test harnesses share stdout
    # for the ordered P1 trace, separate from the two production JSON pipes.
    test = ["--ignored", "--exact", "bench::integrated", "--nocapture", "--test-threads=1"]
    settings = dict(appearance="system", language="system", lang="en", editable=True,
                    error=None, languages=json.loads(Path("/po/LINGUAS.json").read_bytes()),
                    version="1.0.0", license="MIT")
    read, write = os.pipe()
    with os.fdopen(read, "rb") as replies, os.fdopen(write, "wb") as sender:
        with subprocess.Popen(
            ["/panel-test", *test], stdin=subprocess.PIPE, pass_fds=(write,),
            env={**os.environ, "BENCH_REPLY_FD": str(write)},
        ) as backend:
            sender.close()
            requests = backend.stdin.fileno()
            try:
                subprocess.run(
                    ["/ui-test", *test], pass_fds=(requests, read),
                    env={**os.environ, "BENCH_REQUEST_FD": str(requests),
                         "BENCH_REPLY_FD": str(read),
                         "BENCH_STARTUP": json.dumps(settings)},
                    check=True,
                )
            finally:
                backend.stdin.close()
                replies.close()
                try:
                    status = backend.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    backend.kill()
                    raise
                if status:
                    raise RuntimeError("panel backend test failed")
    print("P1\tend", flush=True)


if __name__ == "__main__":
    runpy.run_path("/bench/run.py")["check_inside"]("/run/relay", sys.argv[1:], panel=True)
    main()
