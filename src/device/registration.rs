use axum::{Json, extract::State, http::StatusCode};
use serde::Deserialize;

use crate::{
    AppState,
    device::{Device, DeviceType},
    error::AppError,
};

#[derive(Debug, Deserialize)]
pub struct DeviceRegistrationRequest {
    name: String,
    device_type: DeviceType,
    #[serde(default)]
    subscribe_to_all_books: bool,
}

pub async fn register_device_handler(
    State(state): State<AppState>,
    Json(request): Json<DeviceRegistrationRequest>,
) -> Result<(StatusCode, Json<Device>), AppError> {
    let mut key = [0u8; 8];
    rand::fill(&mut key);

    let mut device = Device {
        id: None,
        name: request.name,
        sync_key: hex::encode(key),
        device_type: Some(request.device_type),
        subscribed_books: vec![],
        subscribed_to_all_books: request.subscribe_to_all_books,
    };

    state.mongodb.devices.insert(&mut device).await?;

    Ok((StatusCode::CREATED, Json(device)))
}
