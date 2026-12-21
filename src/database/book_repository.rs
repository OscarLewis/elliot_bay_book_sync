use std::{collections::HashSet, path::Path};

use crate::{
    error::AppError,
    library::{SortBy, authors::AuthorBooks, book::Book, series::SeriesBooks},
    metadata::editing::BookMetadataUpdate,
};
use chrono::{DateTime, Utc};
use futures_util::stream::TryStreamExt;
use mongodb::{
    Collection, Database, IndexModel,
    bson::{self, Document, doc, oid::ObjectId},
    options::{Collation, CollationStrength, IndexOptions},
};

#[derive(Clone)]
pub struct BookRepository {
    collection: Collection<Book>,
}

impl BookRepository {
    pub async fn new(db: &Database) -> Result<Self, AppError> {
        let collection: Collection<Book> = db.collection("books");

        let index = IndexModel::builder()
            .keys(doc! { "path": 1 })
            .options(IndexOptions::builder().unique(true).build())
            .build();

        collection.create_index(index).await?;

        Ok(Self { collection })
    }

    pub async fn insert(&self, book: &mut Book) -> Result<ObjectId, AppError> {
        let result = self.collection.insert_one(&*book).await?;

        let id = result
            .inserted_id
            .as_object_id()
            .ok_or(AppError::InvalidObjectId)?;

        book.id = Some(id);

        Ok(id)
    }

    pub async fn find_by_id(&self, id: ObjectId) -> Result<Option<Book>, AppError> {
        Ok(self.collection.find_one(doc! { "_id": id }).await?)
    }

    pub async fn find_by_name(&self, name: &str) -> Result<Option<Book>, AppError> {
        Ok(self.collection.find_one(doc! { "name": name }).await?)
    }

    pub async fn find_by_author_name(&self, author_name: &str) -> Result<Vec<Book>, AppError> {
        let books = self
            .collection
            .find(doc! { "author": author_name })
            .await?
            .try_collect()
            .await?;

        Ok(books)
    }

    pub async fn find_by_path(&self, path: &str) -> Result<Option<(ObjectId, Book)>, AppError> {
        let Some(book) = self.collection.find_one(doc! { "path": path }).await? else {
            return Ok(None);
        };

        let id = book.id.ok_or(AppError::InvalidObjectId)?;

        Ok(Some((id, book)))
    }

    pub async fn fetch_page(
        &self,
        skip: u64,
        limit: i64,
        sort: SortBy,
    ) -> Result<(Vec<Book>, u64), AppError> {
        self.fetch_sorted(doc! {}, skip, limit, sort).await
    }

    /// Returns the `n` most recently added books, newest `first_seen` first.
    ///
    /// Books without a `first_seen` sort last (Mongo treats missing as lowest).
    pub async fn fetch_recent(&self, n: i64) -> Result<Vec<Book>, AppError> {
        let books: Vec<Book> = self
            .collection
            .find(doc! {})
            .sort(doc! { "first_seen": -1, "_id": -1 })
            .limit(n)
            .await?
            .try_collect()
            .await?;

        Ok(books)
    }

    pub async fn fetch_page_by_ids(
        &self,
        ids: &[ObjectId],
        skip: u64,
        limit: i64,
        sort: SortBy,
    ) -> Result<(Vec<Book>, u64), AppError> {
        let filter = doc! { "_id": { "$in": ids.to_vec() } };
        self.fetch_sorted(filter, skip, limit, sort).await
    }

