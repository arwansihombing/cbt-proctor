use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use image::{imageops::FilterType, ImageFormat, Rgb, RgbImage};
use std::io::Cursor;

pub struct ProcessedFaceImage {
    /// Data-URI ready thumbnail (`data:image/jpeg;base64,...`) sized 200x200.
    pub thumbnail_data_uri: String,
    /// Raw 128-dim L2-normalized descriptor matching Android APK's `extract_y_plane_descriptor`.
    pub embedding: Vec<f32>,
}

/// Strips optional `data:image/...;base64,` prefix and decodes raw bytes.
pub fn decode_base64_image_bytes(input: &str) -> Result<Vec<u8>, String> {
    let trimmed = input.trim();
    let raw_b64 = if let Some((_, rest)) = trimmed.split_once(";base64,") {
        rest.trim()
    } else {
        trimmed
    };
    if raw_b64.is_empty() {
        return Err("Data gambar wajah kosong".to_string());
    }
    BASE64
        .decode(raw_b64)
        .map_err(|e| format!("Format base64 gambar tidak valid: {e}"))
}

/// Processes a JPEG/PNG/WebP face image into:
/// 1. Compact 200x200 JPEG thumbnail (data URI) for storage & RWD UI display.
/// 2. 128-dim L2-normalized grayscale descriptor (exact parity with `rust-core/src/face.rs`).
pub fn process_face_image(input_b64_or_uri: &str) -> Result<ProcessedFaceImage, String> {
    let raw_bytes = decode_base64_image_bytes(input_b64_or_uri)?;
    let img = image::load_from_memory(&raw_bytes)
        .map_err(|e| format!("Gagal membaca gambar (gunakan JPG/PNG/WebP): {e}"))?;

    let thumb = img.resize_to_fill(200, 200, FilterType::Triangle);
    let mut jpeg_bytes = Vec::with_capacity(16_384);
    thumb
        .write_to(&mut Cursor::new(&mut jpeg_bytes), ImageFormat::Jpeg)
        .map_err(|e| format!("Gagal encode thumbnail JPEG: {e}"))?;

    let luma = thumb.to_luma8();
    let embedding = extract_y_plane_descriptor(luma.as_raw(), 200, 200, 0, 0, 200, 200)?;

    Ok(ProcessedFaceImage {
        thumbnail_data_uri: format!("data:image/jpeg;base64,{}", BASE64.encode(jpeg_bytes)),
        embedding,
    })
}

/// Exact same 128-dim descriptor algorithm used in `proctor-exam-byod/rust-core/src/face.rs`.
/// First 64 floats: 8x8 mean-normalized luminance intensities.
/// Next 64 floats: 8x8 local gradient energies (dx, dy).
pub fn extract_y_plane_descriptor(
    y_plane: &[u8],
    width: usize,
    height: usize,
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
) -> Result<Vec<f32>, String> {
    let expected = width
        .checked_mul(height)
        .ok_or_else(|| "dimension overflow".to_string())?;
    if width == 0 || height == 0 || y_plane.len() < expected {
        return Err("Buffer luma gambar tidak valid".to_string());
    }

    let x0 = left.min(width - 1);
    let y0 = top.min(height - 1);
    let x1 = right.clamp(x0 + 1, width);
    let y1 = bottom.clamp(y0 + 1, height);
    let roi_w = x1 - x0;
    let roi_h = y1 - y0;
    if roi_w < 8 || roi_h < 8 {
        return Err("Ukuran area wajah minimal 8x8 piksel".to_string());
    }

    let grid = 8usize;
    let mut cell_means = [0.0_f32; 64];
    let mut global_sum = 0.0_f32;

    for gy in 0..grid {
        let cy0 = y0 + (gy * roi_h) / grid;
        let cy1 = (y0 + ((gy + 1) * roi_h) / grid).max(cy0 + 1).min(y1);
        for gx in 0..grid {
            let cx0 = x0 + (gx * roi_w) / grid;
            let cx1 = (x0 + ((gx + 1) * roi_w) / grid).max(cx0 + 1).min(x1);
            let mut sum = 0.0_f32;
            let mut count = 0u32;
            for py in cy0..cy1 {
                let row_off = py * width;
                for px in cx0..cx1 {
                    sum += y_plane[row_off + px] as f32;
                    count += 1;
                }
            }
            let mean = if count > 0 { sum / count as f32 } else { 0.0 };
            cell_means[gy * grid + gx] = mean;
            global_sum += mean;
        }
    }

    let global_mean = global_sum / 64.0;
    let mut descriptor = Vec::with_capacity(128);
    for &m in &cell_means {
        descriptor.push((m - global_mean) / 128.0);
    }
    for gy in 0..grid {
        for gx in 0..grid {
            let center = cell_means[gy * grid + gx];
            let right_m = if gx + 1 < grid {
                cell_means[gy * grid + gx + 1]
            } else {
                center
            };
            let down_m = if gy + 1 < grid {
                cell_means[(gy + 1) * grid + gx]
            } else {
                center
            };
            let dx = right_m - center;
            let dy = down_m - center;
            descriptor.push((dx * dx + dy * dy).sqrt() / 128.0);
        }
    }

    let norm = descriptor
        .iter()
        .map(|v| (*v as f64) * (*v as f64))
        .sum::<f64>()
        .sqrt();
    if norm <= f64::EPSILON {
        return Err("Gambar terlalu polos/datar untuk diekstrak fitur wajahnya".to_string());
    }
    let inv = (1.0 / norm) as f32;
    for v in &mut descriptor {
        *v *= inv;
    }
    Ok(descriptor)
}

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> Result<f32, String> {
    if a.len() != b.len() || a.len() < 16 {
        return Err(format!(
            "Dimensi embedding tidak cocok ({} vs {})",
            a.len(),
            b.len()
        ));
    }
    let mut dot = 0.0_f64;
    let mut na = 0.0_f64;
    let mut nb = 0.0_f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        dot += (x as f64) * (y as f64);
        na += (x as f64) * (x as f64);
        nb += (y as f64) * (y as f64);
    }
    if na <= f64::EPSILON || nb <= f64::EPSILON {
        return Err("Embedding bernilai nol".to_string());
    }
    Ok((dot / (na.sqrt() * nb.sqrt())).clamp(-1.0, 1.0) as f32)
}

