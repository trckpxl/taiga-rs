//! OAuth2 flows for the supported services.
//!
//! Both flows mirror what Taiga v1 does (`src/sync/anilist_util.cpp`,
//! `src/sync/myanimelist_util.cpp`): open the service's authorize page in
//! the default browser and have the user paste the result back into a
//! dialog — no local HTTP server, no embedded web view.
//!
//! * **AniList** uses the implicit grant (`response_type=token`); the
//!   authorize page shows a token that the user copies. AniList tokens
//!   do not expire by default, so there is no refresh step.
//! * **MyAnimeList** uses the authorization code flow with PKCE
//!   (`code_challenge_method=plain`, exactly like v1): the user pastes
//!   the `code` from the redirect URL and the client exchanges it for an
//!   access + refresh token pair.

use serde::Deserialize;

use rand::Rng;

use crate::error::{Error, Result};
use crate::http::HttpClient;

/// AniList application ID registered by Taiga v1 (`anilist_util.cpp`).
pub const ANILIST_CLIENT_ID: u32 = 161;

/// MyAnimeList client ID registered by Taiga v1 (`myanimelist.h`).
pub const MAL_CLIENT_ID: &str = "f6e398095cf7525360276786ec4407bc";

/// MyAnimeList redirect URI registered with [`MAL_CLIENT_ID`].
pub const MAL_REDIRECT_URI: &str = "https://taiga.moe/api/myanimelist/auth";

const MAL_TOKEN_ENDPOINT: &str = "https://myanimelist.net/v1/oauth2/token";

/// Tokens returned by MyAnimeList's token endpoint.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct MalTokens {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: Option<u64>,
    #[serde(default = "default_token_type")]
    pub token_type: String,
}

fn default_token_type() -> String {
    "Bearer".to_string()
}

/// URL that starts AniList's implicit-grant flow.
///
/// After authorizing, AniList redirects to its own page showing the
/// access token; the user pastes that token into the app.
pub fn anilist_authorize_url() -> String {
    format!(
        "https://anilist.co/api/v2/oauth/authorize?client_id={ANILIST_CLIENT_ID}&response_type=token"
    )
}

/// Generates a PKCE verifier: 64 characters from the unreserved set,
/// the same size and alphabet v1 uses (`myanimelist_util.cpp`).
///
/// MAL is called with `code_challenge_method=plain`, so the challenge
/// equals the verifier.
pub fn generate_pkce_verifier() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
    let mut rng = rand::rng();
    (0..64)
        .map(|_| {
            let index = rng.random_range(0..ALPHABET.len());
            ALPHABET[index] as char
        })
        .collect()
}

/// URL that starts MyAnimeList's PKCE code flow.
pub fn mal_authorize_url(code_verifier: &str) -> String {
    let mut url =
        url::Url::parse("https://myanimelist.net/v1/oauth2/authorize").expect("valid URL");
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", MAL_CLIENT_ID)
        .append_pair("redirect_uri", MAL_REDIRECT_URI)
        .append_pair("code_challenge", code_verifier)
        .append_pair("code_challenge_method", "plain");
    url.to_string()
}

/// Exchanges an authorization code for an access + refresh token pair.
pub fn mal_exchange_code(code: &str, code_verifier: &str) -> Result<MalTokens> {
    let http = HttpClient::new();
    let tokens: MalTokens = http.post_form(
        MAL_TOKEN_ENDPOINT,
        &[
            ("client_id", MAL_CLIENT_ID),
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", MAL_REDIRECT_URI),
            ("code_verifier", code_verifier),
        ],
    )?;
    validate_tokens(tokens)
}

/// Exchanges a refresh token for a fresh access token pair.
pub fn mal_refresh(refresh_token: &str) -> Result<MalTokens> {
    let http = HttpClient::new();
    let tokens: MalTokens = http.post_form(
        MAL_TOKEN_ENDPOINT,
        &[
            ("client_id", MAL_CLIENT_ID),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
        ],
    )?;
    validate_tokens(tokens)
}

fn validate_tokens(tokens: MalTokens) -> Result<MalTokens> {
    if tokens.access_token.is_empty() {
        return Err(Error::Auth(
            "token endpoint returned no access token".into(),
        ));
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anilist_authorize_url_matches_v1() {
        assert_eq!(
            anilist_authorize_url(),
            "https://anilist.co/api/v2/oauth/authorize?client_id=161&response_type=token"
        );
    }

    #[test]
    fn pkce_verifier_shape() {
        let verifier = generate_pkce_verifier();
        assert_eq!(verifier.len(), 64);
        assert!(
            verifier
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-._~".contains(c)),
            "verifier must stay within the unreserved set"
        );
        // Randomness check: two verifiers must not collide.
        assert_ne!(verifier, generate_pkce_verifier());
    }

    #[test]
    fn mal_authorize_url_contains_pkce_params() {
        let url = mal_authorize_url("challenge123");
        let parsed = url::Url::parse(&url).unwrap();
        let params: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();
        assert_eq!(params["response_type"], "code");
        assert_eq!(params["client_id"], MAL_CLIENT_ID);
        assert_eq!(params["redirect_uri"], MAL_REDIRECT_URI);
        assert_eq!(params["code_challenge"], "challenge123");
        assert_eq!(params["code_challenge_method"], "plain");
    }

    #[test]
    fn parses_token_response() {
        let body = serde_json::json!({
            "token_type": "Bearer",
            "expires_in": 3600,
            "access_token": "abc123",
            "refresh_token": "def456"
        });
        let tokens: MalTokens = serde_json::from_value(body).unwrap();
        let tokens = validate_tokens(tokens).unwrap();
        assert_eq!(tokens.access_token, "abc123");
        assert_eq!(tokens.refresh_token.as_deref(), Some("def456"));
        assert_eq!(tokens.expires_in, Some(3600));
    }

    #[test]
    fn rejects_empty_access_token() {
        let body = serde_json::json!({"token_type": "Bearer", "access_token": ""});
        let tokens: MalTokens = serde_json::from_value(body).unwrap();
        assert!(matches!(validate_tokens(tokens), Err(Error::Auth(_))));
    }
}
