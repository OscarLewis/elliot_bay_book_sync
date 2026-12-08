use axum::{Json, extract};
use mongodb::bson::oid::ObjectId;
use serde::{Deserialize, Serialize};
mod registration;
mod subscriptions;
use crate::{AppState, error::AppError};
pub(crate) use registration::register_device_handler;
pub(crate) use subscriptions::set_subscribed_to_all_books_handler;
pub(crate) use subscriptions::subscribe_book_handler;
pub(crate) use subscriptions::subscribe_to_all_books_handler;
pub(crate) use subscriptions::unsubscribe_book_handler;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceType {
    Kobo,
    Kindle,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Device {
    #[serde(rename = "_id", skip_serializing_if = "Option::is_none")]
    pub id: Option<ObjectId>,
    pub name: String,
    pub sync_key: String,
    pub device_type: Option<DeviceType>,
    #[serde(default)]
    pub subscribed_books: Vec<ObjectId>,
    #[serde(default)]
    // TODO finish implementing this to fire on every scan so that they stay subscribed to all books
    pub subscribed_to_all_books: bool,
}

#[derive(Debug, Serialize)]
pub struct DeviceResponse {
    #[serde(rename = "_id")]
    pub id: Option<String>,
    pub name: String,
    pub sync_key: String,
    pub device_type: Option<DeviceType>,
    pub subscribed_books: Vec<String>,
    pub subscribed_to_all_books: bool,
}

impl From<Device> for DeviceResponse {
    fn from(d: Device) -> Self {
        Self {
            id: d.id.map(|id| id.to_hex()),
            name: d.name,
            sync_key: d.sync_key,
            device_type: d.device_type,
            subscribed_books: d.subscribed_books.iter().map(|id| id.to_hex()).collect(),
            subscribed_to_all_books: d.subscribed_to_all_books,
        }
    }
}

pub(crate) async fn get_devices(
    extract::State(state): extract::State<AppState>,
) -> Result<Json<Vec<DeviceResponse>>, AppError> {
    let devices = state.mongodb.devices.fetch_all().await?;

    Ok(Json(
        devices.into_iter().map(DeviceResponse::from).collect(),
    ))
}
