//! Tests of `aether_rs::start_lists`: pure functions, without registry, files or processes.
use aether_rs::start_lists::{w12_start_build_pin_indices, AppLike};

// A program with only the fields the lists need.
#[derive(Clone, Copy)]
struct TestApp {
    spin: i32,
    pin: i32,
}

impl AppLike for TestApp {
    fn spin(&self) -> i32 {
        self.spin
    }

    fn pin(&self) -> i32 {
        self.pin
    }
}

// Text in a fixed buffer; the rest is zero.
// The buffer's content up to its first NUL.
#[test]
fn explicit_order_keeps_duplicate_ranks_stable() {
    let apps = [
        TestApp { spin: 3, pin: -1 },
        TestApp { spin: 1, pin: 0 },
        TestApp { spin: 2, pin: 1 },
        TestApp { spin: 2, pin: 0 },
        TestApp { spin: 0, pin: 1 },
        TestApp { spin: 5, pin: -1 },
        TestApp { spin: 0, pin: -1 },
        TestApp { spin: 0, pin: -1 },
    ];
    let mut out = [0i32; 3];
    let n = w12_start_build_pin_indices(&apps, 8, 3, &mut out);
    assert_eq!(n, 3);
    assert_eq!(out, [1, 2, 3]);
}

#[test]
fn sparse_orders_and_limit() {
    let apps = [
        TestApp { spin: 10, pin: -1 },
        TestApp { spin: 2, pin: -1 },
        TestApp { spin: 5, pin: -1 },
        TestApp { spin: 0, pin: -1 },
        TestApp { spin: 0, pin: -1 },
    ];
    let mut out = [0i32; 2];
    let n = w12_start_build_pin_indices(&apps, 5, 2, &mut out);
    assert_eq!(n, 2);
    assert_eq!(out, [1, 2]);
}

#[test]
fn dock_fallback_keeps_left_then_right() {
    let apps = [
        TestApp { spin: 0, pin: 1 },
        TestApp { spin: 0, pin: 0 },
        TestApp { spin: 0, pin: 1 },
        TestApp { spin: 0, pin: 0 },
        TestApp { spin: 0, pin: -1 },
    ];
    let mut out = [0i32; 3];
    let n = w12_start_build_pin_indices(&apps, 5, 3, &mut out);
    assert_eq!(n, 3);
    assert_eq!(out, [1, 3, 0]);
}

#[test]
fn no_pins_returns_empty() {
    let apps = [TestApp { spin: 0, pin: -1 }; 3];
    let mut out = [0i32; 3];
    assert_eq!(w12_start_build_pin_indices(&apps, 3, 3, &mut out), 0);
}
