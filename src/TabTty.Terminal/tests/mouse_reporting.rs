use std::mem::MaybeUninit;
use tabtty_terminal::*;

#[path = "support/handle.rs"]
mod handle;

#[test]
fn reporting_agrees_across_receive_display_and_snapshot() {
    let display = handle::Handle::create(80, 5, 100, 0, false);
    let h = display.0;
    let sgr = 1 << 31;
    let mut original = None;
    let mut enabled = None;
    for (input, mode, generation) in [
        ("", 0, 0),
        ("\x1b[?1;2004h", 0, 0),
        ("\x1b[?1002h", 1002, 1),
        ("\x1b[?1002h", 1002, 2),
        ("\x1b[?1006h", sgr | 1002, 3),
        ("\x1b[?1006h", sgr | 1002, 4),
        ("\x1b[?1002l", sgr, 5),
        ("\x1b[?1006l", 0, 6),
        ("\x1b[?1002;1006h", sgr | 1002, 8),
        ("\x1b[!p", sgr | 1002, 8),
        ("\x1bc", 0, 9),
    ] {
        unsafe {
            let mut effects = MaybeUninit::uninit();
            let mut state = MaybeUninit::uninit();
            let mut snapshot = MaybeUninit::uninit();
            assert_eq!(
                tc_feed(
                    h,
                    0,
                    input.as_ptr(),
                    input.len() as u32,
                    0,
                    effects.as_mut_ptr()
                ),
                0
            );
            let e = effects.assume_init();
            assert_eq!(tc_screen_state(h, state.as_mut_ptr()), 0);
            let s = state.assume_init();
            assert_eq!(tc_snapshot(h, snapshot.as_mut_ptr()), 0);
            let v = snapshot.assume_init();
            for actual in [
                (e.mouse_tracking, e.mouse_generation),
                (s.mouse_tracking, s.mouse_generation),
                (v.mouse_tracking, v.mouse_generation),
            ] {
                assert_eq!(actual, (mode, generation), "{input:?}");
            }
            if input.is_empty() {
                original = Some(s.flags);
            } else if generation == 0 {
                enabled = Some(s.flags);
                assert_ne!(enabled, original);
            } else if input == "\x1bc" {
                assert_eq!(Some(s.flags), original);
            } else if input != "\x1b[!p" {
                assert_eq!(Some(s.flags), enabled);
            }
        }
    }
}
