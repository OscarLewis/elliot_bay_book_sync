// TODO Add shelves where books can be added - these should then be served up as additional opds feeds

mod shelf_create;
mod shelf_delete;
mod shelf_info;
mod shelf_modify;
use crate::database::bson_chrono_datetime::bson_chrono_datetime;
use chrono::{DateTime, Utc};
use mongodb::bson::oid::ObjectId;
use serde::{Deserialize, Serialize};
pub(crate) use shelf_create::shelf_create_handler;
pub(crate) use shelf_delete::shelf_delete_handler;
pub(crate) use shelf_info::{shelf_info_handler, shelves_info_handler};
pub(crate) use shelf_modify::{shelf_add_books_handler, shelf_remove_books_handler};

#[derive(Serialize, Deserialize, Clone)]
pub struct Shelf {
    #[serde(rename = "_id", default, skip_serializing_if = "Option::is_none")]
    pub id: Option<ObjectId>,
    pub title: String,
    pub ebbooks_slug: String,
    pub description: Option<String>,
    pub contained_books: Vec<ObjectId>,
    #[serde(default, with = "bson_chrono_datetime")]
    pub created_ts: DateTime<Utc>,
    #[serde(default, with = "bson_chrono_datetime")]
    pub modified_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct ShelfDetail {
    pub id: String,
    pub title: String,
    pub ebbooks_slug: String,
    pub description: Option<String>,
    pub book_ids: Vec<String>,
    pub book_count: usize,
    pub created_ts: DateTime<Utc>,
    pub modified_at: DateTime<Utc>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct ShelfSummary {
    #[serde(rename(deserialize = "_id"))]
    pub id: String,
    pub title: String,
    pub ebbooks_slug: String,
    pub description: Option<String>,
    pub book_count: i32,
    #[serde(deserialize_with = "bson_chrono_datetime::deserialize")]
    pub modified_at: DateTime<Utc>,
}
