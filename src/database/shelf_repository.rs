use crate::{
    database::name_collation::name_collation,
    error::AppError,
    library::shelves::{Shelf, ShelfDetail},
};
use chrono::Utc;
use futures::TryStreamExt;
use mongodb::{
    Collection, Database, IndexModel,
    bson::{Bson, doc, oid::ObjectId},
    error::{ErrorKind, WriteFailure},
    options::IndexOptions,
};

const DUPLICATE_KEY: i32 = 11000;

#[derive(Clone)]
pub struct ShelvesRepository {
    collection: Collection<Shelf>,
}

impl ShelvesRepository {
    pub async fn new(db: &Database) -> Result<Self, AppError> {
        let collection: Collection<Shelf> = db.collection("shelves");

        let index = IndexModel::builder()
            .keys(doc! { "ebbooks_slug": 1 })
            .options(IndexOptions::builder().unique(true).build())
            .build();

        collection.create_index(index).await?;

        Ok(Self { collection })
    }

    /// Inserts a shelf. Fails with `DuplicateShelf` if the slug is taken.
    pub async fn insert(&self, shelf: &mut Shelf) -> Result<ObjectId, AppError> {
        let result = self.collection.insert_one(&*shelf).await.map_err(|e| {
            if matches!(
                &*e.kind,
                ErrorKind::Write(WriteFailure::WriteError(w)) if w.code == DUPLICATE_KEY
            ) {
                AppError::DuplicateShelf
            } else {
                AppError::from(e)
            }
        })?;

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

    /// Finds a shelf by its unique `ebbooks_slug`.
    pub async fn find_by_slug(&self, slug: &str) -> Result<Option<Shelf>, AppError> {
        Ok(self
            .collection
            .find_one(doc! { "ebbooks_slug": slug })
            .await?)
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

    pub async fn fetch_info(&self) -> Result<Vec<ShelfDetail>, AppError> {
        let pipeline = vec![
            doc! { "$sort": { "title": 1, "_id": 1 } },
            doc! { "$project": {
                "_id": { "$toString": "$_id" },
                "title": 1,
                "ebbooks_slug": 1,
                "description": 1,
                "created_ts": 1,
                "modified_at": 1,
                "book_ids": {
                    "$map": {
                        "input": { "$ifNull": ["$contained_books", []] },
                        "as": "b",
                        "in": { "$toString": "$$b" }
                    }
                },
                "book_count": { "$size": { "$ifNull": ["$contained_books", []] } },
            }},
        ];

        Ok(self
            .collection
            .aggregate(pipeline)
            .collation(name_collation())
            .with_type::<ShelfDetail>()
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

    /// Updates a shelf's title and/or description and bumps `modified_at`.
    /// `None` leaves a field unchanged; an empty description clears it.
    /// Never touches `ebbooks_slug`. Returns `true` if the shelf was matched.
    pub async fn update_metadata(
        &self,
        id: ObjectId,
        title: Option<&str>,
        description: Option<&str>,
    ) -> Result<bool, AppError> {
        let mut set = doc! { "modified_at": mongodb::bson::DateTime::now() };

        if let Some(title) = title {
            set.insert("title", title);
        }
        if let Some(description) = description {
            if description.is_empty() {
                set.insert("description", Bson::Null);
            } else {
                set.insert("description", description);
            }
        }

        let result = self
            .collection
            .update_one(doc! { "_id": id }, doc! { "$set": set })
            .await?;

        Ok(result.matched_count == 1)
    }
}
