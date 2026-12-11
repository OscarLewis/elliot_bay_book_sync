use reqwest::StatusCode;
use serde::{Deserialize, Serialize};

pub use reqwest::Error;
const BASE_URL: &str = "https://openlibrary.org"; // replaces SEARCH_URL

/// Fields requested from Solr. Keeps responses small (`*` is expensive).
const FIELDS: &str = "key,title,subtitle,author_name,author_key,first_publish_year,\
                      edition_count,cover_i,cover_edition_key,isbn,language,\
                      ebook_access,series_name,series_position";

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

    /// Pixel size of an edition's `L` cover as `(width, height)`.
    /// `Ok(None)` if the edition has no cover, the cover 404s, or the bytes aren't a readable image.
    pub async fn cover_size(&self, edition: &Edition) -> Result<Option<(u32, u32)>, Error> {
        let Some(url) = edition.cover_url('L') else {
            return Ok(None);
        };

        // Without `default=false`, a missing cover comes back as a blank image instead of a 404.
        let resp = self.http.get(format!("{url}?default=false")).send().await?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }

        let bytes = resp.error_for_status()?.bytes().await?;
        Ok(imagesize::blob_size(&bytes)
            .ok()
            .map(|s| (s.width as u32, s.height as u32)))
    }
}
