use futures_util::stream::TryStreamExt;
use mongodb::{
    Collection, Database, IndexModel,
    bson::{Document, doc, oid::ObjectId},
    error::{ErrorKind, InsertManyError, WriteFailure},
    options::{Collation, CollationStrength, IndexOptions},
};

use crate::{
    database::name_collation::name_collation,
    error::AppError,
    library::authors::{Author, AuthorSummary},
};

const DUPLICATE_KEY: i32 = 11000;

#[derive(Clone)]
pub struct AuthorRepository {
    collection: Collection<Author>,
}

impl AuthorRepository {
    pub async fn new(db: &Database) -> Result<Self, AppError> {
        let collection: Collection<Author> = db.collection("authors");

        let index = IndexModel::builder()
            .keys(doc! { "full_name": 1 })
            .options(
                IndexOptions::builder()
                    .unique(true)
                    .collation(name_collation())
                    .build(),
            )
            .build();

        collection.create_index(index).await?;

        Ok(Self { collection })
    }

    pub async fn insert(&self, author: &mut Author) -> Result<ObjectId, AppError> {
        let result = self.collection.insert_one(&*author).await.map_err(|e| {
            if matches!(
                &*e.kind,
                ErrorKind::Write(WriteFailure::WriteError(w)) if w.code == DUPLICATE_KEY
            ) {
                AppError::DuplicateAuthor
            } else {
                AppError::from(e)
            }
        })?;

        let id = result
            .inserted_id
            .as_object_id()
            .ok_or(AppError::InvalidObjectId)?;

        author.id = Some(id);

        Ok(id)
    }

    /// Inserts authors in one unordered batch, so a duplicate name doesn't
    /// stop the rest. Inserted authors keep their new `id`; duplicates are
    /// left with `id == None`.
    pub async fn insert_many(&self, authors: &mut [Author]) -> Result<(), AppError> {
        if authors.is_empty() {
            return Ok(());
        }

        // Assign ids up front: a partly failed batch doesn't report them.
        for author in authors.iter_mut() {
            author.id = Some(ObjectId::new());
        }

        let Err(e) = self.collection.insert_many(&*authors).ordered(false).await else {
            return Ok(());
        };

        match &*e.kind {
            ErrorKind::InsertMany(InsertManyError {
                write_errors: Some(errors),
                write_concern_error: None,
                ..
            }) if errors.iter().all(|w| w.code == DUPLICATE_KEY) => {
                for error in errors {
                    authors[error.index].id = None;
                }
                Ok(())
            }
            _ => Err(e.into()),
        }
    }

    pub async fn find_by_id(&self, id: ObjectId) -> Result<Option<Author>, AppError> {
        Ok(self.collection.find_one(doc! { "_id": id }).await?)
    }

    pub async fn find_by_name(&self, name: &str) -> Result<Option<Author>, AppError> {
        Ok(self
            .collection
            .find_one(doc! { "full_name": name })
            .collation(name_collation())
            .await?)
    }

    pub async fn backfill(&self, author: &Author) -> Result<(), AppError> {
        let name = &author.full_name;

        // `field: null` matches null or missing, so existing IDs aren't overwritten.
        if let Some(id) = author.hardcover_id {
            self.collection
                .update_one(
                    doc! { "full_name": name, "hardcover_id": null },
                    doc! { "$set": { "hardcover_id": id } },
                )
                .await?;
        }
        if let Some(id) = author.openlibrary_id.as_deref() {
            self.collection
                .update_one(
                    doc! { "full_name": name, "openlibrary_id": null },
                    doc! { "$set": { "openlibrary_id": id } },
                )
                .await?;
        }
        if let Some(ids) = &author.book_ids {
            self.collection
                .update_one(
                    doc! { "full_name": name },
                    doc! { "$set": { "book_ids": ids.clone() } },
                )
                .await?;
        }
        Ok(())
    }

    pub async fn fetch_info(&self) -> Result<Vec<AuthorSummary>, AppError> {
        let pipeline = vec![
            // Temporary key: last whitespace-separated word of full_name
            doc! { "$set": {
                "last_name_key": {
                    "$arrayElemAt": [
                        { "$split": [{ "$trim": { "input": "$full_name" } }, " "] },
                        -1,
                    ]
                }
            }},
            // Sort before $lookup so we sort small docs (no embedded books arrays).
            // $lookup preserves input order.
            doc! { "$sort": { "last_name_key": 1, "full_name": 1 } },
            doc! { "$lookup": {
                "from": "books",
                "localField": "full_name",
                "foreignField": "author",
                "as": "books",
            }},
            doc! { "$set": {
                "_id": { "$toString": "$_id" }, // plain string in the JSON
                "book_count": { "$size": "$books" },
            }},
            doc! { "$unset": ["books", "book_ids", "last_name_key"] },
        ];

        Ok(self
            .collection
            .aggregate(pipeline)
            .collation(name_collation())
            .with_type::<AuthorSummary>()
            .await?
            .try_collect()
            .await?)
    }

    /// Deletes authors that no book refers to and returns how many were removed.
    pub async fn delete_without_books(&self) -> Result<u64, AppError> {
        let pipeline = vec![
            doc! { "$lookup": {
                "from": "books",
                "localField": "full_name",
                "foreignField": "author",
                "as": "books",
            }},
            doc! { "$match": { "books": { "$size": 0 } } },
            doc! { "$project": { "_id": 1 } },
        ];

        let orphans: Vec<mongodb::bson::Document> = self
            .collection
            .aggregate(pipeline)
            .collation(name_collation())
            .await?
            .try_collect()
            .await?;

        let ids: Vec<ObjectId> = orphans
            .iter()
            .filter_map(|author| author.get_object_id("_id").ok())
            .collect();

        let result = self
            .collection
            .delete_many(doc! { "_id": { "$in": ids } })
            .await?;

        Ok(result.deleted_count)
    }

    /// Replaces the entire author document in MongoDB.
    /// Returns `true` if an author was matched, `false` otherwise.
    pub async fn update(&self, author: &Author) -> Result<bool, AppError> {
        let id = author.id.ok_or(AppError::InvalidObjectId)?;

        let result = self
            .collection
            .replace_one(doc! { "_id": id }, author)
            .await?;

        Ok(result.matched_count == 1)
    }

    /// Partially updates an author's metadata.
    /// Returns `true` if an author was matched.
    pub async fn update_metadata(&self, id: ObjectId, update: Document) -> Result<bool, AppError> {
        let result = self
            .collection
            .update_one(doc! { "_id": id }, update)
            .await?;

        Ok(result.matched_count == 1)
    }
}
