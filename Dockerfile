# syntax=docker/dockerfile:1
# Builder: pinned by tag and digest (like the runtime); updating either pin is deliberate.
FROM rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85 AS builder
WORKDIR /app
# Only what the build needs; cmake is deliberately absent (verified on x86_64 Linux glibc).
RUN apt-get update \
    && apt-get install -y --no-install-recommends build-essential pkg-config \
    && rm -rf /var/lib/apt/lists/*
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY src ./src
COPY server ./server
RUN cargo build --release --locked -p opp-server

# Runtime: distroless, nonroot (uid 65532), includes the system CA certificates.
FROM gcr.io/distroless/cc-debian12:nonroot@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f
COPY --from=builder /app/target/release/opp /usr/local/bin/opp
ENV OPP_BIND=0.0.0.0:8080 \
    OPP_LOG_LEVEL=info
EXPOSE 8080
USER 65532
ENTRYPOINT ["/usr/local/bin/opp"]
