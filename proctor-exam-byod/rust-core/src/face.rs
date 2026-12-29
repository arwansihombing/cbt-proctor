use serde::{Deserialize, Serialize};

/// Default cosine similarity threshold for legacy 128-dim Y-plane descriptor.
pub const DEFAULT_SIMILARITY_THRESHOLD: f32 = 0.72;

/// Decision D1 cosine similarity threshold for ArcFace / MobileFaceNet embeddings.
pub const ARCFACE_SIMILARITY_THRESHOLD: f32 = 0.60;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FaceVerifyResult {
    pub matched: bool,
    pub similarity: f32,
    pub threshold: f32,
    pub dimension: usize,
}

/// Computes cosine similarity between two equal-length embedding vectors (128/512-dim or any >= 16).
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> Result<f32, String> {
    if a.len() != b.len() {
        return Err(format!(
            "embedding dimension mismatch: stored={} candidate={}",
            a.len(),
            b.len()
        ));
    }
    if a.len() < 16 {
        return Err(format!(
            "embedding dimension too small: {} (expected >= 16)",
            a.len()
        ));
    }

    let mut dot = 0.0_f64;
    let mut norm_a = 0.0_f64;
    let mut norm_b = 0.0_f64;

    for (&x, &y) in a.iter().zip(b.iter()) {
        if !x.is_finite() || !y.is_finite() {
            return Err("embedding contains NaN or infinite value".to_string());
        }
        let xf = x as f64;
        let yf = y as f64;
        dot += xf * yf;
        norm_a += xf * xf;
        norm_b += yf * yf;
    }

    if norm_a <= f64::EPSILON || norm_b <= f64::EPSILON {
        return Err("embedding has zero magnitude".to_string());
    }

    let sim = dot / (norm_a.sqrt() * norm_b.sqrt());
    Ok(sim.clamp(-1.0, 1.0) as f32)
}

/// Compares a live candidate embedding against the stored `local_face_key`.
pub fn verify_face(
    stored: &[f32],
    candidate: &[f32],
    threshold: f32,
) -> Result<FaceVerifyResult, String> {
    let eff_threshold = if threshold.is_finite() && threshold > 0.0 && threshold <= 1.0 {
        threshold
    } else {
        DEFAULT_SIMILARITY_THRESHOLD
    };
    let similarity = cosine_similarity(stored, candidate)?;
    Ok(FaceVerifyResult {
        matched: similarity >= eff_threshold,
        similarity,
        threshold: eff_threshold,
        dimension: stored.len(),
    })
}

