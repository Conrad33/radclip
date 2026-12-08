//! The clip range on the seek bar: setting its ends, dragging them, which end a press picks up, and
//! where the two time labels go.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge {
    Start,
    End,
}

/// How far the other end moves when setting one end would leave nothing between them, seconds.
const PUSH: f64 = 10.0;

/// Sets one end to t. When that would close the range, the other end moves `PUSH` seconds away.
pub fn set_edge((s, e): (f64, f64), which: Edge, t: f64, dur: f64) -> (f64, f64) {
    match which {
        Edge::Start => (t, if e <= t { dur.min(t + PUSH) } else { e }),
        Edge::End => (if s >= t { (t - PUSH).max(0.0) } else { s }, t),
    }
}

/// Drags one end to t: kept inside the video, and at least `gap` (a frame) from the other end.
pub fn drag_edge((s, e): (f64, f64), which: Edge, t: f64, dur: f64, gap: f64) -> (f64, f64) {
    let t = t.min(dur).max(0.0);
    match which {
        Edge::Start => (t.min(e - gap), e),
        Edge::End => (s, t.max(s + gap)),
    }
}

/// Which end a press at x picks up: the nearer one within 10 pixels. When both ends are at the same
/// spot, a press left of it takes the start, so the range can open either way.
pub fn grab_edge(x: f64, xs: f64, xe: f64) -> Option<Edge> {
    let (ds, de) = ((x - xs).abs(), (x - xe).abs());
    if ds.min(de) > 10.0 {
        return None;
    }
    Some(if ds < de || (ds == de && x < xs) { Edge::Start } else { Edge::End })
}

/// Where the two time labels' centres go: over their ends, kept half a label inside the bar, and when
/// too close, moved apart around their midpoint so both stay readable.
pub fn label_spots(a: f64, b: f64, width: f64) -> (f64, f64) {
    const HALF: f64 = 34.0;
    const GAP: f64 = 74.0;
    let inside = |x: f64, m: f64| x.min(width - m).max(m);
    let (xa, xb) = (inside(a, HALF), inside(b, HALF));
    if xb - xa >= GAP {
        return (xa, xb);
    }
    let m = inside(f64::midpoint(xa, xb), HALF + GAP / 2.0);
    (m - GAP / 2.0, m + GAP / 2.0)
}

#[cfg(test)]
mod tests {
    use super::{Edge::*, *};

    #[test]
    fn set_edge_pushes_the_other_end() {
        assert_eq!(set_edge((2., 20.), Start, 5., 60.), (5., 20.));
        assert_eq!(set_edge((2., 20.), End, 15., 60.), (2., 15.));
        assert_eq!(set_edge((2., 20.), Start, 20., 60.), (20., 30.));
        assert_eq!(set_edge((30., 40.), End, 25., 60.), (15., 25.));
        assert_eq!(set_edge((0., 5.), Start, 55., 60.), (55., 60.));
        assert_eq!(set_edge((30., 40.), End, 4., 60.), (0., 4.));
    }

    #[test]
    fn drag_edge_keeps_a_frame_between() {
        assert_eq!(drag_edge((5., 10.), Start, -3., 60., 0.5), (0., 10.));
        assert_eq!(drag_edge((5., 10.), End, 99., 60., 0.5), (5., 60.));
        assert_eq!(drag_edge((5., 10.), Start, 12., 60., 0.5), (9.5, 10.));
        assert_eq!(drag_edge((5., 10.), End, 2., 60., 0.5), (5., 5.5));
    }

    #[test]
    fn grabbing() {
        assert_eq!([102., 295., 200., 111., 110.].map(|x| grab_edge(x, 100., 300.)), [Some(Start), Some(End), None, None, Some(Start)]);
        assert_eq!([95., 105., 100.].map(|x| grab_edge(x, 100., 100.)), [Some(Start), Some(End), Some(End)]);
    }

    #[test]
    fn labels() {
        assert_eq!(label_spots(200., 600., 1000.), (200., 600.));
        assert_eq!(label_spots(0., 1000., 1000.), (34., 966.));
        assert_eq!(label_spots(480., 520., 1000.), (463., 537.));
        assert_eq!(label_spots(0., 10., 1000.), (34., 108.));
        assert_eq!(label_spots(995., 1000., 1000.), (892., 966.));
    }
}
