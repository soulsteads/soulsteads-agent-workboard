"""Local CLI and loopback server shared by the Workboard browser scenarios."""

from contextlib import contextmanager
from functools import partial
import json
import subprocess


def cli_for(binary, db, actor):
    """Bind a default actor, allowing individual commands to select a peer."""
    return partial(_run, binary, db, actor=actor)


def _run(binary, db, op, *, actor, **fields):
    result = subprocess.run(
        [str(binary), "--db", db, "--actor", actor, "run", json.dumps({"op": op, **fields})],
        text=True, capture_output=True, check=True,
    )
    return json.loads(result.stdout)["result"]


@contextmanager
def web_server(binary, db, *, env=None):
    with subprocess.Popen(
        [str(binary), "--db", db, "web", "--listen", "127.0.0.1:0"],
        text=True, stderr=subprocess.PIPE, stdout=subprocess.DEVNULL, env=env,
    ) as process:
        try:
            line = process.stderr.readline()
            assert "http://" in line, line
            yield "http://" + line.split("http://", 1)[1].split()[0]
        finally:
            process.terminate()
            process.wait(timeout=10)
