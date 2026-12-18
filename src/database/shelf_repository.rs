use crate::{
    database::name_collation::name_collation,
    error::AppError,
    library::shelves::{Shelf, ShelfSummary},
};
use chrono::Utc;
use futures::TryStreamExt;
use mongodb::{
    Collection, Database,
    bson::{doc, oid::ObjectId},
};

#[derive(Clone)]
pub struct ShelvesRepository {
    collection: Collection<Shelf>,
}

impl ShelvesRepository {
    pub async fn new(db: &Database) -> Result<Self, AppError> {
        let collection: Collection<Shelf> = db.collection("shelves");

        Ok(Self { collection })
    }

    /// Inserts a shelf
    pub async fn insert(&self, shelf: &mut Shelf) -> Result<ObjectId, AppError> {
        let result = self.collection.insert_one(&*shelf).await?;

        let id = result
            .inserted_id
            .as_object_id()
            .ok_or(AppError::InvalidObjectId)?;

        shelf.id = Some(id);

        Ok(id)
    }

    pub async fn find_by_id(&self, id: ObjectId) -> Result<Option<Shelf>, AppError> {
        Ok(self.collection.find_one(doc! { "_id": id }).await?)
    }

    /// Returns every shelf, sorted by title.
    pub async fn find_all(&self) -> Result<Vec<Shelf>, AppError> {
        Ok(self
            .collection
            .find(doc! {})
            .sort(doc! { "title": 1 })
            .collation(name_collation())
            .await?
            .try_collect()
            .await?)
    }

    pub async fn fetch_info(&self) -> Result<Vec<ShelfSummary>, AppError> {
        let pipeline = vec![
            doc! { "$sort": { "title": 1, "_id": 1 } },
            doc! { "$project": {
                "_id": { "$toString": "$_id" }, // plain string in the JSON
                "title": 1,
                "ebbooks_slug": 1,
                "description": 1,
                "modified_at": 1,
                "book_count": { "$size": { "$ifNull": ["$contained_books", []] } },
            }},
        ];

        Ok(self
            .collection
            .aggregate(pipeline)
            .collation(name_collation())
            .with_type::<ShelfSummary>()
            .await?
            .try_collect()
            .await?)
    }

    /// Adds books to a shelf, skipping any already on it, and bumps `modified_at`.
    /// Returns `true` if the shelf was matched.
    pub async fn add_books(&self, id: ObjectId, book_ids: &[ObjectId]) -> Result<bool, AppError> {
        let result = self
            .collection
            .update_one(
                doc! { "_id": id },
                doc! {
                    "$addToSet": { "contained_books": { "$each": book_ids.to_vec() } },
                    "$set": { "modified_at": mongodb::bson::DateTime::now() },
                },
            )
            .await?;

        Ok(result.matched_count == 1)
    }

    /// Removes books from a shelf and bumps `modified_at`.
    /// Ids that aren't on the shelf are ignored. Returns `true` if the shelf was matched.
    pub async fn remove_books(
        &self,
        id: ObjectId,
        book_ids: &[ObjectId],
    ) -> Result<bool, AppError> {
        let result = self
            .collection
            .update_one(
                doc! { "_id": id },
                doc! {
                    "$pull": { "contained_books": { "$in": book_ids.to_vec() } },
                    "$set": { "modified_at": mongodb::bson::DateTime::now() },
                },
            )
            .await?;

        Ok(result.matched_count == 1)
    }

    /// Deletes a shelf. Returns `true` if a shelf was deleted.
    pub async fn delete(&self, id: ObjectId) -> Result<bool, AppError> {
        let result = self.collection.delete_one(doc! { "_id": id }).await?;

        Ok(result.deleted_count == 1)
    }
}
