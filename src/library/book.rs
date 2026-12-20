use crate::database::bson_chrono_datetime::{bson_chrono_datetime, bson_chrono_datetime_option};
use crate::error::AppError;
use chrono::{DateTime, TimeZone, Utc};
use image::DynamicImage;
use mongodb::bson::oid::ObjectId;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Book {
    pub path: Box<Path>,
    // MongoDB ID value
    #[serde(rename = "_id", default, skip_serializing_if = "Option::is_none")]
    pub id: Option<ObjectId>,
    pub name: String,
    pub initial_format: Option<String>,
    #[serde(default)]
    pub disk_format: Option<String>,
    pub author: Option<String>,
    pub title: Option<String>,
    pub series_name: Option<String>,
    pub series_position: Option<f64>,
    #[serde(default)]
    pub description: Option<String>,
    pub size_kb: u64,
    /// Stored as a BSON DateTime in MongoDB.
    #[serde(with = "bson_chrono_datetime")]
    pub modified_at: DateTime<Utc>,
    /// When the book was first added. Stored as a BSON DateTime.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "bson_chrono_datetime_option"
    )]
    pub created_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub hardcover_id: Option<u64>,
    #[serde(default)]
    pub hardcover_slug: Option<String>,
    #[serde(default)]
    pub hardcover_img_id: Option<u64>,
    #[serde(default)]
    pub hardcover_img_url: Option<String>,
    #[serde(default)]
    pub hardcover_series_id: Option<u64>,
    #[serde(default)]
    pub hardcover_author_id: Option<u64>,
    #[serde(default)]
    pub has_metadata: bool,
    #[serde(default)]
    pub has_image: bool,
    #[serde(default)]
    pub image_path: Option<String>,
    #[serde(default)]
    pub reading_state: Option<ReadingStateDocument>,
    #[serde(default, with = "bson_chrono_datetime")]
    pub file_modified_at: DateTime<Utc>,
    #[serde(default)]
    pub openlibrary_work: Option<String>,
    #[serde(default)]
    pub openlibrary_author_id: Option<String>,
    #[serde(default)]
    pub openlibrary_series_id: Option<String>,
    #[serde(default, with = "bson_chrono_datetime")]
    pub first_seen: DateTime<Utc>,
}

impl Default for Book {
    fn default() -> Self {
        Self::new()
    }
}

impl Book {
    pub fn new() -> Self {
        Self {
            path: Path::new("").into(),
            name: String::new(),
            // id: String::new(),
            initial_format: None,
            disk_format: None,
            id: None,
            author: None,
            title: None,
            series_name: None,
            series_position: None,
            description: None,
            size_kb: 0,
            hardcover_id: None,
            hardcover_slug: None,
            hardcover_img_id: None,
            hardcover_img_url: None,
            hardcover_series_id: None,
            hardcover_author_id: None,
            has_metadata: false,
            has_image: false,
            image_path: None,
            modified_at: Utc::now(),
            created_at: None,
            reading_state: None,
            file_modified_at: Utc::now(),
            openlibrary_work: None,
            openlibrary_author_id: None,
            openlibrary_series_id: None,
            first_seen: Utc::now(),
        }
    }

    /// True if every metadata field the refresh writes is identical.
    pub fn same_metadata(&self, other: &Book) -> bool {
        self.title == other.title
            && self.author == other.author
            && self.description == other.description
            && self.series_name == other.series_name
            && self.series_position == other.series_position
            && self.hardcover_id == other.hardcover_id
            && self.hardcover_slug == other.hardcover_slug
            && self.hardcover_series_id == other.hardcover_series_id
            && self.hardcover_img_id == other.hardcover_img_id
            && self.hardcover_img_url == other.hardcover_img_url
            && self.hardcover_author_id == other.hardcover_author_id
            && self.openlibrary_author_id == other.openlibrary_author_id
            && self.openlibrary_work == other.openlibrary_work
            && self.has_metadata == other.has_metadata
    }

    /// Stable creation time: the stored value if present, else the ObjectId's embedded timestamp.
    pub fn created_or_default(&self) -> DateTime<Utc> {
        self.created_at
            .or_else(|| {
                self.id.and_then(|id| {
                    let ms = id.timestamp().timestamp_millis();
                    DateTime::<Utc>::from_timestamp_millis(ms)
                })
            })
            .unwrap_or_else(|| Utc.timestamp_opt(0, 0).unwrap())
    }

