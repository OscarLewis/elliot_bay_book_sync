use crate::{device::Device, error::AppError};
use futures_util::stream::TryStreamExt;
use mongodb::{
    Collection, Database, IndexModel,
    bson::{doc, oid::ObjectId},
    options::IndexOptions,
};

#[derive(Clone)]
pub struct DeviceRepository {
    collection: Collection<Device>,
}

impl DeviceRepository {
    pub async fn new(db: &Database) -> Result<Self, AppError> {
        let collection: Collection<Device> = db.collection("devices");

        let index = IndexModel::builder()
            .keys(doc! { "sync_key": 1 })
            .options(IndexOptions::builder().unique(true).build())
            .build();

        collection.create_index(index).await?;

        Ok(Self { collection })
    }

    pub async fn insert(&self, device: &mut Device) -> Result<ObjectId, AppError> {
        let result = self.collection.insert_one(&*device).await?;

        let id = result
            .inserted_id
            .as_object_id()
            .ok_or(AppError::InvalidObjectId)?;

        device.id = Some(id);

        Ok(id)
    }

    pub async fn find_by_id(&self, id: ObjectId) -> Result<Option<Device>, AppError> {
        Ok(self.collection.find_one(doc! { "_id": id }).await?)
    }

    pub async fn find_by_sync_key(&self, sync_key: &str) -> Result<Option<Device>, AppError> {
        Ok(self
            .collection
            .find_one(doc! { "sync_key": sync_key })
            .await?)
    }

    pub async fn fetch_all(&self) -> Result<Vec<Device>, AppError> {
        let mut cursor = self.collection.find(doc! {}).await?;
        let mut devices = Vec::new();

        while let Some(device) = cursor.try_next().await? {
            devices.push(device);
        }

        Ok(devices)
    }

    pub async fn update(&self, id: ObjectId, device: &Device) -> Result<bool, AppError> {
        let result = self
            .collection
            .replace_one(doc! { "_id": id }, device)
            .await?;

        Ok(result.matched_count == 1)
    }

    pub async fn delete(&self, id: ObjectId) -> Result<bool, AppError> {
        let result = self.collection.delete_one(doc! { "_id": id }).await?;

        Ok(result.deleted_count == 1)
    }

    pub async fn delete_all(&self) -> Result<(), AppError> {
        self.collection.delete_many(doc! {}).await?;
        Ok(())
    }

    pub async fn count_all(&self) -> Result<u64, AppError> {
        Ok(self.collection.count_documents(doc! {}).await?)
    }

    pub async fn subscribe_to_book(
        &self,
        device_id: ObjectId,
        book_id: ObjectId,
    ) -> Result<bool, AppError> {
        let result = self
            .collection
            .update_one(
                doc! { "_id": device_id },
                doc! { "$addToSet": { "subscribed_books": book_id } },
            )
            .await?;

        Ok(result.matched_count == 1)
    }

    pub async fn unsubscribe_from_book(
        &self,
        device_id: ObjectId,
        book_id: ObjectId,
    ) -> Result<bool, AppError> {
        let result = self
            .collection
            .update_one(
                doc! { "_id": device_id },
                doc! { "$pull": { "subscribed_books": book_id } },
            )
            .await?;

        Ok(result.matched_count == 1)
    }

    pub async fn fetch_subscribed_book_ids(
        &self,
        device_id: ObjectId,
    ) -> Result<Option<Vec<ObjectId>>, AppError> {
        Ok(self
            .find_by_id(device_id)
            .await?
            .map(|device| device.subscribed_books))
    }

    pub async fn subscribe_to_all_books(
        &self,
        device_id: ObjectId,
        book_ids: &[ObjectId],
    ) -> Result<bool, AppError> {
        if book_ids.is_empty() {
            return Ok(self.find_by_id(device_id).await?.is_some());
        }

        let result = self
            .collection
            .update_one(
                doc! { "_id": device_id },
                doc! {
                    "$addToSet": {
                        "subscribed_books": {
                            "$each": book_ids.to_vec()
                        }
                    }
                },
            )
            .await?;

        Ok(result.matched_count == 1)
    }

    pub async fn set_subscribed_to_all_books(
        &self,
        device_id: ObjectId,
        value: bool,
    ) -> Result<bool, mongodb::error::Error> {
        let result = self
            .collection
            .update_one(
                doc! { "_id": device_id },
                doc! { "$set": { "subscribed_to_all_books": value } },
            )
            .await?;

        // Use matched_count, not modified_count: setting the flag to its
        // current value modifies nothing, but the device does exist.
        Ok(result.matched_count > 0)
    }

    pub async fn fetch_subscribed_to_all(&self) -> Result<Vec<Device>, AppError> {
        let mut cursor = self
            .collection
            .find(doc! { "subscribed_to_all_books": true})
            .await?;

        let mut devices = Vec::new();

        while let Some(device) = cursor.try_next().await? {
            devices.push(device);
        }

        Ok(devices)
    }
}
