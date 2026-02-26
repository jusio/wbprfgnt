use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Response, StatusCode};
use axum::response::{Html, IntoResponse};
use axum::{Json, Router, routing::get};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tower_http::services::{ServeDir, ServeFile};

#[derive(Clone)]
struct AppState {
    pub db: PgPool,
}

const MIN_DIFFICULTY: i32 = 1;
const MAX_DIFFICULTY: i32 = 1_000_000;
const MAX_CHALLENGE_SIZE: usize = 1000;

/// Base hash difficulty: minimum leading zeros for any single hash in a chain.
const BASE_HASH_D: u32 = 5;
/// Expected iterations for one hash at BASE_HASH_D: 16^5 = 1,048,576.
const BASE_UNIT: u64 = 1_048_576;

fn validate_params(difficulty: i32, challenge: &str) -> Option<String> {
    if difficulty < MIN_DIFFICULTY || difficulty > MAX_DIFFICULTY {
        return Some(format!(
            "Invalid difficulty, must be between {MIN_DIFFICULTY} and {MAX_DIFFICULTY}"
        ));
    }
    if challenge.chars().count() > MAX_CHALLENGE_SIZE {
        return Some(format!(
            "Challenge too long, max {MAX_CHALLENGE_SIZE} characters"
        ));
    }
    None
}

/// Decompose `difficulty` into a minimum-length chain of hashes.
///
/// Returns `Vec<(hash_difficulty, count)>` in ascending `hash_difficulty` order.
/// E.g., difficulty=1000 → [(5, 10)]: ten hashes each requiring 5 leading zeros.
/// E.g., difficulty=2000 → [(5, 4), (6, 1)]: four d5 hashes then one d6 hash.
///
/// Algorithm: target = difficulty × 10,000 iterations;
///   q = ceil(target / 16^5); write q in base 16.
///   Digit d_i at hex position i → d_i hashes at difficulty (5+i).
fn decompose(difficulty: i32) -> Vec<(u32, u32)> {
    let target = difficulty as u64 * 10_000;
    let q = target.div_ceil(BASE_UNIT);

    let mut result = Vec::new();
    let mut remaining = q;
    let mut level = 0u32;

    while remaining > 0 {
        let digit = (remaining % 16) as u32;
        if digit > 0 {
            result.push((BASE_HASH_D + level, digit));
        }
        remaining /= 16;
        level += 1;
    }

    result
}

fn verify_proof(
    token: &str,
    nonce: u64,
    user_difficulty: i32,
    hash_difficulty: u32,
    prev_nonce: u64,
) -> bool {
    let input = format!("{token}:{user_difficulty}:{prev_nonce}:{nonce}");
    let hash = format!("{:x}", Sha256::digest(input.as_bytes()));
    hash.chars().take_while(|&c| c == '0').count() >= hash_difficulty as usize
}

fn verify_nonce_chain(token: &str, user_difficulty: i32, nonces: &[u64], spec: &[u32]) -> bool {
    let mut prev_nonce: u64 = 0;
    for (&nonce, &hash_d) in nonces.iter().zip(spec.iter()) {
        if !verify_proof(token, nonce, user_difficulty, hash_d, prev_nonce) {
            return false;
        }
        prev_nonce = nonce;
    }
    true
}


enum InsertProofError {
    AlreadyExists,
    Db(sqlx::Error),
}

async fn db_get_proof(db: &PgPool, difficulty: i32, token: &str) -> Option<Vec<u64>> {
    sqlx::query_scalar!(
        "SELECT nonce FROM proofs WHERE difficulty = $1 AND token = $2",
        difficulty,
        token,
    )
    .fetch_optional(db)
    .await
    .map_err(|e| tracing::error!("DB error in db_get_proof: {e}"))
    .ok()
    .flatten()
    .map(|nonces| nonces.into_iter().map(|n| n as u64).collect())
}

async fn db_insert_proof(
    db: &PgPool,
    difficulty: i32,
    token: &str,
    nonces: &[u64],
) -> Result<(), InsertProofError> {
    let nonces_i64: Vec<i64> = nonces.iter().map(|&n| n as i64).collect();
    sqlx::query!(
        "INSERT INTO proofs (difficulty, token, nonce) VALUES ($1, $2, $3)",
        difficulty,
        token,
        &nonces_i64,
    )
    .execute(db)
    .await
    .map(|_| ())
    .map_err(|e| match e {
        sqlx::Error::Database(ref dbe) if dbe.constraint() == Some("proofs_pkey") => {
            InsertProofError::AlreadyExists
        }
        e => InsertProofError::Db(e),
    })
}

fn wants_json(headers: &HeaderMap) -> bool {
    headers
        .get(axum::http::header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|s| s.contains("application/json"))
}

