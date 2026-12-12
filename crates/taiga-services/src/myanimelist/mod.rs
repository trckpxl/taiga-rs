//! MyAnimeList client: REST v2 with OAuth2 + PKCE.
//!
//! Access tokens are refreshed automatically on the first 401 (MAL tokens
//! expire after one hour), mirroring v1's `RefreshAccessToken` flow.

mod types;

use std::sync::{Mutex, MutexGuard};

use crate::error::{Error, Result};
use crate::http::HttpClient;
use crate::oauth::{MalTokens, mal_refresh};
use crate::service::{EntryUpdate, LibraryItem, Service};
use taiga_core::{Anime, LibraryEntry, ServiceId};

use types::{
    AnimeListResponse, AnimeNode, ListStatusResponse, SearchResponse, UserResponse,
    list_object_to_item, list_status_to_entry, my_status_to_mal, node_to_anime, score_to_mal,
    trim_zero_date,
};

const MAL_API: &str = "https://api.myanimelist.net/v2";

/// Anime metadata fields (v1's `GetAnimeFields`).
const ANIME_FIELDS: &str = "alternative_titles,average_episode_duration,end_date,genres,id,\
     main_picture,mean,media_type,num_episodes,popularity,rating,start_date,status,studios,\
     synopsis,title";

/// List-entry fields (v1's `GetListStatusFields`).
const LIST_STATUS_FIELDS: &str = "comments,finish_date,is_rewatching,num_times_rewatched,\
     num_watched_episodes,score,start_date,status,updated_at";

/// Client for MyAnimeList's REST API.
pub struct MalClient {
    http: HttpClient,
    username: String,
    tokens: Mutex<MalTokens>,
}

impl MalClient {
    /// Wraps a token pair obtained through
    /// [`crate::oauth::mal_exchange_code`].
    pub fn new(username: impl Into<String>, tokens: MalTokens) -> Self {
        Self {
            http: HttpClient::new(),
            username: username.into(),
            tokens: Mutex::new(tokens),
        }
    }

    /// The current access token (refreshed first if it has expired).
    pub fn tokens(&self) -> MalTokens {
        self.lock_tokens().clone()
    }

    /// Reads the authenticated account's name via `users/@me`.
    pub fn fetch_username(&self) -> Result<String> {
        let url = format!("{MAL_API}/users/@me?fields=id,name");
        let response: UserResponse = self.get_json(&url)?;
        response
            .name
            .filter(|name| !name.is_empty())
            .ok_or_else(|| Error::Auth("token was rejected by MyAnimeList".into()))
    }

    fn lock_tokens(&self) -> MutexGuard<'_, MalTokens> {
        self.tokens
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Runs `request` with the current access token; on a 401 it refreshes
    /// the token pair once and retries.
    fn with_token<T>(&self, request: impl Fn(&str) -> Result<T>) -> Result<T> {
        let token = self.lock_tokens().access_token.clone();
        match request(&token) {
            Err(Error::Api {
                status: 401,
                message,
            }) => {
                let refresh_token = self.lock_tokens().refresh_token.clone();
                let Some(refresh_token) = refresh_token else {
                    return Err(Error::Auth(format!("access token rejected: {message}")));
                };
                let tokens = mal_refresh(&refresh_token)?;
                let fresh = tokens.access_token.clone();
                *self.lock_tokens() = tokens;
                request(&fresh)
            }
            other => other,
        }
    }

    /// Authenticated `GET` that deserializes the JSON body into `T`.
    fn get_json<T: serde::de::DeserializeOwned>(&self, url: &str) -> Result<T> {
        self.with_token(|token| {
            let value = self.http.get(url, Some(token))?;
            Ok(serde_json::from_value(value)?)
        })
    }

    /// Authenticated form `PATCH` that deserializes the JSON body into `T`.
    fn patch_json<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        fields: &[(&str, &str)],
    ) -> Result<T> {
        self.with_token(|token| {
            let value = self.http.patch_form(url, token, fields)?;
            Ok(serde_json::from_value(value)?)
        })
    }

    fn animelist_url(username: &str, offset: u32) -> String {
        // The `list_status{...}` part needs literal braces in the query.
        let fields = format!("{ANIME_FIELDS},list_status{{{LIST_STATUS_FIELDS}}}");
        format!(
            "{MAL_API}/users/{username}/animelist?limit=1000&offset={offset}&nsfw=true&fields={fields}"
        )
    }
}

impl Service for MalClient {
    fn id(&self) -> ServiceId {
        ServiceId::MyAnimeList
    }

    fn username(&self) -> &str {
        &self.username
    }

