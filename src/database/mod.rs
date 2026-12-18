mod author_repository;
mod book_repository;
mod device_repository;
pub mod name_collation;
mod scan_repository;
mod series_repository;
mod shelf_repository;
mod sync_repository;
pub use author_repository::AuthorRepository;
pub use book_repository::BookRepository;
pub use device_repository::DeviceRepository;
pub use scan_repository::ScanRepository;
pub use series_repository::SeriesRepository;
pub use shelf_repository::ShelvesRepository;
pub mod bson_chrono_datetime;
pub mod bson_jiff_datatime;
use crate::error::AppError;
use mongodb::{Client, Database};
pub use sync_repository::SyncRepository;

#[derive(Clone)]
pub struct MongoDatabase {
    pub db: Database,
    pub books: BookRepository,
    pub scans: ScanRepository,
    pub syncs: SyncRepository,
    pub devices: DeviceRepository,
    pub authors: AuthorRepository,
    pub series: SeriesRepository,
    pub shelves: ShelvesRepository,
}

impl MongoDatabase {
    pub async fn connect(uri: &str, database: &str) -> Result<Self, AppError> {
        let client = Client::with_uri_str(uri).await?;
        let db = client.database(database);

        Ok(Self {
            books: BookRepository::new(&db).await?,
            scans: ScanRepository::new(&db).await?,
            syncs: SyncRepository::new(&db).await?,
            devices: DeviceRepository::new(&db).await?,
            authors: AuthorRepository::new(&db).await?,
            series: SeriesRepository::new(&db).await?,
            shelves: ShelvesRepository::new(&db).await?,
            db,
        })
    }

    /// Drops the entire underlying database. Test-only — there's no
    /// legitimate reason to call this in production code.
    pub async fn drop_database(&self) -> mongodb::error::Result<()> {
        self.db.drop().await
    }
}
