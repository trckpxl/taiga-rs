//! AniList client: GraphQL over HTTPS with a bearer token.
//!
//! Authentication follows Taiga v1's implicit grant
//! (`oauth::anilist_authorize_url`): the user pastes the access token,
//! which never expires unless revoked on anilist.co.

mod types;

use serde_json::{Value, json};

use crate::error::{Error, Result};
use crate::http::HttpClient;
use crate::service::{EntryUpdate, LibraryItem, Service};
use taiga_core::{Anime, LibraryEntry, MyStatus, ServiceId};

use types::{
    CollectionData, DeleteMediaListEntryData, GraphQlResponse, MediaData, PageData,
    SaveMediaListEntryData, ViewerData, date_to_fuzzy_json, media_list_to_item, media_to_anime,
    status_to_anilist,
};

const GRAPHQL_ENDPOINT: &str = "https://graphql.anilist.co";

/// Fields requested for every `Media` node (v1's `MediaFields.gql`, plus
/// `rating` which v1 never asked for).
const MEDIA_FIELDS: &str = r#"
  id
  idMal
  title { romaji english native userPreferred }
  format
  status
  rating
  description
  startDate { year month day }
  endDate { year month day }
  episodes
  duration
  countryOfOrigin
  trailer { id site }
  updatedAt
  coverImage { large }
  genres
  synonyms
  averageScore
  popularity
  studios { edges { isMain node { name } } }
  nextAiringEpisode { airingAt episode }
"#;

/// Fields requested for every `MediaList` node (v1's `MediaListFields.gql`).
const MEDIA_LIST_FIELDS: &str = r#"
  id
  status
  score(format: POINT_100)
  progress
  repeat
  private
  notes
  startedAt { year month day }
  completedAt { year month day }
  updatedAt
"#;

const QUERY_VIEWER: &str = "{ Viewer { id name } }";

const QUERY_MEDIA_LIST_COLLECTION: &str = r#"
query ($userName: String!) {
  MediaListCollection(userName: $userName, type: ANIME) {
    lists {
      entries {
        mediaListFields
        media { mediaFields }
      }
    }
  }
}
"#;

const QUERY_MEDIA: &str = r#"
query ($id: Int!) {
  Media(id: $id, type: ANIME) {
    mediaFields
  }
}
"#;

const QUERY_SEARCH: &str = r#"
query ($query: String!) {
  Page {
    media(search: $query, type: ANIME, perPage: 20) {
      mediaFields
    }
  }
}
"#;

const MUTATION_SAVE: &str = r#"
mutation (
    $id: Int,
    $mediaId: Int,
    $status: MediaListStatus,
    $scoreRaw: Int,
    $progress: Int,
    $repeat: Int,
    $notes: String,
    $startedAt: FuzzyDateInput,
    $completedAt: FuzzyDateInput,
    $private: Boolean) {
  SaveMediaListEntry(
      id: $id,
      mediaId: $mediaId,
      status: $status,
      scoreRaw: $scoreRaw,
      progress: $progress,
      repeat: $repeat,
      notes: $notes,
      startedAt: $startedAt,
      completedAt: $completedAt,
      private: $private) {
    mediaListFields
    media { mediaFields }
  }
}
"#;

const MUTATION_DELETE: &str = r#"
mutation ($id: Int!) {
  DeleteMediaListEntry(id: $id) { deleted }
}
"#;

/// Client for AniList's GraphQL API.
pub struct AniListClient {
    http: HttpClient,
    token: String,
    username: String,
}

impl AniListClient {
    /// Wraps an access token obtained through
    /// [`crate::oauth::anilist_authorize_url`].
    ///
    /// `username` is the account the token belongs to; use
    /// [`AniListClient::fetch_viewer`] to discover it from the token.
    pub fn new(token: impl Into<String>, username: impl Into<String>) -> Self {
        Self {
            http: HttpClient::new(),
            token: token.into(),
            username: username.into(),
        }
    }

