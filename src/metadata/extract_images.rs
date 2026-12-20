use std::path::{Path, PathBuf};

use mongodb::bson::oid::ObjectId;
use tracing::debug;

use crate::{
    AppState, error::AppError, library::book::Book, metadata::epub::parse::extract_epub_cover,
};

pub(crate) async fn extract_imgs_for_books(
    book_list: Vec<Book>,
    state: AppState,
    save_to_fs: bool,
) -> Result<Vec<(ObjectId, PathBuf)>, AppError> {
    let book_names: Vec<&str> = book_list.iter().map(|b| b.name.as_str()).collect();

    debug!(
        ?book_names,
        ?state.config.image_dir,
        "Extracting images for book list"
    );

    let mut image_paths = Vec::new();

    for book in &book_list {
        let book_id = book.id.ok_or(AppError::InvalidObjectId)?;

        let epub_image = extract_epub_cover(book.path.to_path_buf())?;

        if let Some(image) = &epub_image {
            debug!(
                width = image.width(),
                height = image.height(),
                book_id = %book_id,
                book_name = %book.name,
                "Epub image stats"
            );
        }

        let hardcover_image = match book.hardcover_img_url.as_deref() {
            Some(img_url) => {
                let response = state
                    .req_client
                    .get(img_url)
                    .send()
                    .await?
                    .error_for_status()?;

                let bytes = response.bytes().await?;
                let image = image::load_from_memory(&bytes)?;

                debug!(
                    width = image.width(),
                    height = image.height(),
                    book_id = %book_id,
                    book_name = %book.name,
                    "Hardcover image stats"
                );

                Some(image)
            }
            None => None,
        };

        let image = match (epub_image, hardcover_image) {
            (Some(epub), Some(hardcover)) => {
                let epub_pixels = u64::from(epub.width()) * u64::from(epub.height());
                let hardcover_pixels = u64::from(hardcover.width()) * u64::from(hardcover.height());

                if hardcover_pixels > epub_pixels {
                    debug!(
                        epub_pixels,
                        hardcover_pixels,
                        book_id = %book_id,
                        "Hardcover image is larger than EPUB image"
                    );
                    hardcover
                } else {
                    debug!(
                        epub_pixels,
                        hardcover_pixels,
                        book_id = %book_id,
                        "EPUB image is larger than or equal to Hardcover image"
                    );
                    epub
                }
            }
            (Some(epub), None) => epub,
            (None, Some(hardcover)) => hardcover,
            (None, None) => {
                debug!(book_id = %book_id, "No image available for book");
                continue;
            }
        };

        if save_to_fs {
            let image_path = state.config.image_dir.join(format!("{book_id}.webp"));
            image.save_with_format(&image_path, image::ImageFormat::WebP)?;
            debug!(book_id = %book_id, path = %image_path.display(), "Image saved");

            image_paths.push((book_id, image_path));
        }
    }

    Ok(image_paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{library::book::Book, test_helpers::AppTestContext};
    use std::path::PathBuf;
    use test_context::test_context;
    use test_log::test;

    #[test_context(AppTestContext)]
    #[test(tokio::test)]
    async fn test_extract_imgs_for_books(
        ctx: &mut AppTestContext,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let epub_path = PathBuf::from(
            "test ebooks/Absolute Martian Manhunter Vol. 1_ Martian Vision - Deniz Camp.epub",
        );

        let mut book = Book::from_path(epub_path);
        book.hardcover_id = Some(2168623);
        book.hardcover_slug = Some("absolute-martian-manhunter-vol-1".to_string());
        book.hardcover_img_id = Some(6034774);
        book.hardcover_img_url = Some(
            "https://assets.hardcover.app/external_data/1633116/8fcc036b0ad1263a22eb5756ad5411a7f219a66a.jpeg"
                .to_string(),
        );

        ctx.state.mongodb.books.insert(&mut book).await?;

        let book_list = ctx.state.mongodb.books.fetch_all().await?;

        extract_imgs_for_books(book_list, ctx.state.clone(), false).await?;

        Ok(())
    }
}
