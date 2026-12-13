//! Thin synchronous HTTP wrapper over [`ureq`].
//!
//! Centralizes bearer-token handling, JSON decoding and the extraction of
//! error messages from AniList's GraphQL and MyAnimeList's REST error
//! bodies.

use serde_json::Value;

use crate::error::{Error, Result};

/// A configured [`ureq`] agent shared by all clients.
///
/// `http_status_as_error(false)` makes non-2xx responses come back as
/// normal responses so the error body (which carries the service's own
/// message) can be read.
pub(crate) struct HttpClient {
    agent: ureq::Agent,
}

impl HttpClient {
    pub(crate) fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .new_agent();
        Self { agent }
    }

    pub(crate) fn get<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        token: Option<&str>,
    ) -> Result<T> {
        let mut request = self.agent.get(url);
        if let Some(token) = token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        finish(request.call())
    }

    pub(crate) fn post_json<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        token: Option<&str>,
        body: &Value,
    ) -> Result<T> {
        let mut request = self
            .agent
            .post(url)
            .header("Content-Type", "application/json");
        if let Some(token) = token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        finish(request.send_json(body))
    }

    /// `application/x-www-form-urlencoded` POST (OAuth token endpoint).
    pub(crate) fn post_form<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        fields: &[(&str, &str)],
    ) -> Result<T> {
        finish(self.agent.post(url).send_form(fields.iter().copied()))
    }

    /// `application/x-www-form-urlencoded` PATCH (MAL list updates).
    pub(crate) fn patch_form<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        token: &str,
        fields: &[(&str, &str)],
    ) -> Result<T> {
        finish(
            self.agent
                .patch(url)
                .header("Authorization", format!("Bearer {token}"))
                .send_form(fields.iter().copied()),
        )
    }

    /// Discards the response body (MAL deletes answer with an empty body).
    pub(crate) fn delete(&self, url: &str, token: &str) -> Result<()> {
        let _: Value = finish(
            self.agent
                .delete(url)
                .header("Authorization", format!("Bearer {token}"))
                .call(),
        )?;
        Ok(())
    }
}

fn finish<T: serde::de::DeserializeOwned>(
    response: std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<T> {
    let response = response.map_err(|e| Error::Http(e.to_string()))?;
    let status = response.status().as_u16();
    let body = response
        .into_body()
        .read_to_string()
        .map_err(|e| Error::Http(e.to_string()))?;

    if (200..300).contains(&status) {
        if body.trim().is_empty() {
            // `Value::Null` covers the empty-body case for `Value`
            // callers; other targets (e.g. `()`) accept it too.
            return Ok(serde_json::from_str("null")?);
        }
        return Ok(serde_json::from_str(&body)?);
    }

    Err(Error::Api {
        status,
        message: extract_message(&body),
    })
}

/// Pulls the most useful error string out of a service's error body.
fn extract_message(body: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(body) {
        // AniList GraphQL: {"errors":[{"message":"..."}]}
        if let Some(message) = value
            .get("errors")
            .and_then(Value::as_array)
            .and_then(|errors| errors.first())
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
        {
            return message.to_string();
        }
        // MyAnimeList: {"error":"invalid_request","message":"..."}
        if let Some(message) = value.get("message").and_then(Value::as_str) {
            if let Some(error) = value.get("error").and_then(Value::as_str)
                && error != message
            {
                return format!("{error}: {message}");
            }
            return message.to_string();
        }
        if let Some(error) = value.get("error").and_then(Value::as_str) {
            return error.to_string();
        }
    }

    // Last resort: a truncated raw body (often HTML from a proxy).
    let mut message = body.trim().chars().take(200).collect::<String>();
    if message.len() >= 200 {
        message.push('…');
    }
    if message.is_empty() {
        "empty response".to_string()
    } else {
        message
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_anilist_graphql_error() {
        let body = r#"{"errors":[{"message":"Invalid token","status":400}],"data":null}"#;
        assert_eq!(extract_message(body), "Invalid token");
    }

    #[test]
    fn extracts_mal_error() {
        let body = r#"{"error":"invalid_request","message":"The grant type is invalid."}"#;
        assert_eq!(
            extract_message(body),
            "invalid_request: The grant type is invalid."
        );
    }

    #[test]
    fn extracts_mal_error_without_message() {
        assert_eq!(
            extract_message(r#"{"error":"invalid_client"}"#),
            "invalid_client"
        );
    }

    #[test]
    fn falls_back_to_raw_body() {
        assert_eq!(extract_message("<html>oops</html>"), "<html>oops</html>");
        assert_eq!(extract_message(""), "empty response");
    }
}
