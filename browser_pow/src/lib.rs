use sha2::{Digest, Sha256};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct ReturnValue {
    pub nonce: Option<u64>,
    pub iterations: u64,
}

/// Find a nonce such that SHA256("{token}:{user_difficulty}:{prev_nonce}:{nonce}")
/// starts with `hash_difficulty` leading hex zeros.
#[wasm_bindgen]
pub fn find_nonce(
    token: &str,
    user_difficulty: u32,
    hash_difficulty: u32,
    prev_nonce: u64,
    start: u64,
    iterations: u64,
) -> ReturnValue {
    // not sure if this is the most efficient way to check the prefix, but good enough for now
    let prefix = "0".repeat(hash_difficulty as usize);
    let mut nonce: u64 = start;
    loop {
        let input = format!("{token}:{user_difficulty}:{prev_nonce}:{nonce}");
        let hash = format!("{:x}", Sha256::digest(input.as_bytes()));
        if hash.starts_with(&prefix) {
            return ReturnValue {
                nonce: Some(nonce),
                iterations: nonce - start,
            };
        }
        if nonce >= start + iterations {
            return ReturnValue {
                nonce: None,
                iterations: nonce - start,
            };
        }
        nonce += 1;
    }
}
