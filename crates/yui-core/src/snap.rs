//! Tighten a box the vision model gave to the thing actually drawn there
//! (button_plan 8: the ring must hold the icon, not its neighbour). The
//! model's boxes can sit some pixels off; the pixels themselves say where
//! an icon starts and ends against its background.

use crate::frame::Rgb;

/// How far a pixel must be from the background to count as ink (0-255).
const INK: u8 = 36;

/// The ink run in `profile` that overlaps `[lo, hi)` the most, as
/// `(start, end)` indexes; gaps of up to `join` empty entries join a run
/// (the space between two words of one label).
fn best_run(profile: &[usize], need: usize, lo: usize, hi: usize, join: usize) -> Option<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < profile.len() {
        if profile[i] >= need {
            let start = i;
            let mut end = i + 1;
            let mut gap = 0;
            let mut j = i + 1;
            while j < profile.len() {
                if profile[j] >= need {
                    end = j + 1;
                    gap = 0;
                } else {
                    gap += 1;
                    if gap > join {
                        break;
                    }
                }
                j += 1;
            }
            runs.push((start, end));
            i = end;
        } else {
            i += 1;
        }
    }
    runs.into_iter()
        .map(|(a, b)| (a, b, b.min(hi).saturating_sub(a.max(lo))))
        .filter(|r| r.2 > 0)
        .max_by_key(|r| r.2)
        .map(|(a, b, _)| (a, b))
}

/// `b` = (x0, y0, x1, y1) in `img` pixels, tightened to the ink inside it,
/// or None when the pixels do not say clearly (then keep `b`).
pub fn snap(img: &Rgb, b: (u32, u32, u32, u32)) -> Option<(u32, u32, u32, u32)> {
    let (bx0, by0, bx1, by1) = (b.0 as usize, b.1 as usize, b.2 as usize, b.3 as usize);
    let (bw, bh) = (bx1.checked_sub(bx0)?, by1.checked_sub(by0)?);
    if bw < 4 || bh < 4 || bx1 > img.width || by1 > img.height {
        return None;
    }
    let m = bw.max(bh) * 6 / 10;
    let (ex0, ey0) = (bx0.saturating_sub(m), by0.saturating_sub(m));
    let (ex1, ey1) = ((bx1 + m).min(img.width), (by1 + m).min(img.height));
    let px = |x: usize, y: usize| {
        let i = (y * img.width + x) * 3;
        [img.data[i], img.data[i + 1], img.data[i + 2]]
    };
    // The background: the median colour around the edge of the wider area.
    let mut edge: Vec<[u8; 3]> = Vec::new();
    for x in ex0..ex1 {
        edge.push(px(x, ey0));
        edge.push(px(x, ey1 - 1));
    }
    for y in ey0..ey1 {
        edge.push(px(ex0, y));
        edge.push(px(ex1 - 1, y));
    }
    let mut bg = [0u8; 3];
    for (c, v) in bg.iter_mut().enumerate() {
        let mut ch: Vec<u8> = edge.iter().map(|p| p[c]).collect();
        ch.sort_unstable();
        *v = ch[ch.len() / 2];
    }
    let ink = |x: usize, y: usize| {
        let p = px(x, y);
        (0..3).any(|c| p[c].abs_diff(bg[c]) > INK)
    };
    // Columns, over the rows of the box (a little taller).
    let (ry0, ry1) = (by0.saturating_sub(bh / 5).max(ey0), (by1 + bh / 5).min(ey1));
    let cols: Vec<usize> = (ex0..ex1).map(|x| (ry0..ry1).filter(|&y| ink(x, y)).count()).collect();
    let (c0, c1) = best_run(
        &cols,
        ((ry1 - ry0) / 12).max(2),
        bx0 - ex0,
        bx1 - ex0,
        (bh / 3).clamp(2, 10),
    )?;
    let (x0, x1) = (ex0 + c0, ex0 + c1);
    // Rows, over the columns found.
    let rows: Vec<usize> = (ey0..ey1).map(|y| (x0..x1).filter(|&x| ink(x, y)).count()).collect();
    let (r0, r1) = best_run(
        &rows,
        ((x1 - x0) / 12).max(2),
        by0 - ey0,
        by1 - ey0,
        (bh / 3).clamp(2, 10),
    )?;
    let (y0, y1) = (ey0 + r0, ey0 + r1);
    // Only a clear answer: about the box's size, near where it was.
    let (w, h) = (x1 - x0, y1 - y0);
    let ok_size = |a: usize, b: usize| a * 10 >= b * 35 / 10 && a * 10 <= b * 18;
    let shift = ((x0 + x1) as i64 - (bx0 + bx1) as i64)
        .abs()
        .max(((y0 + y1) as i64 - (by0 + by1) as i64).abs())
        / 2;
    if !ok_size(w, bw) || !ok_size(h, bh) || shift as usize > bw.max(bh) * 8 / 10 {
        return None;
    }
    Some((x0 as u32, y0 as u32, x1 as u32, y1 as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(w: usize, h: usize, rects: &[(usize, usize, usize, usize, [u8; 3])]) -> Rgb {
        let mut data = vec![40u8; w * h * 3];
        for &(x0, y0, x1, y1, c) in rects {
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y * w + x) * 3;
                    data[i..i + 3].copy_from_slice(&c);
                }
            }
        }
        Rgb {
            width: w,
            height: h,
            data,
        }
    }

    #[test]
    fn a_box_off_to_the_right_snaps_onto_its_icon() {
        // Two taskbar icons with a gap; the model's box hangs right.
        let i = img(
            400,
            60,
            &[(100, 15, 130, 45, [230, 120, 70]), (142, 15, 172, 45, [60, 120, 230])],
        );
        let got = snap(&i, (110, 12, 145, 48)).unwrap();
        assert_eq!(got, (100, 15, 130, 45));
    }

    #[test]
    fn a_good_box_stays_put() {
        let i = img(400, 60, &[(100, 15, 130, 45, [230, 120, 70])]);
        assert_eq!(snap(&i, (99, 14, 131, 46)), Some((100, 15, 130, 45)));
    }

    #[test]
    fn two_words_of_one_label_stay_together() {
        // "Đăng nhập": two blocks of ink 5 px apart, 16 px tall.
        let i = img(
            400,
            60,
            &[(100, 20, 140, 36, [250, 250, 250]), (145, 20, 190, 36, [250, 250, 250])],
        );
        assert_eq!(snap(&i, (98, 18, 192, 38)), Some((100, 20, 190, 36)));
    }

    #[test]
    fn nothing_clear_means_no_change() {
        let i = img(400, 60, &[]);
        assert_eq!(snap(&i, (100, 15, 130, 45)), None);
        // Ink much bigger than the box (a whole panel): not an icon.
        let i = img(400, 60, &[(0, 0, 400, 60, [200, 200, 200])]);
        assert_eq!(snap(&i, (100, 15, 130, 45)), None);
    }
}
