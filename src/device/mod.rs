use mongodb::bson::oid::ObjectId;
use serde::{Deserialize, Serialize};

mod registration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DeviceType {
    KOBO,
    KINDLE,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Device {
    #[serde(rename = "_id", skip_serializing_if = "Option::is_none")]
    pub id: Option<ObjectId>,
    pub name: String,
    pub sync_key: String,
    pub device_type: Option<DeviceType>,
}