    pub fn from_path(path: impl Into<Box<Path>>) -> Self {
        let path = path.into();
        let created_at = DateTime::<Utc>::from_timestamp_millis(Utc::now().timestamp_millis());
        let name = path
            .file_stem()
            .and_then(|stem| {
                if Path::new(stem)
                    .extension()
                    .is_some_and(|ext| ext == "kepub")
                {
                    Path::new(stem).file_stem()
                } else {
                    Some(stem)
                }
            })
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();

        let initial_format = {
            // Check if it's a 'Book.kepub.epub' file first
            if path
                .file_stem()
                .and_then(|stem| Path::new(stem).extension())
                .is_some_and(|ext| ext == "kepub")
                && path.extension().is_some_and(|ext| ext == "epub")
            {
                Some("kepub".to_owned())
            } else {
                path.extension()
                    .and_then(|ext| ext.to_str())
                    .map(str::to_owned)
            }
        };

        // Single stat call for both size and mtime
        let fs_meta = std::fs::metadata(&path).ok();

        let size_kb = fs_meta.as_ref().map(|meta| meta.len() / 1024).unwrap_or(0);

        // File mtime on disk, truncated to ms (BSON precision). Scanner-only:
        // used to detect that the file itself changed.
        let file_modified_at = fs_meta
            .as_ref()
            .and_then(|meta| meta.modified().ok())
            .and_then(|time| {
                DateTime::<Utc>::from_timestamp_millis(
                    DateTime::<Utc>::from(time).timestamp_millis(),
                )
            })
            .unwrap_or_default();

        Self {
            path,
            name,
            initial_format: initial_format.clone(),
            size_kb,
            // Starts equal to the file mtime for new books, as before. After this it's
            // the "metadata/sync changed" marker and gets bumped by update_metadata/set_image.
            modified_at: file_modified_at,
            file_modified_at,
            created_at,
            disk_format: initial_format,
            ..Default::default()
        }
    }

    pub fn image(&self) -> Result<Option<DynamicImage>, AppError> {
        let Some(image_path) = &self.image_path else {
            return Ok(None);
        };

        let image = image::open(image_path)?;

        Ok(Some(image))
    }
}

/** # Reading State tracking
 * The Kobo ReadingState API keeps track of 4 timestamped entities: ReadingState, StatusInfo, Statistics, CurrentBookmark
*/
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadingStateDocument {
    pub book_id: ObjectId,
    pub entitlement_id: String,
    #[serde(with = "bson_chrono_datetime")]
    pub created: DateTime<Utc>,
    #[serde(with = "bson_chrono_datetime")]
    pub last_modified: DateTime<Utc>,
    #[serde(with = "bson_chrono_datetime")]
    pub priority_timestamp: DateTime<Utc>,
    pub status_info: StatusInfoDocument,
    pub statistics: Option<StatisticsDocument>,
    pub current_bookmark: Option<CurrentBookmarkDocument>,
}

/// Read Status enum, 1 means finished, 2 means in progress
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadStatus {
    Unread,
    Finished,
    InProgress,
}

impl ReadStatus {
    pub fn from_i32(value: i32) -> Self {
        match value {
            1 => ReadStatus::Finished,
            2 => ReadStatus::InProgress,
            _ => ReadStatus::Unread,
        }
    }

    pub fn as_i32(self) -> i32 {
        match self {
            ReadStatus::Unread => 0,
            ReadStatus::Finished => 1,
            ReadStatus::InProgress => 2,
        }
    }
}

impl fmt::Display for ReadStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let status_str = match self {
            ReadStatus::Unread => "Unread",
            ReadStatus::InProgress => "Reading",
            ReadStatus::Finished => "Finished",
        };
        write!(f, "{}", status_str)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusInfoDocument {
    pub status: ReadStatus,
    #[serde(with = "bson_chrono_datetime")]
    pub last_modified: DateTime<Utc>,
    #[serde(with = "bson_chrono_datetime_option")]
    pub last_time_started_reading: Option<DateTime<Utc>>,
    pub times_started_reading: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatisticsDocument {
    #[serde(with = "bson_chrono_datetime")]
    pub last_modified: DateTime<Utc>,
    pub remaining_time_minutes: Option<i32>,
    pub spent_reading_minutes: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CurrentBookmarkDocument {
    #[serde(with = "bson_chrono_datetime")]
    pub last_modified: DateTime<Utc>,
    pub location_source: Option<String>,
    pub location_type: Option<String>,
    pub location_value: Option<String>,
    pub progress_percent: Option<f64>,
    pub content_source_progress_percent: Option<f64>,
}
