//! Matched `sharedElement` tags, unmatched tags, and reduced motion.

use flow_kernel::{
    Bounds, Points, Size,
    navigation::{SharedFlight, match_shared_elements},
};

fn box_at(x: f32, y: f32, w: f32, h: f32) -> Bounds<Points> {
    Bounds {
        origin: flow_kernel::Point {
            x: Points(x),
            y: Points(y),
        },
        size: Size {
            width: Points(w),
            height: Points(h),
        },
    }
}

#[test]
fn matched_tags_fly_and_reduced_motion_fades() {
    let from = box_at(0.0, 0.0, 10.0, 10.0);
    let to = box_at(20.0, 0.0, 30.0, 10.0);
    let flights: Vec<SharedFlight> =
        match_shared_elements(&[("card", from), ("gone", from)], &[("card", to)], false);
    assert_eq!(flights.len(), 1);
    let (mid, opacity) = flights[0].at(0.5);
    assert_eq!(opacity, 1.0);
    assert_eq!(mid.origin.x, Points(10.0));
    let faded = match_shared_elements(&[("card", from)], &[("card", to)], true);
    assert_eq!(faded[0].at(0.25).1, 0.25);
    assert!(match_shared_elements(&[("only", from)], &[("else", to)], false).is_empty());
}
