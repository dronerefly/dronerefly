//! What must not be guessed: tokens and passwords.

use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

/// A token of 32 random bytes, that can be put in an address
pub fn token() -> String {
    BASE64_URL_SAFE_NO_PAD.encode(random::<32>())
}

/// What an account is known by for ever, in the flights it adds
pub fn id() -> String {
    BASE64_URL_SAFE_NO_PAD.encode(random::<16>())
}

/// A code short enough to be typed: 50 bits, without the letters taken for another
pub fn code() -> String {
    const LETTERS: &[u8; 32] = b"abcdefghjkmnpqrstuvwxyz023456789";
    let letters = random::<10>().map(|byte| char::from(LETTERS[usize::from(byte % 32)]));
    let (first, last) = letters.split_at(5);
    format!("{}-{}", String::from_iter(first), String::from_iter(last))
}

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    // A server without it can keep nothing safe
    getrandom::fill(&mut bytes).expect("the system gives random numbers");
    bytes
}

/// What is kept of a token. It is random: a fast hash is enough.
pub fn hash(token: &str) -> String {
    dronerefly_flight_log::sha256(token.as_bytes())
}

/// Whether a verifier is that of a challenge, by the method `S256`
pub fn answers(verifier: &str, challenge: &str) -> bool {
    BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(verifier)) == challenge
}

/// What is kept of a password: Argon2id. It takes some 20 MB and tens of milliseconds, on purpose.
pub fn hash_password(password: &str) -> Option<String> {
    let hash = Argon2::default().hash_password(password.as_bytes());
    hash.ok().map(|hash| hash.to_string())
}

pub fn is_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|hash| {
        let argon = Argon2::default();
        argon.verify_password(password.as_bytes(), &hash).is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_is_known_by_its_hash_alone() {
        let hash = hash_password("correct horse").unwrap();
        assert!(hash.starts_with("$argon2id$"));
        assert!(is_password("correct horse", &hash));
        assert!(!is_password("Correct horse", &hash));
        assert!(!is_password("", "") && !is_password("a", "nonsense"));
        assert_ne!(hash_password("correct horse").unwrap(), hash);
    }

    #[test]
    fn a_challenge_is_that_of_its_verifier() {
        // The example of RFC 7636
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert!(answers(verifier, challenge));
        assert!(!answers(challenge, challenge));
    }
}
