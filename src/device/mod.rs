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
    #[serde(
        rename = "_id",
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_object_id"
    )]
    pub id: Option<ObjectId>,
    pub name: String,
    pub sync_key: String,
    pub device_type: Option<DeviceType>,
    #[serde(default, serialize_with = "serialize_object_ids_vec")]
    pub subscribed_books: Vec<ObjectId>,
    #[serde(default)]
    // TODO finish implementing this to fire on every scan so that they stay subscribed to all books
    pub subscribed_to_all_books: bool,
}

fn serialize_object_id<S>(id: &Option<ObjectId>, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    match id {
        Some(id) => serializer.serialize_str(&id.to_hex()),
        None => serializer.serialize_none(),
    }
}

fn serialize_object_ids_vec<S>(ids: &[ObjectId], serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    ids.iter()
        .map(|id| id.to_hex())
        .collect::<Vec<_>>()
        .serialize(serializer)
}

pub(crate) async fn get_devices(
    extract::State(state): extract::State<AppState>,
) -> Result<Json<Vec<Device>>, AppError> {
    let devices = state.mongodb.devices.fetch_all().await?;

    Ok(Json(devices))
}