/// Generates a crisp synthetic portrait avatar JPEG + embedding for seeded demo accounts.
pub fn generate_demo_portrait(seed: u8) -> ProcessedFaceImage {
    let palettes: [([u8; 3], [u8; 3], [u8; 3]); 4] = [
        ([30, 58, 138], [241, 194, 155], [15, 23, 42]),
        ([6, 95, 70], [229, 178, 140], [30, 41, 59]),
        ([124, 45, 18], [216, 165, 128], [24, 24, 27]),
        ([88, 28, 135], [238, 190, 150], [17, 24, 39]),
    ];
    let (bg, skin, hair) = palettes[(seed as usize) % palettes.len()];

    let size = 200u32;
    let mut img = RgbImage::new(size, size);
    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 - 100.0;
            let fy = y as f32 - 90.0;
            // Background gradient
            let g = (y as f32 / size as f32 * 40.0) as u8;
            let mut px = [
                bg[0].saturating_add(g),
                bg[1].saturating_add(g),
                bg[2].saturating_add(g / 2),
            ];
            // Shoulders
            if y > 138 {
                let sy = (y as f32 - 195.0) / 55.0;
                let sx = fx / 78.0;
                if sx * sx + sy * sy < 1.0 {
                    px = [
                        hair[0].saturating_add(20),
                        hair[1].saturating_add(20),
                        hair[2].saturating_add(35),
                    ];
                }
            }
            // Head oval
            let hx = fx / 40.0;
            let hy = fy / 48.0;
            if hx * hx + hy * hy < 1.0 {
                px = skin;
                // Hair cap
                if fy < -18.0 + ((seed as f32) * 3.0) {
                    px = hair;
                }
                // Eyes
                let le = ((fx + 14.0).powi(2) + (fy + 4.0).powi(2)).sqrt();
                let re = ((fx - 14.0).powi(2) + (fy + 4.0).powi(2)).sqrt();
                if le < 4.5 || re < 4.5 {
                    px = [20, 20, 25];
                }
                // Smile
                let mouth_y = fy - 19.0 - (fx * fx) * 0.015;
                if fx.abs() < 12.0 && mouth_y.abs() < 2.2 {
                    px = [140, 60, 60];
                }
            }
            img.put_pixel(x, y, Rgb(px));
        }
    }

    let dyn_img = image::DynamicImage::ImageRgb8(img);
    let mut buf = Vec::with_capacity(12_000);
    dyn_img
        .write_to(&mut Cursor::new(&mut buf), ImageFormat::Jpeg)
        .unwrap();
    let luma = dyn_img.to_luma8();
    let embedding = extract_y_plane_descriptor(luma.as_raw(), 200, 200, 0, 0, 200, 200).unwrap();

    ProcessedFaceImage {
        thumbnail_data_uri: format!("data:image/jpeg;base64,{}", BASE64.encode(buf)),
        embedding,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_portraits_produce_distinct_128d_embeddings() {
        let p0 = generate_demo_portrait(0);
        let p1 = generate_demo_portrait(1);
        assert_eq!(p0.embedding.len(), 128);
        assert!(p0.thumbnail_data_uri.starts_with("data:image/jpeg;base64,"));

        let same_sim = cosine_similarity(&p0.embedding, &p0.embedding).unwrap();
        assert!((same_sim - 1.0).abs() < 1e-5);

        let reprocessed = process_face_image(&p0.thumbnail_data_uri).unwrap();
        let re_sim = cosine_similarity(&p0.embedding, &reprocessed.embedding).unwrap();
        assert!(re_sim > 0.99);

        let diff_sim = cosine_similarity(&p0.embedding, &p1.embedding).unwrap();
        assert!(diff_sim < 0.99);
    }
}
