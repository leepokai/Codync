//! How large a picture shows, read from its header, so an app can hold its place before the picture is there.
use image::metadata::Orientation;
use image::{ImageDecoder as _, ImageReader};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// The largest file looked into: some decoders read a whole file to answer.
const MAX_BYTES: u64 = 20 * 1024 * 1024;

/// A picture's width and height in pixels, turned the way it shows.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
}

/// `None` for what isn't a PNG, JPEG or WebP picture: the apps then find out as they show it.
pub fn of(path: &Path) -> Option<Pixels> {
    if std::fs::metadata(path).ok()?.len() > MAX_BYTES {
        return None;
    }
    let mut decoder = ImageReader::open(path).ok()?.with_guessed_format().ok()?.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    // A picture whose orientation can't be read shows as it is stored.
    let turned = matches!(
        decoder.orientation(),
        Ok(Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Rotate90FlipH | Orientation::Rotate270FlipH)
    );
    let (width, height) = if turned { (height, width) } else { (width, height) };
    (width > 0 && height > 0).then_some(Pixels { width, height })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(std::path::PathBuf);
    impl Temp {
        fn with(bytes: &[u8]) -> Self {
            let path = std::env::temp_dir().join(format!("codync-pixels-{}", uuid::Uuid::new_v4()));
            std::fs::write(&path, bytes).expect("written");
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn picture(format: image::ImageFormat) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(40, 30).write_to(&mut bytes, format).expect("encoded");
        bytes.into_inner()
    }

    /// `jpeg` with an EXIF block that says it was taken with the phone upright (orientation 6).
    fn upright(jpeg: &[u8]) -> Vec<u8> {
        let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0".to_vec();
        let length = u16::try_from(exif.len() + 2).expect("short").to_be_bytes();
        let mut turned = jpeg[..2].to_vec();
        turned.extend([0xFF, 0xE1, length[0], length[1]]);
        turned.append(&mut exif);
        turned.extend(&jpeg[2..]);
        turned
    }

    #[test]
    fn a_pictures_size_is_read_as_it_shows() {
        let jpeg = picture(image::ImageFormat::Jpeg);
        for (bytes, width, height) in
            [(picture(image::ImageFormat::Png), 40, 30), (jpeg.clone(), 40, 30), (upright(&jpeg), 30, 40)]
        {
            let file = Temp::with(&bytes);
            assert_eq!(of(&file.0), Some(Pixels { width, height }));
        }
    }

    #[test]
    fn what_is_no_picture_has_no_size() {
        assert_eq!(of(&Temp::with(b"plain words").0), None);
        assert_eq!(of(&Temp::with(&picture(image::ImageFormat::Png)[..12]).0), None);
        assert_eq!(of(Path::new("/nowhere/a.png")), None);
    }
}
