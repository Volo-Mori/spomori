use image::GenericImageView;

/// Extracts a pleasant, dark-UI-safe accent color (`#RRGGBB`) from encoded image bytes.
/// Falls back to Spotify green (`#1DB954`) if the image is invalid or nearly grayscale.
pub fn extract_accent_hex(bytes: &[u8]) -> Option<String> {
    let img = image::load_from_memory(bytes).ok()?;
    let small = img.thumbnail(48, 48);
    let mut best_score = 0.0_f32;
    let mut best_rgb = (29_u8, 185_u8, 84_u8);

    for (_x, _y, px) in small.pixels() {
        let [r, g, b, a] = px.0;
        if a < 180 {
            continue;
        }
        let rf = r as f32 / 255.0;
        let gf = g as f32 / 255.0;
        let bf = b as f32 / 255.0;
        let max_c = rf.max(gf).max(bf);
        let min_c = rf.min(gf).min(bf);
        let lum = (max_c + min_c) * 0.5;
        let sat = if (max_c - min_c).abs() < 1e-4 {
            0.0
        } else {
            (max_c - min_c) / (1.0 - (2.0 * lum - 1.0).abs()).max(1e-4)
        };
        // Prefer rich mid-tone colors so dark UI white text stays readable
        let lum_weight = 1.0 - ((lum - 0.45).abs() * 2.1).clamp(0.0, 1.0);
        let score = sat * lum_weight;
        if score > best_score {
            best_score = score;
            best_rgb = (r, g, b);
        }
    }

    if best_score < 0.08 {
        return None;
    }
    Some(format!("#{:02X}{:02X}{:02X}", best_rgb.0, best_rgb.1, best_rgb.2))
}