/// Extracts a lightweight, deterministic 128-dim L2-normalized descriptor directly from
/// a grayscale YUV Y-plane face ROI with zero image decoding or bitmap allocations.
///
/// Layout (128 floats):
/// - First 64 floats: 8x8 grid of mean-normalized luminance intensities.
/// - Next 64 floats: 8x8 grid of local gradient magnitudes (horizontal + vertical energy).
///
/// Note: For production biometric security, replace or pair this with a TFLite MobileFaceNet
/// 128/512-dim embedding passed directly to `verify_face`.
pub fn extract_y_plane_descriptor(
    y_plane: &[u8],
    width: usize,
    height: usize,
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
) -> Result<Vec<f32>, String> {
    if width == 0 || height == 0 {
        return Err("invalid image dimensions".to_string());
    }
    let expected = width
        .checked_mul(height)
        .ok_or_else(|| "dimension overflow".to_string())?;
    if y_plane.len() < expected {
        return Err(format!(
            "y_plane buffer too small: got {} expected >= {}",
            y_plane.len(),
            expected
        ));
    }

    let x0 = left.min(width - 1);
    let y0 = top.min(height - 1);
    let x1 = right.clamp(x0 + 1, width);
    let y1 = bottom.clamp(y0 + 1, height);

    let roi_w = x1 - x0;
    let roi_h = y1 - y0;
    if roi_w < 8 || roi_h < 8 {
        return Err(format!(
            "face ROI too small ({}x{}, minimum 8x8)",
            roi_w, roi_h
        ));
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
            let mean = if count > 0 { sum / (count as f32) } else { 0.0 };
            cell_means[gy * grid + gx] = mean;
            global_sum += mean;
        }
    }

    let global_mean = global_sum / 64.0;
    let mut descriptor = Vec::with_capacity(128);

    // 64 lighting-compensated cell intensities
    for &m in &cell_means {
        descriptor.push((m - global_mean) / 128.0);
    }

    // 64 local cell gradient energies
    for gy in 0..grid {
        for gx in 0..grid {
            let center = cell_means[gy * grid + gx];
            let right_m = if gx + 1 < grid {
                cell_means[gy * grid + (gx + 1)]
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
            let grad = (dx * dx + dy * dy).sqrt() / 128.0;
            descriptor.push(grad);
        }
    }

    // L2 normalize so dot product equals cosine similarity
    let norm = descriptor
        .iter()
        .map(|v| (*v as f64) * (*v as f64))
        .sum::<f64>()
        .sqrt();
    if norm <= f64::EPSILON {
        return Err("face ROI has flat zero contrast".to_string());
    }
    let inv = (1.0 / norm) as f32;
    for v in &mut descriptor {
        *v *= inv;
    }

    Ok(descriptor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cosine_similarity_handles_128_and_512_dim() {
        let a128: Vec<f32> = (1..=128).map(|i| i as f32).collect();
        let b128: Vec<f32> = a128.iter().map(|v| v * 2.0).collect();
        let sim128 = cosine_similarity(&a128, &b128).unwrap();
        assert!((sim128 - 1.0).abs() < 1e-5);

        let a512: Vec<f32> = (0..512)
            .map(|i| if i % 2 == 0 { 1.0 } else { 0.0 })
            .collect();
        let b512: Vec<f32> = (0..512)
            .map(|i| if i % 2 == 0 { 0.0 } else { 1.0 })
            .collect();
        let sim512 = cosine_similarity(&a512, &b512).unwrap();
        assert!(sim512.abs() < 1e-5);
    }

    #[test]
    fn cosine_similarity_rejects_mismatch_or_zero() {
        let a = vec![1.0_f32; 128];
        let b = vec![1.0_f32; 64];
        assert!(cosine_similarity(&a, &b).is_err());

        let z = vec![0.0_f32; 128];
        assert!(cosine_similarity(&a, &z).is_err());
    }

    #[test]
    fn verify_face_respects_threshold() {
        let stored: Vec<f32> = (0..128).map(|i| (i as f32 + 1.0).sin()).collect();
        let same = stored.clone();
        let res_ok = verify_face(&stored, &same, DEFAULT_SIMILARITY_THRESHOLD).unwrap();
        assert!(res_ok.matched);
        assert!(res_ok.similarity > 0.99);

        let flipped: Vec<f32> = stored.iter().map(|v| -v).collect();
        let res_fail = verify_face(&stored, &flipped, DEFAULT_SIMILARITY_THRESHOLD).unwrap();
        assert!(!res_fail.matched);
        assert!(res_fail.similarity < -0.99);
    }

    #[test]
    fn y_plane_descriptor_distinguishes_patterns() {
        let w = 64usize;
        let h = 64usize;
        let mut pat_a = vec![0u8; w * h];
        let mut pat_b = vec![0u8; w * h];
        for y in 0..h {
            for x in 0..w {
                pat_a[y * w + x] = ((x * 4 + y * 2) % 255) as u8;
                pat_b[y * w + x] = if x < w / 2 { 220 } else { 30 };
            }
        }
        let da = extract_y_plane_descriptor(&pat_a, w, h, 8, 8, 56, 56).unwrap();
        let da_same = extract_y_plane_descriptor(&pat_a, w, h, 8, 8, 56, 56).unwrap();
        let db = extract_y_plane_descriptor(&pat_b, w, h, 8, 8, 56, 56).unwrap();

        assert_eq!(da.len(), 128);
        assert!(cosine_similarity(&da, &da_same).unwrap() > 0.999);
        assert!(cosine_similarity(&da, &db).unwrap() < 0.72);
    }
}