fn error_response(status: StatusCode, message: &str, json: bool) -> Response<Body> {
    if json {
        (status, Json(json!({"error": message}))).into_response()
    } else {
        (
            status,
            Html(format!(
                "<html><body><p>{}</p></body></html>",
                html_escape::encode_text(message)
            )),
        )
            .into_response()
    }
}


fn pow_page() -> &'static str {
    // figure out if this can also be served as static file
    r#"<!DOCTYPE html>
<html>
<head>
  <meta charset="utf-8">
  <title>Proof of Work</title>
</head>
<body>
  <h1>Proof of Work</h1>
  <p>Challenge: <code id="challenge"></code></p>
  <p>Difficulty: <span id="difficulty"></span> &mdash; <span id="chain-info"></span></p>
  <p id="status">Press Start to begin.</p>
  <button id="btn">Start</button>
  <script type="module">
    import init, { find_nonce } from '/js/browser_pow.js';
    await init();

    // Read difficulty and token from the URL. Path: /proof/{difficulty}/{token}
    const [, , rawDifficulty, rawToken] = window.location.pathname.split('/');
    const DIFFICULTY  = parseInt(rawDifficulty, 10);
    const TOKEN       = decodeURIComponent(rawToken);
    const BATCH       = 500_000n;
    const STORAGE_KEY = `pow_${DIFFICULTY}_${TOKEN}`;

    // Mirror server decompose/chainSpec logic.
    function decompose(difficulty) {
      const BASE_D    = 5;
      const BASE_UNIT = 16 ** BASE_D; // 1,048,576
      const target    = difficulty * 10_000;
      let q = Math.ceil(target / BASE_UNIT);
      const result = [];
      let level = 0;
      while (q > 0) {
        const digit = q % 16;
        if (digit > 0) result.push({ hashDifficulty: BASE_D + level, count: digit });
        q = Math.floor(q / 16);
        level++;
      }
      return result;
    }

    function chainSpec(difficulty) {
      const positions = [];
      for (const { hashDifficulty, count } of decompose(difficulty))
        for (let i = 0; i < count; i++) positions.push(hashDifficulty);
      return positions;
    }

    function describeChain(difficulty) {
      return decompose(difficulty)
        .map(({ hashDifficulty, count }) => `${count}\xd7d${hashDifficulty}`)
        .join(' + ');
    }

    const CHAIN = chainSpec(DIFFICULTY);

    document.getElementById('challenge').textContent  = TOKEN;
    document.getElementById('difficulty').textContent = DIFFICULTY;
    document.getElementById('chain-info').textContent =
      `${CHAIN.length} hash${CHAIN.length !== 1 ? 'es' : ''}: ${describeChain(DIFFICULTY)}`;

    const status = document.getElementById('status');
    const btn    = document.getElementById('btn');

    let running   = false;
    let nonces    = [];
    let prevNonce = 0n;
    let start     = 0n;

    try {
      const saved = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '{}');
      nonces    = (saved.nonces ?? []).map(n => BigInt(n));
      prevNonce = nonces.length > 0 ? nonces[nonces.length - 1] : 0n;
      start     = BigInt(saved.start ?? '0');
    } catch {
      localStorage.removeItem(STORAGE_KEY);
    }

    function saveProgress() {
      localStorage.setItem(STORAGE_KEY, JSON.stringify({
        nonces: nonces.map(n => n.toString()),
        start:  start.toString(),
      }));
    }

    if (nonces.length === CHAIN.length) {
      status.textContent = `All ${CHAIN.length} hash${CHAIN.length !== 1 ? 'es' : ''} found. Press Submit to send.`;
      btn.textContent    = 'Submit';
    } else if (nonces.length > 0 || start > 0n) {
      status.textContent = `Found ${nonces.length}/${CHAIN.length} hashes, paused at ${start.toLocaleString()} tries.`;
      btn.textContent    = 'Resume';
    }

    async function runLoop() {
      while (running) {
        if (nonces.length >= CHAIN.length) {
          running = false;
          localStorage.removeItem(STORAGE_KEY);
          btn.disabled = true;
          status.textContent = `Submitting ${CHAIN.length} hash${CHAIN.length !== 1 ? 'es' : ''}\u2026`;

          const res = await fetch(window.location.pathname, {
            method:  'POST',
            headers: { 'Content-Type': 'application/json', 'Accept': 'application/json' },
            body:    JSON.stringify(nonces.map(n => Number(n))),
          });

          const body = await res.json();
          status.textContent = res.ok
            ? `\u2713 Proof accepted! ${CHAIN.length} hash${CHAIN.length !== 1 ? 'es' : ''} verified.`
            : `Submission failed (${res.status}): ${body.error}`;
          return;
        }

        const pos   = nonces.length;
        const hashD = CHAIN[pos];
        status.textContent =
          `Finding hash ${pos + 1}/${CHAIN.length} (d${hashD})\u2026 ${start.toLocaleString()} tried`;

        const result = find_nonce(TOKEN, DIFFICULTY, hashD, prevNonce, start, BATCH);

        if (result.nonce !== undefined) {
          nonces.push(result.nonce);
          prevNonce = result.nonce;
          start     = 0n;
          saveProgress();
        } else {
          start += BATCH;
          saveProgress();
          // Yield to event loop so the page stays responsive
          await new Promise(r => setTimeout(r, 0));
        }
      }

      // Reached here because running was set to false (pause)
      btn.textContent    = 'Resume';
      btn.disabled       = false;
      status.textContent = `Found ${nonces.length}/${CHAIN.length} hashes, paused at ${start.toLocaleString()} tried.`;
    }

    btn.addEventListener('click', () => {
      if (running) {
        // Request pause — disable button until the current batch finishes
        running         = false;
        btn.textContent = 'Pausing\u2026';
        btn.disabled    = true;
      } else {
        // Start / Resume / Submit
        running         = true;
        btn.textContent = nonces.length >= CHAIN.length ? 'Submitting\u2026' : 'Pause';
        runLoop();
      }
    });
  </script>
