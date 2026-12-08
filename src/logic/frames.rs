//! Frame timing from the file's own frame start times (`ft`, seconds, ascending).

/// The middle value.
pub fn median(a: &[f64]) -> f64 {
    let mut s = a.to_vec();
    s.sort_by(f64::total_cmp);
    s.get(s.len() / 2).copied().unwrap_or(0.0)
}

/// Index of the frame showing at time t: the nearest frame start, so small timestamp rounding between
/// the file and the player doesn't land on the frame before.
pub fn frame_at(ft: &[f64], t: f64) -> usize {
    let lo = ft.partition_point(|x| *x <= t).saturating_sub(1);
    if lo + 1 < ft.len() && ft[lo + 1] - t < (ft[lo + 1] - ft[lo]) / 2.0 {
        lo + 1
    } else {
        lo
    }
}

fn gaps(ft: &[f64]) -> Vec<f64> {
    ft.windows(2).map(|w| w[1] - w[0]).collect()
}

/// Whether frames are unevenly spaced: over 2% of gaps differ from the median by more than a quarter.
pub fn is_vfr(ft: &[f64]) -> bool {
    if ft.len() < 10 {
        return false;
    }
    let g = gaps(ft);
    let m = median(&g);
    g.iter().filter(|x| (*x - m).abs() > m * 0.25).count() as f64 > g.len() as f64 * 0.02
}

/// Standard rates a variable-frame-rate recording is matched to.
pub const STD_FPS: [f64; 17] = [240., 165., 144., 120., 100., 90., 75., 60., 50., 48., 30., 25., 24., 20., 15., 12., 10.];

/// The rate a recording runs at. With a variable frame rate the reported rate is an average (a 60 fps
/// game recording that drops frames can report 38.986), so the rate comes from the frame timings: the
/// average of the single-frame gaps (those within 1.5x of the shortest), then the nearest standard rate.
pub fn src_rate(ft: Option<&[f64]>, avg: f64) -> f64 {
    let Some(ft) = ft.filter(|f| f.len() >= 40 && is_vfr(f)) else { return avg };
    let mut g: Vec<f64> = gaps(ft).into_iter().filter(|x| *x > 0.0).collect();
    g.sort_by(f64::total_cmp);
    if g.is_empty() {
        return avg;
    }
    let lo = g[(g.len() as f64 * 0.05) as usize];
    let one: Vec<f64> = g.into_iter().filter(|x| *x <= lo * 1.5).collect();
    let gap = one.iter().sum::<f64>() / one.len() as f64;
    if gap.is_nan() || gap <= 0.0 {
        return avg;
    }
    let r = avg.max(1.0 / gap);
    STD_FPS.into_iter().find(|x| (x - r).abs() / x < 0.03).unwrap_or_else(|| r.round())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn even(n: usize, fps: f64) -> Vec<f64> {
        (0..n).map(|i| (i as f64 / fps * 1000.0).round() / 1000.0).collect()
    }
    /// A 60 fps recording that drops every `every`-th frame.
    pub fn dropping(n: usize, every: usize) -> Vec<f64> {
        let mut t = 0.0;
        (0..n)
            .map(|i| {
                let x = (t * 1000.0_f64).round() / 1000.0;
                t += if i % every == every - 1 { 2.0 } else { 1.0 } / 60.0;
                x
            })
            .collect()
    }

    #[test]
    fn frame_at_finds_the_nearest_start() {
        let ft = even(10, 10.0);
        assert_eq!([0.0, 0.31, 0.399, 5.0, -1.0].map(|t| frame_at(&ft, t)), [0, 3, 4, 9, 0]);
    }

    #[test]
    fn variable_rates() {
        assert!(!is_vfr(&even(100, 30.0)) && is_vfr(&dropping(100, 10)) && !is_vfr(&even(5, 30.0)));
        assert_eq!(src_rate(Some(&dropping(400, 10)), 54.5), 60.0);
        assert_eq!(src_rate(Some(&even(400, 30.0)), 29.97), 29.97);
        assert_eq!(src_rate(Some(&dropping(30, 10)), 54.5), 54.5);
        assert_eq!(src_rate(None, 60.0), 60.0);
    }
}
