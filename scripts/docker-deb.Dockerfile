ARG UBUNTU_IMAGE=ubuntu:22.04
FROM ${UBUNTU_IMAGE}

ARG RUST_VERSION=1.93.0
ENV DEBIAN_FRONTEND=noninteractive
ENV PATH="/root/.cargo/bin:${PATH}"

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
        build-essential \
        pkg-config \
        libssl-dev \
        zlib1g-dev \
        liblzma-dev \
        cmake \
        clang \
        libclang-dev \
        protobuf-compiler \
        curl \
        ca-certificates \
        git \
        dpkg-dev \
        fakeroot \
        file \
 && rm -rf /var/lib/apt/lists/*

RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
      | sh -s -- -y --profile minimal --default-toolchain "${RUST_VERSION}"

RUN cargo install cargo-deb --version 3.7.0 --locked

WORKDIR /workspace
