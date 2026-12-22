# syntax = docker/dockerfile-upstream:1.22.0-labs

ARG RUST_IMAGE
ARG SOURCE_DATE_EPOCH=0

# ─────────────────────────────────────────────────────────────────────────────
FROM ${RUST_IMAGE} AS deps

ARG SOURCE_DATE_EPOCH
ARG TARGETARCH

ARG TARGET=${TARGETARCH/amd64/x86_64}
ARG TARGET=${TARGET/arm64/aarch64}

ENV SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH}
ENV RUST_TARGET=${TARGET}-unknown-linux-musl

WORKDIR /build

RUN --mount=type=cache,target=/usr/local/cargo/registry \
  --mount=type=cache,target=/usr/local/cargo/git \
  cargo install --locked cargo-chef@0.1.78

COPY rust-toolchain.toml .
RUN rustup toolchain install --profile minimal

# ─────────────────────────────────────────────────────────────────────────────
FROM deps AS planner

COPY . .

RUN --mount=type=cache,target=/usr/local/cargo/registry \
  --mount=type=cache,target=/usr/local/cargo/git \
  cargo chef prepare --recipe-path recipe.json

# ─────────────────────────────────────────────────────────────────────────────
FROM deps AS builder

COPY --from=planner /build/recipe.json recipe.json

RUN --mount=type=cache,target=/usr/local/cargo/registry \
  --mount=type=cache,target=/usr/local/cargo/git \
  --mount=type=cache,target=/build/target \
  cargo chef cook --release --target ${RUST_TARGET} --package network-reconcile --recipe-path recipe.json

COPY . .

RUN --mount=type=cache,target=/usr/local/cargo/registry \
  --mount=type=cache,target=/usr/local/cargo/git \
  --mount=type=cache,target=/build/target \
  <<EOF
set -euo pipefail

cargo build --release --target ${RUST_TARGET} --locked -p network-reconcile --bins
cp target/${RUST_TARGET}/release/network-controller /network-controller
cp target/${RUST_TARGET}/release/network-executor /network-executor
EOF

# ─────────────────────────────────────────────────────────────────────────────
FROM scratch

COPY --link --from=builder /network-controller /network-controller
COPY --link --from=builder /network-executor   /network-executor
COPY --link                services/network-reconcile/network-controller.service /etc/services/network-controller.service
COPY --link                services/network-reconcile/network-executor.service   /etc/services/network-executor.service
COPY --link                services/network-reconcile/definitions/link.toml      /definitions/link.toml

LABEL org.opencontainers.image.title="network-reconcile"
LABEL org.opencontainers.image.description="Muak network reconciliation controller and executor"
LABEL org.opencontainers.image.source="https://github.com/muak-os/muak"
