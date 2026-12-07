# syntax=docker/dockerfile:1.7

ARG RUST_VERSION=1.93.0
FROM rust:${RUST_VERSION}-bookworm AS builder

# libsql/tonic and the bundled SQLite build need a C toolchain; rustls means
# OpenSSL is optional but keeps the build tolerant of transitive dependencies.
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
        build-essential \
        pkg-config \
        libssl-dev \
        zlib1g-dev \
        cmake \
        clang \
        libclang-dev \
        protobuf-compiler \
 && rm -rf /var/lib/apt/lists/*

WORKDIR /app

COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY migrations ./migrations
COPY web ./web

# Remote Turso support is opt-in (it pulls libsql's older TLS stack):
#   docker build --build-arg CARGO_FEATURES=turso-remote ...
ARG CARGO_FEATURES=""
RUN cargo build --release --locked ${CARGO_FEATURES:+--features "$CARGO_FEATURES"}

FROM node:22-bookworm-slim AS runtime

# The QwenCloud adapter shells out to the official `bl` CLI. Pin the version
# verified with the server (2.18.2).
ARG BAILIAN_CLI_VERSION=2.18.2

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
        ca-certificates \
        tini \
 && npm install --global --omit=dev "bailian-cli@${BAILIAN_CLI_VERSION}" \
 && npm cache clean --force \
 && rm -rf /var/lib/apt/lists/*

RUN groupadd --system --gid 10001 llmstats \
 && useradd --system \
        --uid 10001 \
        --gid 10001 \
        --home-dir /var/lib/llm-stats \
        --create-home \
        --shell /usr/sbin/nologin \
        llmstats \
 && install -d -o llmstats -g llmstats -m 0750 /var/lib/llm-stats/qwen

COPY --from=builder /app/target/release/llm-stats-server /usr/local/bin/llm-stats-server
COPY docker-entrypoint.sh /usr/local/bin/docker-entrypoint.sh
RUN chmod 0755 /usr/local/bin/docker-entrypoint.sh

ENV HOME=/var/lib/llm-stats \
    BIND_ADDR=0.0.0.0:8080 \
    RUST_LOG=llm_stats_server=info,tower_http=warn

EXPOSE 8080

USER llmstats
WORKDIR /var/lib/llm-stats

ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/docker-entrypoint.sh"]
CMD ["/usr/local/bin/llm-stats-server"]
