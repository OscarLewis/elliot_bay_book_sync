use crate::{
    AppState,
    error::AppError,
    library::search::parse,
    opds::{
        ACQ_TYPE, BookFeed, PAGE_SIZE, PageParams, SEARCH_TYPE, esc, skip_for, subscribed_book_ids,
    },
};
use axum::{
    extract::{self, OriginalUri, Path, Query, State},
    http::header,
    response::{IntoResponse, Response},
};
use tracing::debug;

pub(crate) async fn opds_search_description(
    extract::Path(token): extract::Path<String>,
) -> Response {
    let template = esc(&format!("/opds/{token}/search/{{searchTerms}}"));
    let out = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<OpenSearchDescription xmlns="http://a9.com/-/spec/opensearch/1.1/">
<ShortName>ebbooks</ShortName>
<Description>Search ebbooks</Description>
<Url type="{ACQ_TYPE}" template="{template}"/>
</OpenSearchDescription>"#
    );
    ([(header::CONTENT_TYPE, SEARCH_TYPE)], out).into_response()
}

pub(crate) async fn opds_search(
    State(state): State<AppState>,
    Path((token, query)): Path<(String, String)>,
    OriginalUri(uri): OriginalUri,
    Query(params): Query<PageParams>,
) -> Result<Response, AppError> {
    let page = params.page();
    let sort = params.sort;
    let ids = subscribed_book_ids(&state, &token).await?;
    let raw: String = query.chars().take(256).collect(); // same cap as your API
    // Parse query
    let parsed = parse(&raw);
    let skip = skip_for(page);
    let books_repo = &state.mongodb.books;

    debug!(query=?parsed, "OPDS search requested");

    let (books, total) = match ids {
        None => books_repo.search(&parsed, skip, PAGE_SIZE, sort).await?,
        Some(ids) => {
            // TODO Should we only search subscribed books per device? what about shelves vs all?
            books_repo.search(&parsed, skip, PAGE_SIZE, sort).await?
        }
    };

    Ok(BookFeed {
        id: "urn:ebbooks:search",
        title: "Search results",
        token: &token,
        path: uri.path(), // keeps the query when paging
        uri: &uri,
        page,
        sort,
        books: &books,
        total,
    }
    .render())
}