</body>
</html>"#
}

// ---------------------------------------------------------------------------
// Handlers — parse request, call logic/db, format response
// ---------------------------------------------------------------------------

async fn has_proof(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((difficulty, token)): Path<(i32, String)>,
) -> Response<Body> {
    let json = wants_json(&headers);

    if let Some(msg) = validate_params(difficulty, &token) {
        return error_response(StatusCode::BAD_REQUEST, &msg, json);
    }

    match db_get_proof(&state.db, difficulty, &token).await {
        Some(nonces) => {
            if json {
                (StatusCode::OK, Json(json!({"nonces": nonces}))).into_response()
            } else {
                let nonces_str = nonces
                    .iter()
                    .map(|n| n.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                (
                    StatusCode::OK,
                    Html(format!(
                        "<html><body><p>Nonces: {nonces_str}</p></body></html>"
                    )),
                )
                    .into_response()
            }
        }
        None => {
            if json {
                error_response(StatusCode::NOT_FOUND, "No proof found", json)
            } else {
                (StatusCode::OK, Html(pow_page())).into_response()
            }
        }
    }
}

async fn set_proof(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((difficulty, token)): Path<(i32, String)>,
    body: String,
) -> Response<Body> {
    let json = wants_json(&headers);

    if let Some(msg) = validate_params(difficulty, &token) {
        return error_response(StatusCode::BAD_REQUEST, &msg, json);
    }

    let Ok(nonces) = serde_json::from_str::<Vec<u64>>(&body) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "Body must be a JSON array of nonces",
            json,
        );
    };

    let spec: Vec<_> = decompose(difficulty)
        .into_iter()
        .flat_map(|(hash_d, count)| (0..count).map(move |_| hash_d))
        .collect();

    if nonces.len() != spec.len() {
        return error_response(
            StatusCode::BAD_REQUEST,
            &format!(
                "Expected {} nonces for difficulty {difficulty}, got {}",
                spec.len(),
                nonces.len()
            ),
            json,
        );
    }

    if !verify_nonce_chain(&token, difficulty, &nonces, &spec) {
        return error_response(StatusCode::BAD_REQUEST, "Proof chain is not valid", json);
    }

    match db_insert_proof(&state.db, difficulty, &token, &nonces).await {
        Ok(()) => {
            let response = if json {
                Json(json!({"message": "Proof set"})).into_response()
            } else {
                Html("<html><body><p>Proof set</p></body></html>").into_response()
            };
            (StatusCode::CREATED, response).into_response()
        }
        Err(InsertProofError::AlreadyExists) => {
            error_response(StatusCode::CONFLICT, "Proof already set", json)
        }
        Err(InsertProofError::Db(e)) => {
            tracing::error!("DB error in set_proof: {e}");
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "Internal error", json)
        }
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();

    let database_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://wbprfgnt:wbprfgnt@localhost:5432/wbprfgnt".to_string());

    let db = PgPool::connect(&database_url)
        .await
        .expect("Failed to connect to database");

    sqlx::migrate!("../migrations")
        .run(&db)
        .await
        .expect("Failed to run migrations");

    let app = Router::new()
        .route_service("/", ServeFile::new("service/static/index.html"))
        .nest_service("/js", ServeDir::new("browser_pow/pkg"))
        .route(
            "/proof/{difficulty}/{token}",
            get(has_proof).post(set_proof),
        )
        .with_state(AppState { db });

    let listener = tokio::net::TcpListener::bind("0.0.0.0:3000").await.unwrap();
    tracing::info!("Listening on http://0.0.0.0:3000");
    let _ = axum::serve(listener, app).await;
}
