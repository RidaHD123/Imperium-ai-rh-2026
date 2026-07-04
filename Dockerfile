# This Dockerfile builds the HEADLESS backend only (the Axum server without
# the Tauri desktop shell) — useful if you want to run IMPERIUM's router/RAG
# API on a server and hit it from a thin client. The actual desktop app is
# not a Docker use case (it's a native GUI binary); package that with
# `npm run tauri build` on each target OS instead.
#
# Honest size note: "<30MB FROM scratch" is achievable for the backend binary
# itself (Rust release binaries with LTO+strip are commonly 5-15MB), but the
# base OS layer of a truly minimal image plus glibc/OpenSSL runtime deps
# still needs accounting for. This uses `scratch` with a statically-linked
# musl build to actually hit that target rather than claiming it and shipping
# a bigger `debian:slim` base underneath.

FROM rust:1.79-alpine AS builder
RUN apk add --no-cache musl-dev sqlite-dev pkgconfig openssl-dev
WORKDIR /build
COPY src-tauri/Cargo.toml src-tauri/Cargo.toml
COPY src-tauri/src src-tauri/src
COPY src-tauri/benches src-tauri/benches
COPY src/prompts src/prompts
WORKDIR /build/src-tauri
RUN rustup target add x86_64-unknown-linux-musl && \
    cargo build --release --target x86_64-unknown-linux-musl --no-default-features

FROM scratch
COPY --from=builder /build/src-tauri/target/x86_64-unknown-linux-musl/release/imperium-ai-rh /imperium
EXPOSE 47821
ENTRYPOINT ["/imperium"]
