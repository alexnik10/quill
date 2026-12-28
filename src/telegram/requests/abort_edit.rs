//! Cancelling the upload of a media edit without changing the message.
//!
//! TDLib has no call that cancels it. A newer `editMessageMedia` does: the
//! first thing `do_edit_message_media` does is `cancel_edit_message_media`,
//! which cancels the earlier upload. So the newer edit names a file TDLib
//! asks the app to generate (`inputFileGenerated`), and Quill answers
//! `updateFileGenerationStart` with an error: the upload never starts, TDLib
//! drops the edit (`fail_edit_message_media`), and no `messages.editMessage`
//! is ever sent for it. Nothing of the message is copied into the request,
//! so nothing of it can change (cover, live photo, caption, timer).
#![deny(clippy::indexing_slicing)]

use crate::composer::EditMediaKind;
use crate::ids::RequestId;
use serde_json::{Value, json};

/// Starts the `conversion` of the files that exist only to be refused.
pub const ABORT_CONVERSION: &str = "quill-cancel-edit:";

/// The error Quill fails such a generation with; TDLib hands it back as the
/// answer to the newer edit.
pub const ABORT_ERROR: &str = "QUILL_UPLOAD_CANCELED";

/// `inputMessage*` of the same `kind` as the edit being cancelled (an album
/// only takes its own type), with a file no one will ever generate. `edit`
/// makes the conversion new, so TDLib asks again each time.
pub fn abort_edit_content(kind: EditMediaKind, edit: RequestId) -> Value {
    let file = json!({
        "@type": "inputFileGenerated",
        "original_path": "",
        "conversion": format!("{ABORT_CONVERSION}{}", edit.0),
        "expected_size": 0
    });
    let caption = json!({ "@type": "formattedText", "text": "", "entities": [] });
    match kind {
        EditMediaKind::Photo => json!({
            "@type": "inputMessagePhoto",
            "photo": {
                "@type": "inputPhoto", "photo": file, "thumbnail": Value::Null,
                "video": Value::Null, "added_sticker_file_ids": [], "width": 0, "height": 0
            },
            "caption": caption
        }),
        EditMediaKind::Video => json!({
            "@type": "inputMessageVideo",
            "video": {
                "@type": "inputVideo", "video": file, "thumbnail": Value::Null,
                "cover": Value::Null, "start_timestamp": 0, "added_sticker_file_ids": [],
                "duration": 0, "width": 0, "height": 0, "supports_streaming": false
            },
            "caption": caption
        }),
        EditMediaKind::Document => json!({
            "@type": "inputMessageDocument",
            "document": {
                "@type": "inputDocument", "document": file, "thumbnail": Value::Null,
                "disable_content_type_detection": true
            },
            "caption": caption
        }),
        EditMediaKind::Audio => json!({
            "@type": "inputMessageAudio",
            "audio": {
                "@type": "inputAudio", "audio": file, "album_cover_thumbnail": Value::Null,
                "duration": 0, "title": "", "performer": ""
            },
            "caption": caption
        }),
    }
}

/// `finishFileGeneration` refusing generation `generation_id`.
pub fn refuse_generation(generation_id: i64) -> String {
    json!({
        "@type": "finishFileGeneration",
        "generation_id": generation_id.to_string(),
        "error": { "@type": "error", "code": 400, "message": ABORT_ERROR }
    })
    .to_string()
}