    /// Reads the authenticated account's name from the API.
    pub fn fetch_viewer(&self) -> Result<String> {
        let data: ViewerData = self.gql(QUERY_VIEWER, json!({}))?;
        data.viewer
            .and_then(|viewer| viewer.name)
            .filter(|name| !name.is_empty())
            .ok_or_else(|| Error::Auth("token was rejected by AniList".into()))
    }

    fn gql<T: serde::de::DeserializeOwned>(&self, query: &str, variables: Value) -> Result<T> {
        let body = json!({ "query": query, "variables": variables });
        let response = self
            .http
            .post_json(GRAPHQL_ENDPOINT, Some(&self.token), &body)?;
        let parsed: GraphQlResponse<T> = serde_json::from_value(response)?;

        if let Some(errors) = parsed.errors.filter(|errors| !errors.is_empty()) {
            let message = errors
                .iter()
                .map(|error| error.message.as_str())
                .collect::<Vec<_>>()
                .join("; ");
            if message.to_lowercase().contains("token") {
                return Err(Error::Auth(message));
            }
            return Err(Error::Service(message));
        }

        parsed
            .data
            .ok_or_else(|| Error::Service("response contained no data".into()))
    }
}

/// Inlines the shared field fragments into a query string.
fn with_fields(query: &str) -> String {
    query
        .replace("mediaListFields", MEDIA_LIST_FIELDS)
        .replace("mediaFields", MEDIA_FIELDS)
}

impl Service for AniListClient {
    fn id(&self) -> ServiceId {
        ServiceId::AniList
    }

    fn username(&self) -> &str {
        &self.username
    }

    fn fetch_library(&self) -> Result<Vec<LibraryItem>> {
        let data: CollectionData = self.gql(
            &with_fields(QUERY_MEDIA_LIST_COLLECTION),
            json!({ "userName": self.username }),
        )?;
        let collection = data
            .media_list_collection
            .ok_or_else(|| Error::Service("MediaListCollection returned nothing".into()))?;

        // AniList lists entries once per status list and again per custom
        // list, so the same entry can show up twice: dedup by entry ID.
        let mut seen = std::collections::BTreeSet::new();
        let mut items = Vec::new();
        for list in collection.lists {
            for entry in list.entries {
                if seen.insert(entry.id)
                    && let Some(item) = media_list_to_item(entry)
                {
                    items.push(item);
                }
            }
        }
        Ok(items)
    }

    fn fetch_anime(&self, id: &str) -> Result<Anime> {
        let id = parse_int(id, "AniList media ID")?;
        let data: MediaData = self.gql(&with_fields(QUERY_MEDIA), json!({ "id": id }))?;
        data.media
            .map(media_to_anime)
            .ok_or_else(|| Error::Service(format!("media {id} not found")))
    }

    fn search_anime(&self, title: &str) -> Result<Vec<Anime>> {
        let data: PageData = self.gql(&with_fields(QUERY_SEARCH), json!({ "query": title }))?;
        let page = data.page.unwrap_or_default();
        Ok(page.media.into_iter().map(media_to_anime).collect())
    }

