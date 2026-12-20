use std::collections::HashMap;

use reqwest::StatusCode;
use serde::{Deserialize, Serialize};

pub use reqwest::Error;
const BASE_URL: &str = "https://openlibrary.org"; // replaces SEARCH_URL

/// Fields requested from Solr. Keeps responses small (`*` is expensive).
const FIELDS: &str = "key,title,subtitle,author_name,author_key,first_publish_year,\
                      edition_count,cover_i,cover_edition_key,isbn,language,\
                      ebook_access,series_key,series_name,series_position";

/// Thin wrapper around a `reqwest::Client`.
#[derive(Debug, Clone)]
pub struct OpenLibrary {
    http: reqwest::Client,
    base_url: String,
}

/// Top-level search response.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SearchResponse {
    /// The API has returned both `numFound` and `num_found` over time.
    #[serde(rename = "numFound", default)]
    pub num_found: u64,
    #[serde(default)]
    pub start: u64,
    #[serde(default)]
    pub docs: Vec<Doc>,
}

#[derive(Debug, Clone, Copy)]
pub struct SeriesRef<'a> {
    pub id: &'a str,
    pub name: Option<&'a str>,
    pub position: Option<&'a str>,
}

/// A single work returned by search. All but `key` are optional because
/// the schema is not guaranteed to be stable.
#[derive(Debug, Clone, Deserialize)]
pub struct Doc {
    /// Work key, e.g. `/works/OL27448W`.
    pub key: String,
    #[serde(default)]
    pub title: String,
    pub subtitle: Option<String>,
    #[serde(default)]
    pub author_name: Vec<String>,
    #[serde(default)]
    pub author_key: Vec<String>,
    pub first_publish_year: Option<i32>,
    pub edition_count: Option<u32>,
    /// Cover ID; see [`Doc::cover_url`].
    pub cover_i: Option<u64>,
    pub cover_edition_key: Option<String>,
    #[serde(default)]
    pub isbn: Vec<String>,
    /// Three-letter codes, e.g. `eng`, `fre`.
    #[serde(default)]
    pub language: Vec<String>,
    /// e.g. `no_ebook`, `borrowable`, `printdisabled`, `public`.
    pub ebook_access: Option<String>,
    #[serde(default)]
    pub series_key: Vec<String>,
    #[serde(default)]
    pub series_name: Vec<String>,
    #[serde(default)]
    pub series_position: Vec<String>,
}

impl Doc {
    /// Cover image URL (`'S'`, `'M'` or `'L'`), if the work has a cover.
    pub fn cover_url(&self, size: char) -> Option<String> {
        self.cover_i
            .map(|id| format!("https://covers.openlibrary.org/b/id/{id}-{size}.jpg"))
    }

    /// Full URL to the work on openlibrary.org.
    pub fn url(&self) -> String {
        format!("https://openlibrary.org{}", self.key)
    }

    pub fn series(&self) -> impl Iterator<Item = SeriesRef<'_>> {
        self.series_key
            .iter()
            .enumerate()
            .map(|(i, key)| SeriesRef {
                // Accepts both `OL…L` and `/series/OL…L`.
                id: key.rsplit('/').next().unwrap_or(key),
                name: self.series_name.get(i).map(String::as_str),
                position: self
                    .series_position
                    .get(i)
                    .map(String::as_str)
                    .filter(|p| !p.is_empty()),
            })
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct EditionsResponse {
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub entries: Vec<Edition>,
    #[serde(default)]
    pub links: EditionsLinks,
}

/// Only present when there is another page, e.g. `/works/OL45804W/editions.json?offset=50`.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct EditionsLinks {
    pub next: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Edition {
    /// e.g. `/books/OL57649219M`
    pub key: String,
    #[serde(default)]
    pub title: String,
    pub subtitle: Option<String>,
    pub publish_date: Option<String>,
    #[serde(default)]
    pub publishers: Vec<String>,
    #[serde(default)]
    pub isbn_10: Vec<String>,
    #[serde(default)]
    pub isbn_13: Vec<String>,
    /// Can contain `-1` (seen as `[-1]` and `[15154268,-1]`).
    #[serde(default)]
    pub covers: Vec<i64>,
    pub number_of_pages: Option<u32>,
    pub physical_format: Option<String>,
    #[serde(skip_deserializing)]
    pub cover_width: Option<u32>,
    #[serde(skip_deserializing)]
    pub cover_height: Option<u32>,
}

impl Edition {
    /// e.g. `OL57649219M`
    pub fn olid(&self) -> &str {
        self.key.rsplit('/').next().unwrap_or(&self.key)
    }

