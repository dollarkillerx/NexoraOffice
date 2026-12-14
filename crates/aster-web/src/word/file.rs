//! The file of a Word document: reading an upload, the ids of a file's
//! blocks, and writing the document out.

use aster_ooxml::{docx, docx_save};
use aster_writer::Document;

use super::ids::Ids;
use crate::error::{ApiError, ApiResult, Kind};
use crate::store::VersionRow;

/// A document read from the file `bytes`, with the block ids that go with
/// it: the stored ones when a version row says them, else counted.
pub fn read(bytes: Vec<u8>, version: Option<&VersionRow>) -> Result<(Document, Ids), String> {
    let doc = docx::read(bytes).map_err(|e| e.to_string())?;
    let ids = match version {
        Some(row) if !row.block_ids.is_empty() => {
            Ids::stored(&doc.body.blocks, &row.block_ids, row.next_id)
                .ok_or_else(|| "the stored ids do not fit the file".to_owned())?
        }
        _ => Ids::counted(&doc.body.blocks),
    };
    Ok((doc, ids))
}

/// The file of `doc`, made over the file it was read from.
pub fn save(source: &[u8], doc: &Document) -> Result<Vec<u8>, String> {
    docx_save::save(source.to_vec(), doc).map_err(|e| e.to_string())
}

/// What a new document starts from: an uploaded .docx (`bad_file` when it
/// does not read) or a blank one with one empty paragraph. The bytes, the
/// ids of its blocks in order, and the number the next id is made from.
pub async fn first_file(bytes: Option<Vec<u8>>) -> ApiResult<(Vec<u8>, Vec<String>, u32)> {
    let upload = bytes.is_some();
    tokio::task::spawn_blocking(move || {
        let bytes = bytes.unwrap_or_else(docx_save::blank);
        match read(bytes.clone(), None) {
            Ok((_, ids)) => Ok((bytes, ids.flat(), ids.next)),
            Err(why) if upload => Err(ApiError::new(
                Kind::BadFile,
                format!("not a .docx this server can read: {why}"),
            )),
            Err(why) => Err(ApiError::internal(why)),
        }
    })
    .await
    .map_err(ApiError::internal)?
}