    async fn fetch_sorted(
        &self,
        filter: Document,
        skip: u64,
        limit: i64,
        sort: SortBy,
    ) -> Result<(Vec<Book>, u64), AppError> {
        let total = self.collection.count_documents(filter.clone()).await?;

        // `_id` is the final tiebreaker so pages can't overlap or skip items.
        let order = match sort {
            SortBy::Title => doc! { "sort_title": 1, "_id": 1 },
            SortBy::Series => doc! {
                "no_series": 1, "series_name": 1, "series_position": 1,
                "sort_title": 1, "_id": 1,
            },
            SortBy::Author => doc! {
                "no_author": 1, "author_last": 1, "author": 1,
                "series_name": 1, "series_position": 1,
                "sort_title": 1, "_id": 1,
            },
        };

        // The author's words, minus blanks and suffixes like "Jr." or "III".
        let name_words = doc! { "$filter": {
            "input": { "$split": [{ "$ifNull": ["$author", ""] }, " "] },
            "as": "word",
            "cond": { "$not": [{ "$in": [
                { "$toLower": "$$word" },
                ["", "jr", "jr.", "sr", "sr.", "ii", "iii", "iv", "phd", "ph.d."],
            ]}]},
        }};

        let pipeline = vec![
            doc! { "$match": filter },
            doc! { "$addFields": {
                // Fall back to `name` for books without a title.
                "sort_title": { "$ifNull": ["$title", "$name"] },
                // Last remaining word, without a trailing comma ("King, Jr.").
                "author_last": { "$trim": {
                    "input": { "$arrayElemAt": [name_words, -1] },
                    "chars": ",",
                }},
                // These push books missing a series or author to the end.
                "no_series": { "$eq": [{ "$ifNull": ["$series_name", null] }, null] },
                "no_author": { "$eq": [{ "$ifNull": ["$author", null] }, null] },
            }},
            doc! { "$sort": order },
            doc! { "$skip": skip as i64 },
            doc! { "$limit": limit },
            doc! { "$unset": ["sort_title", "author_last", "no_series", "no_author"] },
        ];

        let collation = Collation::builder()
            .locale("en")
            .strength(CollationStrength::Secondary) // case-insensitive
            .numeric_ordering(true) // "Book 2" before "Book 10"
            .build();

        let books: Vec<Book> = self
            .collection
            .aggregate(pipeline)
            .collation(collation)
            .with_type::<Book>()
            .await?
            .try_collect()
            .await?;

        Ok((books, total))
    }

    pub async fn fetch_all(&self) -> Result<Vec<Book>, AppError> {
        let mut cursor = self.collection.find(doc! {}).await?;
        let mut books = Vec::new();

        while let Some(book) = cursor.try_next().await? {
            books.push(book);
        }

        Ok(books)
    }

    pub async fn fetch_by_ids(&self, ids: &[ObjectId]) -> Result<Vec<Book>, AppError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        let mut cursor = self
            .collection
            .find(doc! {
                "_id": {
                    "$in": ids.to_vec()
                }
            })
            .await?;

        let mut books = Vec::with_capacity(ids.len());

        while let Some(book) = cursor.try_next().await? {
            books.push(book);
        }

