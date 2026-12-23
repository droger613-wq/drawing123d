//! OpenSKP 的 `ImageCodec`：上色的 JPEG 貼圖要先解碼、套色再編回 JPEG，
//! OpenSKP 本身只內建 PNG，這裡用專案既有的 image crate（png/jpeg）補上。

use openskp::{DecodedRgbaImage, ImageCodec};

pub(super) struct ImageCrateCodec;

impl ImageCodec for ImageCrateCodec {
    fn decode(&self, data: &[u8], _mime_type: &str) -> Result<DecodedRgbaImage, String> {
        let img = image::load_from_memory(data)
            .map_err(|e| format!("貼圖解碼失敗：{e}"))?
            .to_rgba8();
        let (width, height) = img.dimensions();
        Ok(DecodedRgbaImage {
            width,
            height,
            rgba: img.into_raw(),
        })
    }

    fn encode(
        &self,
        rgba: &[u8],
        width: u32,
        height: u32,
        mime_type: &str,
        quality: u8,
    ) -> Result<Vec<u8>, String> {
        let img = image::RgbaImage::from_raw(width, height, rgba.to_vec())
            .ok_or("貼圖尺寸與資料長度不符")?;
        let img = image::DynamicImage::ImageRgba8(img);
        let mut out = Vec::new();
        if mime_type == "image/png" {
            img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
                .map_err(|e| format!("PNG 編碼失敗：{e}"))?;
        } else {
            let rgb = img.to_rgb8();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100))
                .encode_image(&rgb)
                .map_err(|e| format!("JPEG 編碼失敗：{e}"))?;
        }
        Ok(out)
    }
}
