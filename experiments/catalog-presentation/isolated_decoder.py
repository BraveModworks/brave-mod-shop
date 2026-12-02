"""Bounded Linux review worker transport using the trusted local Docker daemon.

Only a trusted, prebuilt immutable image ID is accepted. Never invoke Docker
with author-supplied commands, environment, host mounts or registry references.
"""
from contextlib import contextmanager
import json
import os
import re
import selectors
import subprocess
import sys
import time
import uuid

from raster_contract import MAX_REPLY, RasterRefusal, encode_request, raster_from_reply, require

DOCKER = ("docker", "--host", "unix:///var/run/docker.sock")
WALL_SECONDS = 15
MEMORY_BYTES = 128 * 1024 * 1024
STDERR_LIMIT = 4096
IMAGE_ID = re.compile(r"sha256:[0-9a-f]{64}\Z")
CONTAINER_ID = re.compile(r"[0-9a-f]{64}\Z")
OWNER_LABEL = "org.bravemodworks.decoder-session"


def _command(*args, check=True):
    try:
        result = subprocess.run([*DOCKER, *args], stdin=subprocess.DEVNULL,
                                capture_output=True, timeout=10, check=False)
        if check:
            require(result.returncode == 0, "Decoder container operation failed")
        return result
    except (OSError, subprocess.SubprocessError) as exc:
        raise RasterRefusal("Local decoder container unavailable") from exc


def _inspect(container):
    result = _command("inspect", "--type", "container", "--format", "{{json .}}", container,
                      check=False)
    if result.returncode:
        return None
    try:
        return json.loads(result.stdout)
    except (ValueError, UnicodeError) as exc:
        raise RasterRefusal("Invalid local container inspection") from exc


def _check_container(info, image, session):
    require(type(info) is dict and info.get("Image") == image
            and info["Config"]["Labels"][OWNER_LABEL] == session
            and info["Config"]["User"] == "65534:65534", "Unexpected decoder identity")
    cfg = info["HostConfig"]
    require(cfg["NetworkMode"] == "none" and cfg["ReadonlyRootfs"] is True
            and cfg["Privileged"] is False and cfg["Memory"] == MEMORY_BYTES
            and cfg["MemorySwap"] == MEMORY_BYTES and cfg["NanoCpus"] == 1_000_000_000
            and cfg["PidsLimit"] == 8 and cfg["IpcMode"] == "none"
            and cfg["CapAdd"] in (None, []) and cfg["CapDrop"] == ["ALL"]
            and cfg["SecurityOpt"] == ["no-new-privileges=true"]
            and not cfg["Binds"] and not info["Mounts"] and not cfg["Devices"]
            and not cfg["DeviceRequests"] and cfg["LogConfig"]["Type"] == "none",
            "Decoder container isolation configuration differs")


@contextmanager
def _container(image):
    require(sys.platform == "linux" and type(image) is str and IMAGE_ID.fullmatch(image),
            "Use the qualified Linux decoder with an immutable local image ID")
    session = uuid.uuid4().hex
    name = "bms-decoder-" + session
    container_id = None
    try:
        result = _command(
            "create", "--name", name, "--label", f"{OWNER_LABEL}={session}",
            "--pull", "never", "--interactive", "--network", "none", "--ipc", "none",
            "--cap-drop", "ALL", "--security-opt", "no-new-privileges=true",
            "--read-only", "--user", "65534:65534", "--pids-limit", "8",
            "--memory", "128m", "--memory-swap", "128m", "--cpus", "1",
            "--ulimit", "cpu=3:3", "--ulimit", "core=0:0", "--ulimit", "nofile=32:32",
            "--log-driver", "none", image,
        )
        returned = result.stdout.decode("ascii").strip()
        require(CONTAINER_ID.fullmatch(returned), "Invalid decoder container ID")
        info = _inspect(returned)
        require(info is not None and info.get("Config", {}).get("Labels", {}).get(OWNER_LABEL) == session,
                "Cannot establish decoder container ownership")
        container_id = returned
        _check_container(info, image, session)
        yield container_id
    finally:
        # Recover only our uniquely labelled create, including an interrupted
        # create response. Never remove an unrelated container.
        if container_id is None:
            info = _inspect(name)
            if info is not None and info.get("Config", {}).get("Labels", {}).get(OWNER_LABEL) == session:
                candidate = info.get("Id", "")
                require(CONTAINER_ID.fullmatch(candidate), "Invalid owned container identity")
                container_id = candidate
        if container_id is not None:
            _command("rm", "--force", container_id)
            require(_inspect(container_id) is None, "Decoder container cleanup failed")


def _transfer(proc, request, deadline):
    """Transfer bounded pipes without buffering attacker-controlled output."""
    output, stderr = bytearray(), bytearray()
    pending = memoryview(request)
    with selectors.DefaultSelector() as selector:
        for stream, event in ((proc.stdin, selectors.EVENT_WRITE),
                              (proc.stdout, selectors.EVENT_READ),
                              (proc.stderr, selectors.EVENT_READ)):
            os.set_blocking(stream.fileno(), False)
            selector.register(stream, event)
        while selector.get_map():
            remaining = deadline - time.monotonic()
            require(remaining > 0, "Decoder wall timeout")
            events = selector.select(remaining)
            require(events, "Decoder wall timeout")
            for key, _ in events:
                stream = key.fileobj
                if stream is proc.stdin:
                    try:
                        count = os.write(stream.fileno(), pending[:65536])
                        pending = pending[count:]
                    except BrokenPipeError:
                        raise RasterRefusal("Decoder closed input prematurely")
                    except BlockingIOError:
                        continue
                    if not pending:
                        selector.unregister(stream)
                        stream.close()
                    continue
                try:
                    chunk = os.read(stream.fileno(), 65536)
                except BlockingIOError:
                    continue
                if not chunk:
                    selector.unregister(stream)
                    stream.close()
                    continue
                buffer, limit = ((output, MAX_REPLY) if stream is proc.stdout
                                 else (stderr, STDERR_LIMIT))
                require(len(buffer) + len(chunk) <= limit, "Decoder response exceeds byte limit")
                buffer.extend(chunk)
    require(not pending, "Decoder refused input")
    return bytes(output)


def _exchange(image, request):
    with _container(image) as container_id:
        deadline = time.monotonic() + WALL_SECONDS
        try:
            with subprocess.Popen([*DOCKER, "start", "--attach", "--interactive", container_id],
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE) as proc:
                try:
                    output = _transfer(proc, request, deadline)
                    remaining = deadline - time.monotonic()
                    require(remaining > 0, "Decoder wall timeout")
                    require(proc.wait(timeout=remaining) == 0, "Decoder process refused raster")
                finally:
                    if proc.poll() is None:
                        proc.kill()
                        proc.wait(timeout=5)
        except (OSError, subprocess.SubprocessError) as exc:
            raise RasterRefusal("Decoder process failed or timed out") from exc
        info = _inspect(container_id)
        require(info is not None and info["State"]["Status"] == "exited"
                and info["State"]["ExitCode"] == 0 and not info["State"]["OOMKilled"],
                "Decoder worker did not exit successfully")
        return output


class IsolatedDecoder:
    def __init__(self, image):
        require(type(image) is str and IMAGE_ID.fullmatch(image), "Pin the local decoder image ID")
        self.image = image

    def __call__(self, raw, extension, role):
        request = encode_request(raw, extension, role)
        return raster_from_reply(_exchange(self.image, request), role)