        Ok(books)
    }

    pub async fn delete(&self, id: ObjectId) -> Result<bool, AppError> {
        let result = self.collection.delete_one(doc! { "_id": id }).await?;
        Ok(result.deleted_count == 1)
    }

    pub async fn update_file_info(
        &self,
        id: ObjectId,
        size_kb: u64,
        file_modified_at: DateTime<Utc>,
    ) -> Result<bool, AppError> {
        let result = self.collection.update_one(
        doc! { "_id": id },
        doc! { "$set": {
            "size_kb": size_kb as i64,
            "file_modified_at": bson::DateTime::from_millis(file_modified_at.timestamp_millis()),
            "has_metadata": false,   // triggers re-fetch only for genuinely changed files
        }},
    ).await?;
        Ok(result.matched_count == 1)
    }

    /// Inserts multiple `Book` documents into the database in a single batch request.
    ///
    /// Assigns the generated `ObjectId` to each `Book` and preserves the input sequence.
    /// Returns an empty vector without making a database call if `books` is empty.
    pub async fn insert_many(&self, books: &mut [Book]) -> Result<Vec<ObjectId>, AppError> {
        if books.is_empty() {
            return Ok(Vec::new());
        }

        let result = self.collection.insert_many(&*books).await?;

        // Extract ObjectIds mapping from index order to preserve input sequence.
        let mut ids = Vec::with_capacity(result.inserted_ids.len());

        for i in 0..books.len() {
            let id = result
                .inserted_ids
                .get(&i)
                .and_then(|bson| bson.as_object_id())
                .ok_or(AppError::InvalidObjectId)?;

            books[i].id = Some(id);
            ids.push(id);
        }

        Ok(ids)
    }

    // TODO Write a function that fetches all books with a book.modified_at greater than their related SyncedBookDocument.last_synced_at

    /// Updates only the fields of `book` that differ from the existing document in MongoDB.
    /// Returns `Ok(true)` if the document existed and was updated, `Ok(false)` otherwise.
    pub async fn update_diff(&self, id: ObjectId, book: &Book) -> Result<bool, AppError> {
        // Fetch the raw document from MongoDB
        let raw_collection = self.collection.clone_with_type::<Document>();
        let existing = match raw_collection.find_one(doc! { "_id": id }).await? {
            Some(doc) => doc,
            None => return Ok(false),
        };

        //  Convert the incoming Book into a BSON Document
        let new_doc = bson::to_document(book)?;

        // Diff fields between current DB state and new struct
        let mut set_fields = Document::new();

        for (key, new_val) in new_doc {
            if key == "_id" {
                continue;
            }

            match existing.get(&key) {
                Some(old_val) if old_val == &new_val => {
                    // Unchanged, skip
                }
                _ => {
                    // New or modified field
                    set_fields.insert(key, new_val);
                }
            }
        }

        // If nothing changed, skip DB roundtrip
        if set_fields.is_empty() {
            return Ok(true);
        }

        // Apply only the diff via $set
        let result = self
            .collection
            .update_one(doc! { "_id": id }, doc! { "$set": set_fields })
            .await?;

        Ok(result.matched_count == 1)
    }

    /// Replaces the entire document for `id` with `book`.
    ///
    /// This is a full replace, not a partial `$set` — every field on the
    /// existing document is overwritten with the fields on `book` (the `_id`
    /// itself is left alone by MongoDB regardless of what's in the
    /// replacement). Since `Book` is typed and doesn't carry its own `_id`
    /// field, passing `&Book` directly to `replace_one` works the same way
    /// `insert` does with `insert_one`.
    ///
    /// Returns `true` if a document with this `id` existed and was replaced,
    /// `false` if no document matched (e.g. the id doesn't exist). This is a
    /// deliberate choice over erroring on no-match, mirroring how `delete`
    /// reports `deleted_count` rather than treating "not found" as failure.
    ///
    // TODO Add an update for metadata fields specifically
    // If I later need to update only a subset of fields, move towards using
    // `update_one` with a `$set` document instead of `replace_one` — that
    // avoids overwriting fields the caller didn't intend to touch.
    pub async fn update(&self, id: ObjectId, book: &Book) -> Result<bool, AppError> {
        let result = self
            .collection
            .replace_one(doc! { "_id": id }, book)
            .await?;

        Ok(result.matched_count == 1)
    }

    /// Sets or clears `Book::title` on the document matching `id`.
    ///
    /// Unlike `update`, which replaces the whole document via `replace_one`,
    /// this uses `update_one` with a `$set` operator document containing
    /// only the `title` field.
    ///
    /// `title` is `Option<String>` on `Book`, so this handles both cases:
    /// - `Some(title)` → `$set: { title: title }`, storing the new value.
    /// - `None` → `$unset: { title: "" }`, removing the field entirely
    ///   rather than setting it to BSON `null`. This matters if `Book`
    ///   is deserialized with `#[serde(default)]` or similar, where a
    ///   missing field and a `null` field aren't guaranteed to behave the
    ///   same way on read.
    ///
    pub async fn update_title(
        &self,
        id: ObjectId,
        title: Option<String>,
    ) -> Result<bool, AppError> {
        let update = match title {
            Some(title) => doc! { "$set": { "title": title } },
            None => doc! { "$unset": { "title": "" } },
        };

        let result = self
            .collection
            .update_one(doc! { "_id": id }, update)
            .await?;

        Ok(result.matched_count == 1)
    }

    pub async fn update_metadata(
        &self,
        id: ObjectId,
        update: BookMetadataUpdate,
    ) -> Result<bool, AppError> {
        let result = self
            .collection
            .update_one(doc! { "_id": id }, update.into_mongo_update())
            .await?;

        Ok(result.matched_count == 1)
    }

    pub async fn find_books_needing_metadata(&self) -> Result<Vec<Book>, AppError> {
        let mut cursor = self.collection.find(doc! { "has_metadata": false }).await?;

        let mut books = Vec::new();

        while let Some(book) = cursor.try_next().await? {
            books.push(book);
        }

        Ok(books)
    }

    pub async fn find_books_needing_images(&self) -> Result<Vec<Book>, AppError> {
        let mut cursor = self.collection.find(doc! { "has_image": false }).await?;

        let mut books = Vec::new();

        while let Some(book) = cursor.try_next().await? {
            books.push(book);
        }

        Ok(books)
    }

    pub async fn delete_all(&self) -> Result<(), AppError> {
        self.collection.delete_many(doc! {}).await?;
        Ok(())
    }

    pub async fn reset_metadata(&self, id: ObjectId) -> Result<bool, AppError> {
        let result = self
            .collection
            .update_one(
                doc! { "_id": id },
                doc! { "$set": { "has_metadata": false } },
            )
            .await?;

        Ok(result.matched_count > 0)
    }

    pub async fn count_all(&self) -> Result<u64, AppError> {
        Ok(self.collection.count_documents(doc! {}).await?)
    }

    pub async fn count_needing_metadata(&self) -> Result<u64, AppError> {
        Ok(self
            .collection
            .count_documents(doc! { "has_metadata": false })
            .await?)
    }

    /// Points the book at a freshly written cover image and bumps `modified_at`.
    ///
    /// Uses `$set` on just these fields, so concurrent edits to other fields
    /// aren't clobbered the way a full `replace_one` would.
    pub async fn set_image(&self, id: ObjectId, image_path: &str) -> Result<bool, AppError> {
        let result = self
            .collection
            .update_one(
                doc! { "_id": id },
                doc! {
                    "$set": {
                        "image_path": image_path,
                        "has_image": true,
                        "modified_at": bson::DateTime::now(),
                    }
                },
            )
            .await?;

        Ok(result.matched_count == 1)
    }

    pub async fn set_converted_file(
        &self,
        id: ObjectId,
        path: &Path,
        size_kb: u64,
        file_modified_at: DateTime<Utc>,
    ) -> Result<bool, AppError> {
        let result = self
        .collection
        .update_one(
            doc! { "_id": id },
            doc! { "$set": {
                "path": bson::to_bson(path)?,
                "disk_format": "kepub",
                "size_kb": size_kb as i64,
                "file_modified_at": bson::DateTime::from_millis(file_modified_at.timestamp_millis()),
                "modified_at": bson::DateTime::now(),
            }},
        )
        .await?;

        Ok(result.matched_count == 1)
    }

    /// Returns every author, sorted by name, with their books.
    /// Books without an author are skipped.
    pub async fn fetch_authors(&self) -> Result<Vec<AuthorBooks>, AppError> {
        let pipeline = vec![
            doc! { "$match": { "author": { "$nin": [null, ""] } } },
            // Sorting before grouping orders each author's `books`.
            doc! { "$sort": { "series_name": 1, "series_position": 1, "title": 1, "_id": 1 } },
            doc! { "$group": {
                "_id": "$author",
                // `$max` skips books where the id is missing or null.
                "hardcover_author_id": { "$max": "$hardcover_author_id" },
                "openlibrary_author_id": { "$max": "$openlibrary_author_id" },
                "books": { "$push": "$$ROOT" },
            }},
            doc! { "$sort": { "_id": 1 } },
        ];

        let collation = Collation::builder()
            .locale("en")
            .strength(CollationStrength::Secondary)
            .numeric_ordering(true)
            .build();

        let authors = self
            .collection
            .aggregate(pipeline)
            .collation(collation)
            .with_type::<AuthorBooks>()
            .await?
            .try_collect()
            .await?;

        Ok(authors)
    }

    /// Returns every (series name, author) pair with the ids of its books,
    /// ordered by position. Books without a series name are skipped.
    pub async fn fetch_series(&self) -> Result<Vec<SeriesBooks>, AppError> {
        let pipeline = vec![
            doc! { "$match": { "series_name": { "$nin": [null, ""] } } },
            // Sorting before grouping orders each series' `book_ids`.
            doc! { "$sort": { "series_position": 1, "title": 1, "_id": 1 } },
            // Books with a Hardcover series id group by it alone; others by (name, author).
            doc! { "$addFields": {
                "group_key": { "$ifNull": [
                    "$hardcover_series_id",
                    { "name": "$series_name", "author": { "$ifNull": ["$author", null] } },
                ]},
            }},
            doc! { "$group": {
                "_id": "$group_key",
                "name": { "$first": "$series_name" },
                "author": { "$first": "$author" },
                "hardcover_series_id": { "$first": "$hardcover_series_id" },
                "book_ids": { "$push": "$_id" },
                "books_count": { "$sum": 1 },
                "primary_books_count": { "$sum": { "$cond": [
                    { "$isNumber": "$series_position" },
                    { "$cond": [{ "$eq": [{ "$mod": ["$series_position", 1] }, 0] }, 1, 0] },
                    0,
                ]}},
            }},
            doc! { "$sort": { "name": 1, "author": 1 } },
        ];

        let collation = Collation::builder()
            .locale("en")
            .strength(CollationStrength::Secondary)
            .numeric_ordering(true)
            .build();

        let series = self
            .collection
            .aggregate(pipeline)
            .collation(collation)
            .with_type::<SeriesBooks>()
            .await?
            .try_collect()
            .await?;

        Ok(series)
    }

    pub async fn search(
        &self,
        query: &crate::library::search::Query,
        skip: u64,
        limit: i64,
        sort: SortBy,
    ) -> Result<(Vec<Book>, u64), AppError> {
        self.fetch_sorted(query.to_book_filter(), skip, limit, sort)
            .await
    }

    /// Returns the set of `image_path`s referenced by any book.
    /// Books with a missing, null or empty path are skipped.
    pub async fn fetch_image_paths(&self) -> Result<HashSet<String>, AppError> {
        let paths = self
            .collection
            .clone_with_type::<Document>()
            .find(doc! { "image_path": { "$nin": [null, ""] } })
            .projection(doc! { "_id": 0, "image_path": 1 })
            .await?
            .try_filter_map(|d| async move { Ok(d.get_str("image_path").ok().map(str::to_owned)) })
            .try_collect()
            .await?;

        Ok(paths)
    }

    pub async fn clear_images(&self, image_paths: &[String]) -> Result<u64, AppError> {
        let result = self
            .collection
            .update_many(
                doc! { "image_path": { "$in": image_paths.to_vec() } },
                doc! { "$set": {
                    "image_path": null,
                    "has_image": false,
                    "modified_at": bson::DateTime::now(),
                }},
            )
            .await?;

        Ok(result.modified_count)
    }

    /// Title (or `name` if untitled) and author of every book, sorted by title.
    pub async fn fetch_titles_and_authors(
        &self,
    ) -> Result<Vec<(String, Option<String>)>, AppError> {
        let mut rows: Vec<(String, Option<String>)> = self
            .collection
            .clone_with_type::<Document>()
            .find(doc! {})
            .projection(doc! { "_id": 0, "title": 1, "name": 1, "author": 1 })
            .await?
            .map_ok(|d| {
                let title = d.get_str("title").or_else(|_| d.get_str("name"));
                let author = d.get_str("author").ok().map(str::to_owned);
                (title.unwrap_or_default().to_owned(), author)
            })
            .try_collect()
            .await?;

        rows.sort_by_cached_key(|(title, _)| title.to_lowercase());
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use crate::{error::AppError, library::book::Book, test_helpers::AppTestContext};
    use mongodb::bson::oid::ObjectId;
    use test_context::test_context;
    use test_log::test;

    /// Verifies that inserting a `Book` persists it to MongoDB and that it can
    /// be retrieved by the `ObjectId` returned from the insert.
    #[test_context(AppTestContext)]
    #[test(tokio::test)]
    async fn test_mongodb_book_insert(ctx: &mut AppTestContext) -> Result<(), AppError> {
        let temp_dir = tempfile::tempdir()?;
        let epub_path = temp_dir.path().join("test_name.epub");
        tokio::fs::write(&epub_path, vec![0u8; 2 * 1024]).await?;

        let mut book = Book::from_path(epub_path);

        let book_id = ctx.state.mongodb.books.insert(&mut book).await?;

        assert_eq!(book.id, Some(book_id));

        let found = ctx
            .state
            .mongodb
            .books
            .find_by_id(book_id)
            .await?
            .expect("book should have been inserted");

        assert_eq!(found.name, book.name);

        Ok(())
    }

    /// Verifies that the unique index on `Book::path` rejects a second insert
    /// of a book with the same path.
    #[test_context(AppTestContext)]
    #[test(tokio::test)]
    async fn test_mongodb_book_path_unique_index(ctx: &mut AppTestContext) -> Result<(), AppError> {
        let temp_dir = tempfile::tempdir()?;
        let epub_path = temp_dir.path().join("test_name.epub");
        tokio::fs::write(&epub_path, vec![0u8; 2 * 1024]).await?;

        let mut book = Book::from_path(epub_path);

        let book_id = ctx.state.mongodb.books.insert(&mut book).await?;

        assert_eq!(book.id, Some(book_id));

        let second_insert = ctx.state.mongodb.books.insert(&mut book).await;
        assert!(second_insert.is_err(), "duplicate path should be rejected");

        Ok(())
    }

    /// Verifies that `update` overwrites an existing document's fields and
    /// reports `true` when a match was found.
    #[test_context(AppTestContext)]
    #[test(tokio::test)]
    async fn test_mongodb_book_update(ctx: &mut AppTestContext) -> Result<(), AppError> {
        let temp_dir = tempfile::tempdir()?;
        let epub_path = temp_dir.path().join("test_name.epub");
        tokio::fs::write(&epub_path, vec![0u8; 2 * 1024]).await?;

        let mut original = Book::from_path(epub_path.clone());

        let book_id = ctx.state.mongodb.books.insert(&mut original).await?;

        let mut updated = Book::from_path(epub_path);
        updated.name = "Renamed Book".to_string();

        let was_updated = ctx.state.mongodb.books.update(book_id, &updated).await?;

        assert!(was_updated, "update should report a matched document");

        let found = ctx
            .state
            .mongodb
            .books
            .find_by_id(book_id)
            .await?
            .expect("book should still exist after update");

        assert_eq!(found.name, updated.name);

        Ok(())
    }

    /// Verifies that `update` reports `false` when no document matches the
    /// given id, rather than erroring or silently inserting.
    #[test_context(AppTestContext)]
    #[test(tokio::test)]
    async fn test_mongodb_book_update_missing_returns_false(
        ctx: &mut AppTestContext,
    ) -> Result<(), AppError> {
        let temp_dir = tempfile::tempdir()?;
        let epub_path = temp_dir.path().join("test_name.epub");
        tokio::fs::write(&epub_path, vec![0u8; 2 * 1024]).await?;

        let book = Book::from_path(epub_path);
        let missing_id = ObjectId::new();

        let was_updated = ctx.state.mongodb.books.update(missing_id, &book).await?;

        assert!(!was_updated, "update should report no matched document");

        Ok(())
    }

    /// Verifies that `update_title` with `Some(title)` sets the `title`
    /// field without disturbing other fields on the document.
    #[test_context(AppTestContext)]
    #[test(tokio::test)]
    async fn test_mongodb_book_update_title_some(ctx: &mut AppTestContext) -> Result<(), AppError> {
        let temp_dir = tempfile::tempdir()?;
        let epub_path = temp_dir.path().join("test_name.epub");
        tokio::fs::write(&epub_path, vec![0u8; 2 * 1024]).await?;

        let mut book = Book::from_path(epub_path);
        let original_name = book.name.clone();

        let book_id = ctx.state.mongodb.books.insert(&mut book).await?;

        let was_updated = ctx
            .state
            .mongodb
            .books
            .update_title(book_id, Some("New Title".to_string()))
            .await?;

        assert!(was_updated, "update_title should report a matched document");

        let found = ctx
            .state
            .mongodb
            .books
            .find_by_id(book_id)
            .await?
            .expect("book should still exist after update");

        assert_eq!(found.title.as_deref(), Some("New Title"));
        assert_eq!(found.name, original_name);

        Ok(())
    }

    /// Verifies that `update_title` with `None` removes the `title` field
    /// from the document entirely.
    #[test_context(AppTestContext)]
    #[test(tokio::test)]
    async fn test_mongodb_book_update_title_none(ctx: &mut AppTestContext) -> Result<(), AppError> {
        let temp_dir = tempfile::tempdir()?;
        let epub_path = temp_dir.path().join("test_name.epub");
        tokio::fs::write(&epub_path, vec![0u8; 2 * 1024]).await?;

        let mut book = Book::from_path(epub_path);
        book.title = Some("Original Title".to_string());

        let book_id = ctx.state.mongodb.books.insert(&mut book).await?;

        let was_updated = ctx.state.mongodb.books.update_title(book_id, None).await?;

        assert!(was_updated, "update_title should report a matched document");

        let found = ctx
            .state
            .mongodb
            .books
            .find_by_id(book_id)
            .await?
            .expect("book should still exist after update");

        assert_eq!(found.title, None);

        Ok(())
    }

    /// Verifies that `insert_many` persists multiple `Book` documents at once and
    /// returns their generated `ObjectId`s in matching order.
    #[test_context(AppTestContext)]
    #[test(tokio::test)]
    async fn test_mongodb_book_insert_many(ctx: &mut AppTestContext) -> Result<(), AppError> {
        let temp_dir = tempfile::tempdir()?;
        let path_a = temp_dir.path().join("book_a.epub");
        let path_b = temp_dir.path().join("book_b.epub");
        tokio::fs::write(&path_a, vec![0u8; 1024]).await?;
        tokio::fs::write(&path_b, vec![0u8; 1024]).await?;

        let book_a = Book::from_path(path_a);
        let book_b = Book::from_path(path_b);
        let mut books = vec![book_a.clone(), book_b.clone()];

        let ids = ctx.state.mongodb.books.insert_many(&mut books).await?;

        assert_eq!(ids.len(), 2);
        assert_eq!(books[0].id, Some(ids[0]));
        assert_eq!(books[1].id, Some(ids[1]));

        let found_a = ctx
            .state
            .mongodb
            .books
            .find_by_id(ids[0])
            .await?
            .expect("first book should exist");

        let found_b = ctx
            .state
            .mongodb
            .books
            .find_by_id(ids[1])
            .await?
            .expect("second book should exist");

        assert_eq!(found_a.name, book_a.name);
        assert_eq!(found_b.name, book_b.name);

        let empty_ids = ctx.state.mongodb.books.insert_many(&mut []).await?;
        assert!(empty_ids.is_empty());

        Ok(())
    }
}
