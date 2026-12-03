//! Building the files a library leaves as: the style sheets they render with
//! and, in time, each output format.

pub(crate) mod docx;
pub(crate) mod html;
pub(crate) mod markdown;
pub(crate) mod pdf;
pub(crate) mod pptx;
pub(crate) mod present_pdf;
pub(crate) mod rtf;
pub(crate) mod styles;
pub(crate) mod worker;

/// One resolved export image.
pub(crate) struct ExportImage {
    pub(crate) name: String,
    pub(crate) bytes: Vec<u8>,
    pub(crate) mime: &'static str,
    pub(crate) data_uri: String,
}

/// Deduped image files collected during one export.
#[derive(Default)]
pub(crate) struct ImageStore {
    pub(crate) items: Vec<ExportImage>,
    pub(crate) by_src: std::collections::HashMap<String, usize>,
}

impl ImageStore {
    pub(crate) fn mime_for(ext: &str) -> &'static str {
        match ext {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            _ => "application/octet-stream",
        }
    }

    /// Add image bytes, returning the item index. The same `src` twice
    /// reuses one entry, so repeated images are stored once.
    pub(crate) fn add(&mut self, src: &str, bytes: Vec<u8>, ext: &str) -> usize {
        if let Some(&i) = self.by_src.get(src) {
            return i;
        }
        let mime = Self::mime_for(ext);
        use base64::Engine as _;
        let data_uri = format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&bytes)
        );
        let i = self.items.len();
        self.items.push(ExportImage {
            name: format!("img{i}.{ext}"),
            bytes,
            mime,
            data_uri,
        });
        self.by_src.insert(src.to_string(), i);
        i
    }
}
