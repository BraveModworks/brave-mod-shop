# Pin the official multi-platform index; CI builds only linux/amd64.
FROM python:3.11-slim-bookworm@sha256:ef56ae98435cc40d8a27020b0b32a9941515acd5840f0fba34858bb34dd362d1 AS worker
WORKDIR /worker
COPY requirements.lock /worker/requirements.lock
RUN python -m pip install --no-cache-dir --disable-pip-version-check --require-hashes --only-binary=:all: -r requirements.lock
# Make the fixed scripts readable by the container user even when the checkout uses umask 077.
COPY --chmod=0444 raster_contract.py raster.py decoder_worker.py /worker/
USER 65534:65534
ENTRYPOINT ["python", "-s", "-E", "-B", "/worker/decoder_worker.py"]

FROM worker AS probe
COPY --chmod=0444 isolation_probe.py /worker/isolation_probe.py
ENTRYPOINT ["python", "-s", "-E", "-B", "/worker/isolation_probe.py"]
