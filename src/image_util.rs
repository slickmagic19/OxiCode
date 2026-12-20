//! Turning clipboard bitmaps into something an agent can actually read: PNG
//! bytes, downscaled when the capture is larger than the model needs.

/// Longest edge handed to a provider; bigger screenshots are box-filtered
/// down, which keeps the upload small without hurting legibility.
pub const MAX_EDGE: u32 = 1568;

/// Encodes RGBA to PNG.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(out)
}

/// Box-filtered downscale so the longest edge is at most `max`.
pub fn fit(width: u32, height: u32, rgba: &[u8], max: u32) -> (u32, u32, Vec<u8>) {
    let longest = width.max(height);
    if longest <= max || width == 0 || height == 0 {
        return (width, height, rgba.to_vec());
    }
    let scale = max as f64 / longest as f64;
    let w = ((width as f64 * scale).round() as u32).max(1);
    let h = ((height as f64 * scale).round() as u32).max(1);
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let y0 = (y as f64 / scale) as u32;
        let y1 = (((y + 1) as f64 / scale).ceil() as u32)
            .min(height)
            .max(y0 + 1);
        for x in 0..w {
            let x0 = (x as f64 / scale) as u32;
            let x1 = (((x + 1) as f64 / scale).ceil() as u32)
                .min(width)
                .max(x0 + 1);
            let (mut r, mut g, mut b, mut a, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = ((sy * width + sx) * 4) as usize;
                    if i + 3 >= rgba.len() {
                        continue;
                    }
                    r += rgba[i] as u32;
                    g += rgba[i + 1] as u32;
                    b += rgba[i + 2] as u32;
                    a += rgba[i + 3] as u32;
                    n += 1;
                }
            }
            let n = n.max(1);
            let o = ((y * w + x) * 4) as usize;
            out[o] = (r / n) as u8;
            out[o + 1] = (g / n) as u8;
            out[o + 2] = (b / n) as u8;
            out[o + 3] = (a / n) as u8;
        }
    }
    (w, h, out)
}

/// PNG bytes for a clipboard bitmap, downscaled and ready to attach.
pub fn clipboard_png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let (w, h, pixels) = fit(width, height, rgba, MAX_EDGE);
    encode_png(w, h, &pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downscale_keeps_aspect_and_bounds() {
        let rgba = vec![255u8; 40 * 20 * 4];
        let (w, h, out) = fit(40, 20, &rgba, 10);
        assert_eq!((w, h), (10, 5));
        assert_eq!(out.len(), (10 * 5 * 4) as usize);
    }

    #[test]
    fn small_images_pass_through() {
        let rgba = vec![7u8; 4 * 4 * 4];
        let (w, h, out) = fit(4, 4, &rgba, 1568);
        assert_eq!((w, h), (4, 4));
        assert_eq!(out, rgba);
    }

    #[test]
    fn encodes_a_png_signature() {
        let rgba = vec![0u8; 2 * 2 * 4];
        let png = encode_png(2, 2, &rgba).expect("png");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }
}
