"""Synthetic worker only, never included in the production-shaped worker stage."""
import errno
import os
from pathlib import Path
import resource
import socket
import sys
import time


def main():
    action = sys.stdin.buffer.read(32)
    if action == b"hang":
        time.sleep(60)
        return
    if action == b"overflow":
        while True:
            sys.stdout.buffer.write(b"x" * 65536)
            sys.stdout.buffer.flush()
    if action == b"cpu":
        while True:
            pass
    if action == b"memory":
        # Exceed the verified container memory limit using synthetic memory.
        data = bytearray(192 * 1024 * 1024)
        sys.stdout.buffer.write(bytes([data[0]]))
        return
    assert action == b"probe"
    assert os.getuid() == os.getgid() == 65534
    status = dict(line.split(":", 1) for line in Path("/proc/self/status").read_text().splitlines())
    assert status["NoNewPrivs"].strip() == "1"
    assert int(status["CapEff"], 16) == 0
    assert status["Seccomp"].strip() == "2"
    assert resource.getrlimit(resource.RLIMIT_CPU) == (3, 3)
    assert resource.getrlimit(resource.RLIMIT_CORE) == (0, 0)
    assert resource.getrlimit(resource.RLIMIT_NOFILE) == (32, 32)
    assert not Path("/var/run/docker.sock").exists()
    assert "BMS_HOST_ONLY_CANARY" not in os.environ
    assert set(os.listdir("/sys/class/net")) == {"lo"}
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.settimeout(1)
        try:
            sock.connect(("192.0.2.1", 443))
        except OSError:
            pass
        else:
            raise AssertionError("External connection succeeded")
    try:
        Path("/tmp/bms-probe").write_text("test")
    except OSError as exc:
        assert exc.errno == errno.EROFS
    else:
        raise AssertionError("Root filesystem writable")
    sys.stdout.buffer.write(b"isolated")


if __name__ == "__main__":
    main()
