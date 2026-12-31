//! Images that travel inside portable designs. The same bounds and MIME
//! validation apply to local files, HTTP imports and new project originals.

use super::{Doc, Document, IoError, Path};
use base64::Engine;

/// Largest image file accepted, including when reading an existing project.
pub const MAX_BLOB_BYTES: usize = 32 * 1024 * 1024;

/// SHA-256 as 64 lowercase hex characters (a blob's hash).
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The image type from the file's first bytes (not its name or the request's content type).
pub fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Check the encoded size, supported format and pixel bounds before decoding.
pub fn image_dimensions(bytes: &[u8]) -> Result<(&'static str, u32, u32), String> {
    if bytes.is_empty() {
        return Err("the image is empty".into());
    }
    if bytes.len() > MAX_BLOB_BYTES {
        return Err("images can be at most 32 MB".into());
    }
    let mime = sniff(bytes).ok_or("only PNG, JPEG, GIF and WebP images can be placed")?;
    let size = imagesize::blob_size(bytes).map_err(|_| "the image file is damaged")?;
    let (width, height) = (size.width, size.height);
    if width == 0
        || height == 0
        || width > vangogh_schema::MAX_IMAGE_SIDE as usize
        || height > vangogh_schema::MAX_IMAGE_SIDE as usize
    {
        return Err(format!(
            "images can be at most {0}×{0} px (this one is {width}×{height})",
            vangogh_schema::MAX_IMAGE_SIDE
        ));
    }
    Ok((mime, width as u32, height as u32))
}

/// A design opened in place keeps every original it carried, even while
/// temporarily unreferenced (a deletion may later be undone).
pub type CarriedImages = std::collections::BTreeMap<String, Vec<u8>>;

/// Validate the entire map before making a file editable or publishing any
/// carried image. The raw parser remains available for format inspection.
pub fn checked_unbundle(text: &str, path: &str) -> Result<(Doc, CarriedImages), IoError> {
    let (doc, blobs) = super::unbundle(text, path)?;
    let invalid = |message| IoError::Invalid { path: path.into(), message };
    for (hash, bytes) in &blobs {
        if !vangogh_schema::is_blob_hash(hash) || hash != &sha256_hex(bytes) {
            return Err(invalid("a carried image does not match its SHA-256 revision".into()));
        }
        image_dimensions(bytes).map_err(invalid)?;
    }
    Ok((doc, blobs.into_iter().collect()))
}

/// Open a project snapshot or a self-contained design for editing.
pub fn load_with_images(path: &Path) -> Result<(Doc, CarriedImages), IoError> {
    let name = path.display().to_string();
    let text = std::fs::read_to_string(path).map_err(|source| IoError::Read { path: name.clone(), source })?;
    checked_unbundle(&text, &name)
}

/// Saving in place preserves the embedded resources. A separate portable
/// export uses `bundle` to include only references in the exported design.
pub fn snapshot(doc: &Document, carried: &CarriedImages) -> Vec<u8> {
    if carried.is_empty() {
        return super::to_bytes(doc);
    }
    let images = carried
        .iter()
        .map(|(hash, bytes)| (hash.clone(), base64::engine::general_purpose::STANDARD.encode(bytes).into()))
        .collect();
    super::with_images(doc, images)
}

/// Atomically save an edited snapshot with its original portable payload.
pub fn save_with_images(path: &Path, doc: &Document, carried: &CarriedImages) -> Result<(), IoError> {
    super::write_atomic(path, &snapshot(doc, carried))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_images_are_verified_even_when_unreferenced() {
        let blank = Doc::new_with_page("Page");
        let gif = base64::engine::general_purpose::STANDARD
            .decode("R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==")
            .unwrap();
        let design = |images| String::from_utf8(snapshot(blank.document(), images)).unwrap();
        let original = CarriedImages::from([(sha256_hex(&gif), gif.clone())]);
        let (doc, images) = checked_unbundle(&design(&original), "Saved.vangogh").unwrap();
        assert_eq!(images, original);
        assert_eq!(doc.document(), blank.document());
        assert_eq!(snapshot(blank.document(), &CarriedImages::new()), super::super::to_bytes(blank.document()));

        let swapped = CarriedImages::from([("0".repeat(64), gif.clone())]);
        assert!(checked_unbundle(&design(&swapped), "Swapped").is_err());
        let mut huge = gif;
        huge[6..8].fill(255);
        let too_wide = CarriedImages::from([(sha256_hex(&huge), huge)]);
        assert!(checked_unbundle(&design(&too_wide), "Oversized").is_err());
        let invalid = CarriedImages::from([(sha256_hex(b"broken"), b"broken".to_vec())]);
        assert!(checked_unbundle(&design(&invalid), "Damaged").is_err());
    }
}