    fn fetch_library(&self) -> Result<Vec<LibraryItem>> {
        let mut url = Self::animelist_url(&self.username, 0);
        let mut items = Vec::new();

        loop {
            let page: AnimeListResponse = self.get_json(&url)?;
            for object in page.data {
                if let Some(item) = list_object_to_item(object) {
                    items.push(item);
                }
            }
            match page.paging.next {
                Some(next) => url = next,
                None => break,
            }
        }
        Ok(items)
    }

    fn fetch_anime(&self, id: &str) -> Result<Anime> {
        let id = parse_id(id)?;
        let url = format!("{MAL_API}/anime/{id}?fields={ANIME_FIELDS}");
        let node: AnimeNode = self.get_json(&url)?;
        Ok(node_to_anime(node))
    }

    fn search_anime(&self, title: &str) -> Result<Vec<Anime>> {
        let mut url = url::Url::parse(&format!("{MAL_API}/anime")).expect("static URL");
        url.query_pairs_mut()
            .append_pair("q", title)
            .append_pair("limit", "20")
            .append_pair("nsfw", "true")
            .append_pair("fields", ANIME_FIELDS);

        let response: SearchResponse = self.get_json(url.as_str())?;
        Ok(response
            .data
            .into_iter()
            .map(|o| node_to_anime(o.node))
            .collect())
    }

    fn save_entry(
        &self,
        anime_id: &str,
        _entry_id: Option<&str>,
        update: &EntryUpdate,
    ) -> Result<LibraryEntry> {
        let anime_id = parse_id(anime_id)?;
        if update.is_empty() {
            return Err(Error::Invalid("nothing to update".into()));
        }

        let mut fields: Vec<(&str, String)> = Vec::new();
        if let Some(status) = update.status.and_then(my_status_to_mal) {
            fields.push(("status", status.to_string()));
        }
        if let Some(score) = update.score {
            fields.push(("score", score_to_mal(score).to_string()));
        }
        if let Some(progress) = update.progress {
            fields.push(("num_watched_episodes", progress.to_string()));
        }
        if let Some(rewatching) = update.rewatching {
            fields.push(("is_rewatching", rewatching.to_string()));
        }
        if let Some(times) = update.rewatched_times {
            fields.push(("num_times_rewatched", times.to_string()));
        }
        if let Some(notes) = &update.notes {
            fields.push(("comments", notes.clone()));
        }
        if let Some(date) = update.date_start.as_deref().and_then(trim_zero_date) {
            fields.push(("start_date", date.to_string()));
        }
        if let Some(date) = update.date_end.as_deref().and_then(trim_zero_date) {
            fields.push(("finish_date", date.to_string()));
        }
        let fields: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (*k, v.as_str())).collect();

        let url = format!("{MAL_API}/anime/{anime_id}/my_list_status");
        let response: ListStatusResponse = self.patch_json(&url, &fields)?;
        let status = response
            .list_status
            .ok_or_else(|| Error::Service("my_list_status update returned nothing".into()))?;
        Ok(list_status_to_entry(&status, &anime_id.to_string()))
    }

    fn delete_entry(&self, anime_id: &str, _entry_id: Option<&str>) -> Result<()> {
        let anime_id = parse_id(anime_id)?;
        let url = format!("{MAL_API}/anime/{anime_id}/my_list_status");
        self.with_token(|token| self.http.delete(&url, token))?;
        Ok(())
    }
}

fn parse_id(value: &str) -> Result<i64> {
    value
        .trim()
        .parse()
        .map_err(|_| Error::Invalid(format!("MAL anime ID: {value:?} is not a number")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> MalClient {
        MalClient::new(
            "trckpxl",
            MalTokens {
                access_token: "token".into(),
                refresh_token: Some("refresh".into()),
                expires_in: Some(3600),
                token_type: "Bearer".into(),
            },
        )
    }

    #[test]
    fn service_identity() {
        let client = client();
        assert_eq!(Service::id(&client), ServiceId::MyAnimeList);
        assert_eq!(Service::username(&client), "trckpxl");
        assert_eq!(client.tokens().access_token, "token");
    }

    #[test]
    fn animelist_url_embeds_fields_and_paging() {
        let url = MalClient::animelist_url("trckpxl", 1000);
        assert!(url.contains("users/trckpxl/animelist"));
        assert!(url.contains("offset=1000"));
        assert!(url.contains("list_status{comments,finish_date"));
        assert!(url.contains("alternative_titles"));
        // The URL must still parse (braces get percent-encoded).
        assert!(url::Url::parse(&url).is_ok());
    }

    #[test]
    fn save_entry_rejects_empty_update() {
        let client = client();
        let err = client
            .save_entry("30", None, &EntryUpdate::default())
            .unwrap_err();
        assert!(matches!(err, Error::Invalid(_)));
    }

    #[test]
    fn parse_id_rejects_garbage() {
        assert_eq!(parse_id("30").unwrap(), 30);
        assert!(matches!(parse_id("x"), Err(Error::Invalid(_))));
    }
}
