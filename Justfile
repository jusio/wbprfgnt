set dotenv-load := true

# Make cargo-installed binaries available to all recipes
export PATH := env_var_or_default('HOME', '/home/vagrant') + "/.cargo/bin:" + env_var('PATH')

# list available commands
default:
    @just --list

# install required tools (run once after cloning)
setup:
    cargo install sqlx-cli --no-default-features --features postgres
    cargo install wasm-pack
    cargo install cargo-watch

# start postgres
db-up:
    docker compose up -d

# stop postgres
db-down:
    docker compose down

# apply database migrations (required before building — sqlx checks queries at compile time)
migrate:
    sqlx migrate run --source migrations

# regenerate .sqlx offline query cache (run after changing any sqlx::query! calls, commit the result)
prepare:
    cargo sqlx prepare --workspace

# build wasm (CARGO_TARGET_DIR=/tmp/target avoids VirtualBox shared-folder mmap issues)
wasm:
    CARGO_TARGET_DIR=/tmp/target wasm-pack build browser_pow --target web --release

# watch and rebuild wasm
wasm-watch:
    cargo watch -w browser_pow/src -x check -s "CARGO_TARGET_DIR=/tmp/target wasm-pack build browser_pow --target web --release"

# start dev server with hot reload
dev:
    cargo watch -w service/src -x check -x 'run -p service'

# run both dev server and wasm watch in parallel
dev-all:
    just wasm-watch & just dev

# build everything — migrate first so sqlx compile-time checks pass
build: wasm migrate
    cargo build --release -p service
