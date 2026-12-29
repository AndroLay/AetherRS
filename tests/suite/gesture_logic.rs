//! Tests of touchpad gestures and precision touchpad frames.
use aether_rs::gesture_logic::{
    w12_gest_feed, w12_gest_lift, w12_ptp_add, W12Gest, W12PtpContact, W12PtpFrame, W12G_DESK_NEXT,
    W12G_DESK_PREV, W12G_NONE, W12G_SW_COMMIT, W12G_SW_STEP_BACK, W12G_SW_STEP_FWD, W12G_UP,
    W12_GEST_DEFAULT,
};

#[test]
fn gestures_work() {
    let c = &W12_GEST_DEFAULT;

    // Switching programs: three fingers to the right, then to the left, then lifted (commit).
    let mut g = W12Gest::default();
    assert_eq!(w12_gest_feed(&mut g, c, 3, 0.50, 0.50), W12G_NONE);
    assert_eq!(w12_gest_feed(&mut g, c, 3, 0.57, 0.51), W12G_SW_STEP_FWD);
    assert_eq!(g.mode, 1);
    assert_eq!(w12_gest_feed(&mut g, c, 3, 0.70, 0.51), W12G_NONE);
    assert_eq!(w12_gest_feed(&mut g, c, 3, 0.72, 0.52), W12G_SW_STEP_FWD);
    assert_eq!(w12_gest_feed(&mut g, c, 3, 0.56, 0.52), W12G_SW_STEP_BACK);
    assert_eq!(w12_gest_feed(&mut g, c, 0, 0.0, 0.0), W12G_SW_COMMIT);
    assert!(g.mode == 0 && g.fingers == 0);

    // Changing desktops: four fingers, once per gesture.
    let mut d = W12Gest::default();
    assert_eq!(w12_gest_feed(&mut d, c, 4, 0.5, 0.5), W12G_NONE);
    assert_eq!(w12_gest_feed(&mut d, c, 4, 0.40, 0.5), W12G_DESK_NEXT);
    assert_eq!(w12_gest_feed(&mut d, c, 4, 0.20, 0.5), W12G_NONE); // once per gesture
    assert_eq!(w12_gest_lift(&mut d), W12G_NONE);

    // Three fingers upwards.
    let mut v = W12Gest::default();
    assert_eq!(w12_gest_feed(&mut v, c, 3, 0.5, 0.5), W12G_NONE);
    assert_eq!(w12_gest_feed(&mut v, c, 3, 0.52, 0.38), W12G_UP);

    // Diagonal: no direction stands out yet.
    let mut diag = W12Gest::default();
    assert_eq!(w12_gest_feed(&mut diag, c, 3, 0.5, 0.5), W12G_NONE);
    assert_eq!(w12_gest_feed(&mut diag, c, 3, 0.57, 0.56), W12G_NONE);

    // Scrolling with two fingers is not a gesture.
    let mut two = W12Gest::default();
    assert_eq!(w12_gest_feed(&mut two, c, 2, 0.5, 0.5), W12G_NONE);
    assert_eq!(w12_gest_feed(&mut two, c, 2, 0.9, 0.5), W12G_NONE);

    // Three to four fingers before a mode was chosen: start again with four.
    let mut grow = W12Gest::default();
    assert_eq!(w12_gest_feed(&mut grow, c, 3, 0.5, 0.5), W12G_NONE);
    assert_eq!(w12_gest_feed(&mut grow, c, 4, 0.5, 0.5), W12G_NONE);
    assert_eq!(grow.fingers, 4);
    assert_eq!(w12_gest_feed(&mut grow, c, 4, 0.62, 0.5), W12G_DESK_PREV);

    // A hybrid frame: four contacts in two reports, one palm without confidence.
    let mut f = W12PtpFrame::default();
    let a = [
        W12PtpContact { x: 100, y: 200, tip: true, confident: true },
        W12PtpContact { x: 300, y: 200, tip: true, confident: true },
    ];
    let b = [
        W12PtpContact { x: 500, y: 200, tip: true, confident: true },
        W12PtpContact { x: 700, y: 900, tip: true, confident: false },
    ];
    assert_eq!(w12_ptp_add(&mut f, 4, &a, 2), 0);
    assert_eq!(w12_ptp_add(&mut f, 0, &b, 2), 1);
    assert!(f.fingers == 3 && f.sx == 900 && f.sy == 600);
    assert_eq!(w12_ptp_add(&mut f, 0, &b, 2), 0); // an orphan report is ignored
}
