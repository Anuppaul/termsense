FROM rust:bookworm@sha256:49b7b30d7c9511319995d1d5f6ad7a1859588064d6d8cb67dac487c548d71d86
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        apt bash binutils ca-certificates coreutils curl dbus docker.io dpkg e2fsprogs \
        file findutils gcc git grep iproute2 kmod make nodejs npm openssl \
        python3 sed systemd util-linux wget \
    && rm -rf /var/lib/apt/lists/*
