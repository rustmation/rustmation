use std::io::Cursor;

use image::{ImageError, ImageFormat, ImageReader, Limits};
use rustmation_db::appearance::Logo;
use tonic::Status;

use super::pb;

pub async fn validate_upload(data: Vec<u8>) -> Result<Logo, Status> {
    if data.is_empty() || data.len() > 512 * 1024 {
        return Err(Status::invalid_argument(
            "logo must be between 1 byte and 512 KiB",
        ));
    }
    tokio::task::spawn_blocking(move || decode(data))
        .await
        .map_err(|error| {
            tracing::error!(%error, "logo validation failed");
            Status::internal("could not validate the logo")
        })?
}

fn decode(data: Vec<u8>) -> Result<Logo, Status> {
    let format = match image::guess_format(&data) {
        Ok(format @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)) => format,
        _ => {
            return Err(Status::invalid_argument(
                "logo must be a PNG, JPEG, or WebP image",
            ));
        }
    };
    let mut reader = ImageReader::with_format(Cursor::new(&data), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(16 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map_err(|error| match error {
        ImageError::Limits(_) => {
            Status::invalid_argument("logo must fit within 1024 × 1024 pixels")
        }
        _ => Status::invalid_argument("could not decode the logo image"),
    })?;
    Ok(Logo {
        mime_type: format.to_mime_type().into(),
        data,
    })
}

pub fn to_proto(logo: Logo) -> pb::InstanceLogo {
    pb::InstanceLogo {
        mime_type: logo.mime_type,
        data: logo.data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, RgbImage};

    fn image_bytes(width: u32, format: ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(RgbImage::new(width, 10))
            .write_to(&mut bytes, format)
            .unwrap();
        bytes.into_inner()
    }

    #[tokio::test]
    async fn validates_logo_content_and_limits() {
        for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP] {
            let data = image_bytes(32, format);
            let logo = validate_upload(data.clone()).await.unwrap();
            assert_eq!(logo.mime_type, format.to_mime_type());
            assert_eq!(logo.data, data);
            assert!(validate_upload(image_bytes(1025, format)).await.is_err());
        }

        assert!(validate_upload(Vec::new()).await.is_err());
        assert!(validate_upload(vec![0; 512 * 1024 + 1]).await.is_err());
        assert!(validate_upload(b"<svg/>".to_vec()).await.is_err());
        assert!(
            validate_upload(b"\x89PNG\r\n\x1a\n".to_vec())
                .await
                .is_err()
        );
    }
}
