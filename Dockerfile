# ── Stage 1: build WASM ──────────────────────────────────────────────────────
FROM rust:1.93-slim AS wasm-builder

RUN rustup target add wasm32-unknown-unknown \
 && cargo install wasm-pack

WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY browser_pow/ ./browser_pow/
COPY service/ ./service/

RUN wasm-pack build browser_pow --target web --release

FROM rust:1.93-slim AS service-builder

WORKDIR /build
COPY . .
COPY --from=wasm-builder /build/browser_pow/pkg ./browser_pow/pkg

ENV SQLX_OFFLINE=true

RUN cargo build --release -p service

FROM debian:bookworm-slim

RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/*

WORKDIR /app

COPY --from=service-builder /build/target/release/service ./server
COPY --from=wasm-builder /build/browser_pow/pkg  ./browser_pow/pkg
COPY service/static/ ./service/static/

EXPOSE 3000
CMD ["./server"]
