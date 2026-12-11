# Builds the Rust binaries. Targets: `server`, `worker`.
#   docker build -f docker/Dockerfile --target server -t wormation-server .
FROM rust:1-slim AS build
WORKDIR /src
ARG WORMATION_BUILD_COMMIT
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
    && cargo build --release --locked -p wormation-server -p wormation-worker \
    && cargo build --release --locked --target wasm32-wasip2 -p wormation-code-plugin \
    && cp target/release/wormation-server target/release/wormation-worker /usr/local/bin/ \
    && cp target/wasm32-wasip2/release/wormation_code_plugin.wasm /usr/local/bin/wormation-code.wasm

FROM debian:trixie-slim AS runtime
ENV XDG_CACHE_HOME=/tmp/wormation-cache
ENV WORMATION_CODE_COMPONENT=/usr/local/share/wormation/code.wasm
COPY --from=build /usr/local/bin/wormation-code.wasm /usr/local/share/wormation/code.wasm
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates git \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 wormation
USER wormation

FROM runtime AS server
COPY --from=build /usr/local/bin/wormation-server /usr/local/bin/
EXPOSE 8080
ENTRYPOINT ["wormation-server"]

FROM runtime AS worker
COPY --from=build /usr/local/bin/wormation-worker /usr/local/bin/
ENTRYPOINT ["wormation-worker"]