    pub fn url(&self) -> String {
        format!("https://openlibrary.org{}", self.key)
    }

    /// First real cover ID (skips `-1`), as a URL (`'S'`, `'M'` or `'L'`).
    pub fn cover_url(&self, size: char) -> Option<String> {
        self.covers
            .iter()
            .copied()
            .find(|&c| c > 0)
            .map(|id| format!("https://covers.openlibrary.org/b/id/{id}-{size}.jpg"))
    }

    pub fn isbn(&self) -> Option<&str> {
        self.isbn_13
            .first()
            .or_else(|| self.isbn_10.first())
            .map(String::as_str)
    }
}

/// Free-text fields come back as either `"text"` or `{"type": "/type/text", "value": "text"}`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum TextBlock {
    Plain(String),
    Typed { value: String },
}

impl TextBlock {
    pub fn as_str(&self) -> &str {
        match self {
            TextBlock::Plain(s) => s,
            TextBlock::Typed { value } => value,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct KeyRef {
    pub key: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AuthorLink {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct RemoteIds {
    pub wikidata: Option<String>,
    pub viaf: Option<String>,
    pub isni: Option<String>,
    pub goodreads: Option<String>,
    pub librarything: Option<String>,
}

#[derive(Deserialize)]
struct WikidataResponse {
    #[serde(default)]
    entities: HashMap<String, WikidataEntity>,
}

#[derive(Deserialize)]
struct WikidataEntity {
    #[serde(default)]
    sitelinks: HashMap<String, WikidataSitelink>,
}

#[derive(Deserialize)]
struct WikidataSitelink {
    url: Option<String>,
}
/// Response of `/authors/{id}.json`.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AuthorDetails {
    /// e.g. `/authors/OL23919A`
    pub key: String,
    #[serde(default)]
    pub name: String,
    pub personal_name: Option<String>,
    pub fuller_name: Option<String>,
    #[serde(default)]
    pub alternate_names: Vec<String>,
    pub bio: Option<TextBlock>,
    pub birth_date: Option<String>,
    pub death_date: Option<String>,
    /// Photo IDs; may contain `-1`.
    #[serde(default)]
    pub photos: Vec<i64>,
    #[serde(default)]
    pub links: Vec<AuthorLink>,
    #[serde(default)]
    pub remote_ids: RemoteIds,
    pub wikipedia: Option<String>,

    // Only present on redirect documents (merged authors).
    #[serde(rename = "type", default)]
    pub doc_type: Option<KeyRef>,
    pub location: Option<String>,
}

impl AuthorDetails {
    pub fn olid(&self) -> &str {
        self.key.rsplit('/').next().unwrap_or(&self.key)
    }

    pub fn url(&self) -> String {
        format!("https://openlibrary.org{}", self.key)
    }

    pub fn bio_text(&self) -> Option<&str> {
        self.bio
            .as_ref()
            .map(TextBlock::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn photo_id(&self) -> Option<i64> {
        self.photos.iter().copied().find(|&p| p > 0)
    }

    /// `'S'`, `'M'` or `'L'`.
    pub fn photo_url(&self, size: char) -> Option<String> {
        self.photo_id()
            .map(|id| format!("https://covers.openlibrary.org/a/id/{id}-{size}.jpg"))
    }

    pub fn wikidata_url(&self) -> Option<String> {
        self.remote_ids
            .wikidata
            .as_ref()
            .map(|q| format!("https://www.wikidata.org/wiki/{q}"))
    }

    fn redirect_target(&self) -> Option<&str> {
        match (&self.doc_type, &self.location) {
            (Some(t), Some(loc)) if t.key == "/type/redirect" => Some(loc),
            _ => None,
        }
    }

    pub fn wikipedia_url(&self) -> Option<String> {
        self.wikipedia
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                self.links
                    .iter()
                    .find(|l| l.url.contains("wikipedia.org"))
                    .map(|l| l.url.clone())
            })
    }
}

impl OpenLibrary {
    /// Create a client. Open Library asks API users to identify themselves,
    /// so pass something like `"my-app/0.1 (contact@example.com)"`.
    pub fn new(user_agent: &str) -> Result<Self, Error> {
        let http = reqwest::Client::builder().user_agent(user_agent).build()?;
        Ok(Self {
            http,
            base_url: BASE_URL.to_string(),
        })
    }

    /// Use an existing `reqwest::Client` (e.g. to share a connection pool).
    pub fn with_client(http: reqwest::Client) -> Self {
        Self {
            http,
            base_url: BASE_URL.to_string(),
        }
    }
    /// Search by title and/or author (first page, 10 results).
    ///
    /// Pass `None` (or an empty/whitespace string) to skip a filter. If both
    /// are missing, no request is made and an empty response is returned.
    pub async fn search(
        &self,
        title: Option<&str>,
        author: Option<&str>,
    ) -> Result<SearchResponse, Error> {
        self.search_page(title, author, 1, 10).await
    }

    /// Same as [`search`](Self::search) with explicit pagination (`page` starts at 1).
    pub async fn search_page(
        &self,
        title: Option<&str>,
        author: Option<&str>,
        page: u32,
        limit: u32,
    ) -> Result<SearchResponse, Error> {
        if title.is_none() && author.is_none() {
            return Ok(SearchResponse::default());
        }

        let mut params: Vec<(&str, String)> = Vec::new();
        if let Some(t) = title {
            params.push(("title", t.to_string()));
        }
        if let Some(a) = author {
            params.push(("author", a.to_string()));
        }
        params.push(("fields", FIELDS.to_string()));
        params.push(("page", page.max(1).to_string()));
        params.push(("limit", limit.to_string()));

        self.http
            .get(format!("{}/search.json", self.base_url))
            .query(&params)
            .send()
            .await?
            .error_for_status()?
            .json::<SearchResponse>()
            .await
    }

    /// Editions of a work (e.g. `OL45804W`). `Ok(None)` on 404.
    pub async fn editions(&self, work_id: &str) -> Result<Option<EditionsResponse>, Error> {
        let resp = self
            .http
            .get(format!("{}/works/{work_id}/editions.json", self.base_url))
            .send()
            .await?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        Ok(Some(resp.error_for_status()?.json().await?))
    }

    /// Fetch an author by OLID (`OL23919A` or `/authors/OL23919A`).
    /// `Ok(None)` on 404. Follows merge redirects (a few hops at most).
    pub async fn author(&self, author_id: &str) -> Result<Option<AuthorDetails>, Error> {
        let mut id = author_id
            .rsplit('/')
            .next()
            .unwrap_or(author_id)
            .to_string();

        for _ in 0..3 {
            let resp = self
                .http
                .get(format!("{}/authors/{id}.json", self.base_url))
                .send()
                .await?;
            if resp.status() == StatusCode::NOT_FOUND {
                return Ok(None);
            }
            let author: AuthorDetails = resp.error_for_status()?.json().await?;

            match author.redirect_target() {
                Some(loc) => id = loc.rsplit('/').next().unwrap_or(loc).to_string(),
                None => return Ok(Some(author)),
            }
        }
        Ok(None)
    }

    /// Pixel size of an author's `L` photo. `Ok(None)` if there's no photo.
    pub async fn author_photo_size(
        &self,
        author: &AuthorDetails,
    ) -> Result<Option<(u32, u32)>, Error> {
        match author.photo_url('L') {
            Some(url) => self.image_size(&url).await,
            None => Ok(None),
        }
    }

    /// Pixel size of an edition's `L` cover as `(width, height)`.
    /// `Ok(None)` if the edition has no cover, the cover 404s, or the bytes aren't a readable image.
    pub async fn cover_size(&self, edition: &Edition) -> Result<Option<(u32, u32)>, Error> {
        match edition.cover_url('L') {
            Some(url) => self.image_size(&url).await,
            None => Ok(None),
        }
    }

    async fn image_size(&self, url: &str) -> Result<Option<(u32, u32)>, Error> {
        // Without `default=false`, a missing image comes back as a blank image instead of a 404.
        let resp = self.http.get(format!("{url}?default=false")).send().await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let bytes = resp.error_for_status()?.bytes().await?;
        Ok(imagesize::blob_size(&bytes)
            .ok()
            .map(|s| (s.width as u32, s.height as u32)))
    }

    /// English Wikipedia URL for a Wikidata ID (`Q49074`), if the entity has one.
    pub async fn wikipedia_from_wikidata(&self, qid: &str) -> Result<Option<String>, Error> {
        let resp: WikidataResponse = self
            .http
            .get("https://www.wikidata.org/w/api.php")
            .query(&[
                ("action", "wbgetentities"),
                ("ids", qid),
                ("props", "sitelinks/urls"),
                ("sitefilter", "enwiki"),
                ("format", "json"),
            ])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        Ok(resp
            .entities
            .get(qid)
            .and_then(|e| e.sitelinks.get("enwiki"))
            .and_then(|s| s.url.clone()))
    }
}