    fn save_entry(
        &self,
        anime_id: &str,
        entry_id: Option<&str>,
        update: &EntryUpdate,
    ) -> Result<LibraryEntry> {
        let media_id = parse_int(anime_id, "AniList media ID")?;
        let entry_id = entry_id
            .map(|id| parse_int(id, "AniList list entry ID"))
            .transpose()?;
        let creating = entry_id.is_none();

        let mut variables = serde_json::Map::new();
        if let Some(entry_id) = entry_id {
            variables.insert("id".into(), json!(entry_id));
        }
        variables.insert("mediaId".into(), json!(media_id));

        // A new entry always needs a status; AniList defaults to
        // PLANNING when the user hasn't picked one yet.
        if update.status.is_some() || creating {
            let status = update.status.unwrap_or(MyStatus::PlanToWatch);
            let rewatching = update.rewatching.unwrap_or(false);
            variables.insert(
                "status".into(),
                json!(status_to_anilist(status, rewatching)),
            );
        }
        if let Some(score) = update.score {
            variables.insert("scoreRaw".into(), json!(score.clamp(0, 100)));
        }
        if let Some(progress) = update.progress {
            variables.insert("progress".into(), json!(progress));
        }
        if let Some(times) = update.rewatched_times {
            variables.insert("repeat".into(), json!(times));
        }
        if let Some(notes) = &update.notes {
            variables.insert("notes".into(), json!(notes));
        }
        if let Some(private) = update.private {
            variables.insert("private".into(), json!(private));
        }
        if let Some(date) = update.date_start.as_deref().and_then(date_to_fuzzy_json) {
            variables.insert("startedAt".into(), date);
        }
        if let Some(date) = update.date_end.as_deref().and_then(date_to_fuzzy_json) {
            variables.insert("completedAt".into(), date);
        }

        let data: SaveMediaListEntryData =
            self.gql(&with_fields(MUTATION_SAVE), Value::Object(variables))?;
        let saved = data
            .save_media_list_entry
            .ok_or_else(|| Error::Service("SaveMediaListEntry returned nothing".into()))?;
        media_list_to_item(saved)
            .map(|item| item.entry)
            .ok_or_else(|| Error::Service("saved entry had no media".into()))
    }

    fn delete_entry(&self, anime_id: &str, entry_id: Option<&str>) -> Result<()> {
        // AniList deletes by list-entry ID; the anime ID is only a fallback
        // when the caller could not supply the entry ID.
        let entry_id = match entry_id {
            Some(id) => parse_int(id, "AniList list entry ID")?,
            None => {
                return Err(Error::Invalid(format!(
                    "AniList needs the list entry ID to delete anime {anime_id}"
                )));
            }
        };

        let data: DeleteMediaListEntryData =
            self.gql(MUTATION_DELETE, json!({ "id": entry_id }))?;
        match data.delete_media_list_entry.and_then(|entry| entry.deleted) {
            Some(true) => Ok(()),
            Some(false) => Err(Error::Service(format!(
                "AniList refused to delete entry {entry_id}"
            ))),
            None => Err(Error::Service(
                "DeleteMediaListEntry returned nothing".into(),
            )),
        }
    }
}

fn parse_int(value: &str, what: &str) -> Result<i64> {
    value
        .trim()
        .parse()
        .map_err(|_| Error::Invalid(format!("{what}: {value:?} is not a number")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> AniListClient {
        AniListClient::new("test-token", "qbCassio")
    }

    #[test]
    fn queries_include_required_fields() {
        let collection = with_fields(QUERY_MEDIA_LIST_COLLECTION);
        assert!(collection.contains("score(format: POINT_100)"));
        assert!(collection.contains("nextAiringEpisode { airingAt episode }"));
        assert!(
            !collection.contains("mediaFields"),
            "fragments must be inlined"
        );

        let save = with_fields(MUTATION_SAVE);
        assert!(save.contains("$scoreRaw: Int"));
        assert!(save.contains("score(format: POINT_100)"));
        assert!(
            !save.contains("mediaListFields"),
            "fragments must be inlined"
        );
    }

    #[test]
    fn service_identity() {
        let client = client();
        assert_eq!(Service::id(&client), ServiceId::AniList);
        assert_eq!(Service::username(&client), "qbCassio");
    }

    #[test]
    fn parse_int_rejects_garbage() {
        assert_eq!(parse_int("19", "id").unwrap(), 19);
        assert!(matches!(parse_int("abc", "id"), Err(Error::Invalid(_))));
    }

    #[test]
    fn save_entry_requires_entry_id_for_delete() {
        let client = client();
        let err = client.delete_entry("19", None).unwrap_err();
        assert!(matches!(err, Error::Invalid(_)));
    }
}
