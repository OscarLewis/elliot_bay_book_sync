use crate::{database::name_collation::name_collation, error::AppError, library::series::Series};
use futures::TryStreamExt;
use mongodb::{
    Collection, Database, IndexModel,
    bson::{self, doc, oid::ObjectId},
    options::{IndexOptions, ReturnDocument},
};

#[derive(Clone)]
pub struct SeriesRepository {
    collection: Collection<Series>,
}

impl SeriesRepository {
    pub async fn new(db: &Database) -> Result<Self, AppError> {
        let collection: Collection<Series> = db.collection("series");

        let indexes = vec![
            // Same name is fine across authors, but one author shouldn't get
            // two copies of the same series. This also makes concurrent scans
            // safe, and its prefix covers plain name lookups.
            IndexModel::builder()
                .keys(doc! { "name": 1, "author_id": 1, "author_name": 1 })
                .options(
                    IndexOptions::builder()
                        .unique(true)
                        .collation(name_collation())
                        .build(),
                )
                .build(),
            IndexModel::builder().keys(doc! { "author_id": 1 }).build(),
            IndexModel::builder()
                .keys(doc! { "hardcover_id": 1 })
                .options(
                    IndexOptions::builder()
                        .unique(true)
                        .partial_filter_expression(doc! { "hardcover_id": { "$type": "number" } })
                        .build(),
                )
                .build(),
        ];

        collection.create_indexes(indexes).await?;

        Ok(Self { collection })
    }

    pub async fn upsert_from_books(&self, series: &Series) -> Result<(ObjectId, bool), AppError> {
        let hc = series.hardcover_id.and_then(|h| i64::try_from(h).ok());

        // Refreshed on every scan; Hardcover-sourced fields and `name` are left alone.
        let refreshed = doc! {
            "author_name": series.author_name.as_deref(),
            "series_books_count_disk": series.series_books_count_disk,
            "series_primary_books_count_disk": series.series_primary_books_count_disk,
            "contained_books": series.contained_books.clone(),
        };

        // 1. Series we already know by Hardcover id. Its `name` may have been
        //    changed by a Hardcover refresh, so don't look at the name here.
        if let Some(hc) = hc {
            let existing = self
                .collection
                .find_one_and_update(
                    doc! { "hardcover_id": hc },
                    doc! { "$set": refreshed.clone() },
                )
                .await?;

            if let Some(existing) = existing {
                return Ok((existing.id.ok_or(AppError::InvalidObjectId)?, false));
            }
        }

        // 2. Otherwise match by (name, author) among series without a Hardcover id.
        //    That adopts series from earlier scans and sets their id.
        let new_id = ObjectId::new();

        let mut set = refreshed;
        set.insert("hardcover_id", hc);

        let mut on_insert = bson::to_document(series)?;
        for key in [
            "_id",
            "author_name",
            "hardcover_id",
            "series_books_count_disk",
            "series_primary_books_count_disk",
            "contained_books",
        ] {
            on_insert.remove(key);
        }
        on_insert.insert("_id", new_id);

        let previous = self
            .collection
            .find_one_and_update(
                doc! {
                    "name": series.name.as_str(),
                    "author_id": series.author_id,
                    "hardcover_id": null,
                },
                doc! { "$set": set, "$setOnInsert": on_insert },
            )
            .upsert(true)
            .return_document(ReturnDocument::Before) // `None` means it was inserted
            .collation(name_collation())
            .await?;

        match previous {
            Some(existing) => Ok((existing.id.ok_or(AppError::InvalidObjectId)?, false)),
            None => Ok((new_id, true)),
        }
    }

    /// Deletes every series whose id isn't in `keep`.
    pub async fn delete_not_in(&self, keep: &[ObjectId]) -> Result<u64, AppError> {
        let result = self
            .collection
            .delete_many(doc! { "_id": { "$nin": keep.to_vec() } })
            .await?;

        Ok(result.deleted_count)
    }

    pub async fn find_by_id(&self, id: ObjectId) -> Result<Option<Series>, AppError> {
        Ok(self.collection.find_one(doc! { "_id": id }).await?)
    }

    /// Writes back the Hardcover-sourced fields. Fields refreshed by the scan
    /// (`contained_books`, disk counts, `author_name`) are left alone so a
    /// metadata update can't clobber a concurrent scan with stale data.
    pub async fn update(&self, series: &Series) -> Result<(), AppError> {
        let id = series.id.ok_or(AppError::InvalidObjectId)?;

        let result = self
            .collection
            .update_one(
                doc! { "_id": id },
                doc! { "$set": {
                    "description": series.description.as_deref(),
                    "hardcover_slug": series.hardcover_slug.as_deref(),
                    "hardcover_description": series.hardcover_description.as_deref(),
                    "series_books_count": series.series_books_count,
                    "series_primary_books_count": series.series_primary_books_count,
                    "is_completed": series.is_completed,
                    "has_hc_metadata": series.has_hc_metadata,
                } },
            )
            .await?;

        if result.matched_count == 0 {
            return Err(AppError::NotFound("series not found".to_string()));
        }

        Ok(())
    }

    /// `(_id, hardcover_id)` for every series with a Hardcover id.
    pub async fn fetch_hardcover_ids(&self) -> Result<Vec<(ObjectId, u64)>, AppError> {
        let docs: Vec<bson::Document> = self
            .collection
            .clone_with_type::<bson::Document>()
            .find(doc! { "hardcover_id": { "$type": "number" } })
            .projection(doc! { "_id": 1, "hardcover_id": 1 })
            .await?
            .try_collect()
            .await?;

        Ok(docs
            .into_iter()
            .filter_map(|d| {
                let id = d.get_object_id("_id").ok()?;
                // Stored as i32 or i64 depending on size.
                let hc = d
                    .get_i64("hardcover_id")
                    .ok()
                    .or_else(|| d.get_i32("hardcover_id").ok().map(i64::from))?;
                Some((id, u64::try_from(hc).ok()?))
            })
            .collect())
    }
}
