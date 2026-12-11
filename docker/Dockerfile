# Builds the Rust binaries. Targets: `server`, `worker`.
#   docker build -f docker/Dockerfile --target server -t rustmation-server .
FROM rust:1-slim AS build
WORKDIR /src
ARG RUSTMATION_BUILD_COMMIT
COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY proto proto
COPY examples examples
RUN rustup target add wasm32-wasip2
# A shared Cargo cache may contain artifacts from a checkout with newer source
# timestamps. Refresh the copied workspace sources before reusing that cache.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    find crates proto examples -type f -exec touch {} + \
    && cargo build --release --locked -p rustmation-server -p rustmation-worker \
    && cargo build --release --locked --target wasm32-wasip2 -p rustmation-code-plugin \
    && cp target/release/rustmation-server target/release/rustmation-worker /usr/local/bin/ \
    && cp target/wasm32-wasip2/release/rustmation_code_plugin.wasm /usr/local/bin/rustmation-code.wasm

FROM debian:trixie-slim AS runtime
ENV XDG_CACHE_HOME=/tmp/rustmation-cache
ENV RUSTMATION_CODE_COMPONENT=/usr/local/share/rustmation/code.wasm
COPY --from=build /usr/local/bin/rustmation-code.wasm /usr/local/share/rustmation/code.wasm
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates git \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 rustmation
USER rustmation

FROM runtime AS server
COPY --from=build /usr/local/bin/rustmation-server /usr/local/bin/
EXPOSE 8080
ENTRYPOINT ["rustmation-server"]

FROM runtime AS worker
COPY --from=build /usr/local/bin/rustmation-worker /usr/local/bin/
ENTRYPOINT ["rustmation-worker"]
