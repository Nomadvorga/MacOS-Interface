//! The light on the glass and the shadow under it, worked out pixel by
//! pixel. No Windows code here, so the tests run on any machine.
//!
//! Windows hands the dock what is behind it already blurred, and offers no
//! way to bend that picture the way a real lens would without recording the
//! screen all the time. What makes glass read as glass is mostly its edge:
//! a thick pane catches the light along its rim, brightest where the rim
//! faces the light and again, fainter, on the far side where the light
//! leaves, and glows a little inward from there. That is what `sheen`
//! paints.
//!
//! Both pictures are small squares made to be stretched: their corners are
//! kept as they are and the single middle row and column are repeated, so
//! one picture fits a pane of any size with corners of one radius.

/// A picture in memory: rows of blue, green, red, alpha bytes, with the
/// colours already multiplied by alpha.
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// Where the light comes from: above and a little to the left.
const LIGHT: (f32, f32) = (-0.6, -0.8);

/// Width of the bright line along the rim, at 100% display scale.
const RIM: f32 = 1.25;
/// How far the glow reaches inward, as a share of the corner radius.
const GLOW: f32 = 0.42;

/// A point of a rounded square: how deep it is inside (negative outside)
/// and which way the nearest edge faces.
struct Place {
    depth: f32,
    facing: (f32, f32),
}

/// Where the centre of pixel (`x`, `y`) is in a square of side `side` with
/// its corners rounded by `radius`, the square being inset by `margin`.
fn place(x: u32, y: u32, side: u32, margin: f32, radius: f32) -> Place {
    let half = side as f32 / 2.0;
    let (dx, dy) = (x as f32 + 0.5 - half, y as f32 + 0.5 - half);
    // Distance past the straight parts, into the corner's quarter circle.
    let flat = half - margin - radius;
    let (qx, qy) = (dx.abs() - flat, dy.abs() - flat);
    let (cx, cy) = (qx.max(0.0), qy.max(0.0));
    let corner = (cx * cx + cy * cy).sqrt();
    let outside = corner + qx.max(qy).min(0.0) - radius;
    let facing = if corner > 0.0 {
        (cx / corner * dx.signum(), cy / corner * dy.signum())
    } else if qx > qy {
        (dx.signum(), 0.0)
    } else {
        (0.0, dy.signum())
    };
    Place { depth: -outside, facing }
}

fn white(strength: f32) -> [u8; 4] {
    [(strength.clamp(0.0, 1.0) * 255.0).round() as u8; 4]
}

/// The side of the square picture for corners of this radius.
fn side(reach: f32) -> u32 {
    2 * reach.ceil() as u32 + 2
}

/// The light on a pane of glass with corners of `radius` pixels: a white
/// picture to lay over the pane, stretched by its corners, which are
/// `radius` rounded up.
pub fn sheen(radius: f32, scale: f32, dark: bool) -> Pixels {
    let side = side(radius);
    // The dark look is lit more gently.
    let (rest, lit, far, glow) = if dark { (0.16, 0.46, 0.32, 0.10) } else { (0.24, 0.72, 0.52, 0.17) };
    let rim = RIM * scale;
    let reach = (radius * GLOW).max(rim * 2.0);

    let mut data = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let Place { depth, facing } = place(x, y, side, 0.0, radius);
            let towards = (facing.0 * LIGHT.0 + facing.1 * LIGHT.1).max(0.0);
            let away = (-facing.0 * LIGHT.0 - facing.1 * LIGHT.1).max(0.0);
            // Soft at the very edge, so that the curve is not jagged.
            let inside = (depth + 0.5).clamp(0.0, 1.0);
            let on_rim = inside * (1.0 - (depth - rim)).clamp(0.0, 1.0);
            let line = rest + lit * towards.powf(1.3) + far * away.powf(1.8);
            let spread = (1.0 - depth / reach).clamp(0.0, 1.0).powi(2);
            let haze = glow * (0.3 + 0.7 * towards.max(0.6 * away)) * spread * inside;
            data.extend(white(on_rim * line + (1.0 - on_rim) * haze));
        }
    }
    Pixels { width: side, height: side, data }
}

