**NOTE**: Main purpose of this project was to learn Rust and WASM. I thought this idea was funny, so I decided to actually implement it with some heavy Claude help. Don't use this for anything serious.

# wbprfgnt — Web Browser Proof-of-Work Nonce Generator

Rate limit requests by requiring proof-of-work before accepting them.
And by requests I don't mean HTTP requests, but any kind of request. For example:

- require proof-of-work before accepting a PR
- require proof-of-work before submitting a comment
- require proof-of-work before submitting a transaction

This repo provides a proof-of-work solver that runs in the browser (via WASM),
plus a simple server for storing and verifying completed proofs.

**Example flow:**
1. Somebody wants to submit a PR to your repo
2. You require a proof-of-work first — send them a link:
   `https://wbprfgnt-myuy7.ondigitalocean.app/proof/10000/my-repo%2Fpr-number%2Fcommit`
3. They open the link in a browser, click Start, and wait while their CPU does the work
4. Once done, the proof is automatically submitted and stored on the server
5. You verify the proof via the API before accepting the PR


Everything below is agent generated!

## How PoW is implemented

### Hash scheme

Each individual hash is:

```
SHA256("{token}:{difficulty}:{prev_nonce}:{nonce}")
```

where `prev_nonce` is `0` for the first hash in the chain, and the previous nonce for all subsequent ones. A hash is valid when its hex representation starts with at least `d` leading zeros (`d` being the hash difficulty).

### Chain decomposition

A single difficulty value is decomposed into a **chain of hashes** to keep any individual hash fast while still requiring significant total work.

The target work is `difficulty × 10,000` iterations. This is expressed as `q = ceil(target / 16^5)`, then written in base 16. Each hex digit `d_i` at position `i` means `d_i` hashes each requiring `5+i` leading zeros.

Examples:

| difficulty | target | q (hex) | chain |
|---|---|---|---|
| 1 | 10,000 | 0x1 | 1 × d5 |
| 1,000 | 10,000,000 | 0xA | 10 × d5 |
| 2,000 | 20,000,000 | 0x14 | 4 × d5 + 1 × d6 |
| 100,000 | 1,000,000,000 | 0x3CB | 11 × d5 + 12 × d6 + 3 × d7 |

Higher difficulties produce longer chains with harder individual hashes, not just more hashes at the same difficulty. A hash with more leading zeros than required is still valid — only the minimum is enforced.

### WASM solver

The browser solver (`browser_pow`) is compiled to WASM with wasm-pack. It exposes a single function:

```js
find_nonce(token, difficulty, hash_difficulty, prev_nonce, start, iterations)
```

The JS side runs this in batches of 500,000 iterations, yielding to the event loop between batches to keep the page responsive. Progress is saved to `localStorage` so the solver can be paused and resumed across page reloads.


## API

### `GET /proof/{difficulty}/{token}`

- **`Accept: application/json`** — returns the stored proof if found, `404` if not
- **Browser** — serves the interactive PoW solver page if unsolved, or the nonces if already solved

```
GET /proof/1000/my-token
Accept: application/json

200 OK
{"nonces": [12345678, 87654321, ...]}

404 Not Found
{"error": "No proof found"}
```

### `POST /proof/{difficulty}/{token}`

Submit a completed proof. Body must be a JSON array of nonces matching the chain length for the given difficulty.

```
POST /proof/1000/my-token
Content-Type: application/json
Accept: application/json

[12345678, 87654321, ...]

201 Created
{"message": "Proof set"}

409 Conflict
{"error": "Proof already set"}
```

**Constraints:**
- `difficulty`: 1–1,000,000
- `token`: max 1,000 characters, URL-encoded
- Each `(difficulty, token)` pair can only be solved once


## Building locally

### Prerequisites

- Rust (stable)
- Docker (for PostgreSQL)
- [`just`](https://github.com/casey/just)
- [`wasm-pack`](https://rustwasm.github.io/wasm-pack/)
- [`sqlx-cli`](https://github.com/launchbadge/sqlx/tree/main/sqlx-cli)

Install tools (run once after cloning):

```bash
just setup
```

### Running

```bash
# Start PostgreSQL
just db-up

# Build WASM + apply migrations + build service binary
just build

# For development with hot reload:
just dev-all
```

The server starts on `http://localhost:3000`.

### Environment

Set `DATABASE_URL` in a `.env` file:

```
DATABASE_URL=postgres://wbprfgnt:wbprfgnt@localhost:5432/wbprfgnt
```

### Note on VirtualBox shared folders

If building inside a VirtualBox VM, the WASM linker uses memory-mapped files which fail on VirtualBox shared folders. The `just wasm` recipe handles this automatically via `CARGO_TARGET_DIR=/tmp/target`.