/// The shadow around a pane with corners of `radius` pixels: a black
/// picture to lay under the pane, larger than it by `reach` on each side
/// and stretched by corners of `radius + reach` rounded up. There is no
/// shadow behind the pane itself, which is see-through.
pub fn shadow(radius: f32, reach: f32) -> Pixels {
    let side = side(radius + reach);
    let mut data = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let Place { depth, facing } = place(x, y, side, reach, radius);
            let away = -depth;
            // Strongest under the pane, faint beside it, almost none above.
            let below = 0.5 + 0.5 * facing.1;
            let dim = (1.0 - away / reach).clamp(0.0, 1.0).powi(2) * (0.08 + 0.30 * below);
            let outside = (away + 0.5).clamp(0.0, 1.0);
            let alpha = (dim * outside * 255.0).round() as u8;
            data.extend([0, 0, 0, alpha]);
        }
    }
    Pixels { width: side, height: side, data }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(pixels: &Pixels, x: u32, y: u32) -> u8 {
        pixels.data[((y * pixels.width + x) * 4 + 3) as usize]
    }

    #[test]
    fn the_rim_is_brightest_where_it_faces_the_light() {
        let lit = sheen(27.0, 1.0, false);
        assert_eq!(lit.width, 56);
        let middle = lit.width / 2;
        let (top, bottom) = (alpha(&lit, middle, 0), alpha(&lit, middle, lit.height - 1));
        let (left, right) = (alpha(&lit, 0, middle), alpha(&lit, lit.width - 1, middle));
        assert!(top > left && left > bottom && bottom > right, "{top} {left} {bottom} {right}");
        assert!(top > 180 && right > 40);
    }

    #[test]
    fn the_light_fades_inward_and_stops_at_the_corners() {
        let lit = sheen(27.0, 1.0, false);
        let middle = lit.width / 2;
        // Down from the top edge: rim, then glow, then clear glass.
        assert!(alpha(&lit, middle, 0) > alpha(&lit, middle, 3));
        assert!(alpha(&lit, middle, 3) > alpha(&lit, middle, 9));
        assert_eq!(alpha(&lit, middle, middle), 0);
        // Outside the rounded corner there is nothing.
        assert_eq!(alpha(&lit, 0, 0), 0);
        assert_eq!(alpha(&lit, 3, 3), 0);
        assert!(lit.data.chunks_exact(4).all(|pixel| pixel[0] == pixel[3]));
    }

    #[test]
    fn the_middle_row_and_column_can_be_repeated() {
        let lit = sheen(27.0, 1.0, false);
        let middle = lit.width / 2;
        for at in 0..lit.width {
            assert_eq!(alpha(&lit, middle - 1, at), alpha(&lit, middle, at));
            assert_eq!(alpha(&lit, at, middle - 1), alpha(&lit, at, middle));
        }
    }

    #[test]
    fn the_dark_look_is_lit_more_gently() {
        let (light, dark) = (sheen(27.0, 1.0, false), sheen(27.0, 1.0, true));
        let middle = light.width / 2;
        assert!(alpha(&dark, middle, 0) < alpha(&light, middle, 0));
        assert!(alpha(&dark, middle, 0) > 100);
    }

    #[test]
    fn the_shadow_lies_around_the_pane_and_mostly_under_it() {
        let shade = shadow(27.0, 14.0);
        let reach = 14u32;
        assert_eq!(shade.width, 2 * (27 + reach) + 2);
        let middle = shade.width / 2;
        // Nothing behind the pane.
        assert_eq!(alpha(&shade, middle, middle), 0);
        assert_eq!(alpha(&shade, middle, reach + 2), 0);
        // Just outside it: darkest below, lighter beside, lightest above.
        let below = alpha(&shade, middle, shade.height - reach + 1);
        let beside = alpha(&shade, reach - 2, middle);
        let above = alpha(&shade, middle, reach - 2);
        assert!(below > beside && beside > above, "{below} {beside} {above}");
        assert!(below > 50 && below < 120);
        // Gone at its outer edge.
        assert!(alpha(&shade, middle, shade.height - 1) <= 1);
        assert!(shade.data.chunks_exact(4).all(|pixel| pixel[0] == 0));
    }

    /// Writes the pictures over grey as `target/sheen.ppm` to look at:
    /// `cargo test -- --ignored look`.
    #[test]
    #[ignore]
    fn look() {
        let (wide, tall) = (420u32, 180u32);
        let radius = 27.0;
        let mut picture = vec![0u8; (wide * tall * 3) as usize];
        for (index, pixel) in picture.chunks_exact_mut(3).enumerate() {
            let x = index as u32 % wide;
            let stripe = if (x / 30) % 2 == 0 { [70, 110, 190] } else { [215, 190, 90] };
            pixel.copy_from_slice(&stripe);
        }
        // Lays a stretchable picture over a box, corners kept.
        let mut lay = |pixels: &Pixels, left: u32, top: u32, width: u32, height: u32, shade: u8| {
            let corner = pixels.width / 2 - 1;
            let from = |at: u32, length: u32| match at {
                at if at < corner => at,
                at if at >= length - corner => pixels.width - (length - at),
                _ => corner,
            };
            for y in 0..height {
                for x in 0..width {
                    let strength = alpha(pixels, from(x, width), from(y, height)) as f32 / 255.0;
                    let at = (((top + y) * wide + left + x) * 3) as usize;
                    for part in &mut picture[at..at + 3] {
                        *part = (*part as f32 * (1.0 - strength) + shade as f32 * strength) as u8;
                    }
                }
            }
        };
        let reach = 14u32;
        let (left, top, width, height) = (60, 56, 300, 68);
        lay(&shadow(radius, reach as f32), left - reach, top - reach, width + 2 * reach, height + 2 * reach, 0);
        lay(&sheen(radius, 1.0, false), left, top, width, height, 255);
        let mut file = format!("P6 {wide} {tall} 255\n").into_bytes();
        file.extend(picture);
        std::fs::write("target/sheen.ppm", file).unwrap();
    }
}
