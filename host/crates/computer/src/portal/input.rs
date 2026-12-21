//! Input events through the `RemoteDesktop` portal.

use super::{Monitor, Session};
use crate::input::{Button, DRAG_STEP, Event, Point, Press, ScrollUnit, drag_path};
use anyhow::Result;
use ashpd::desktop::remote_desktop::{Axis, KeyState, NotifyPointerAxisOptions};

/// Linux input event codes (`linux/input-event-codes.h`).
const BTN_LEFT: i32 = 0x110;
const BTN_RIGHT: i32 = 0x111;
const BTN_MIDDLE: i32 = 0x112;
/// Scroll lines one event sends at most.
const MAX_LINES: f64 = 50.0;

fn code(button: Button) -> i32 {
    match button {
        Button::Left => BTN_LEFT,
        Button::Right => BTN_RIGHT,
        Button::Middle => BTN_MIDDLE,
    }
}

/// How the pointer gets somewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Motion {
    /// To a point of the monitor.
    To(Point),
    /// By logical pixels.
    By(Point),
}

/// The motions to `to`. The portal refuses a position past the monitor's `size` in logical pixels, also where positions
/// count its picture's pixels (`scale` of them to a logical one), so the rest of the way is relative. While a button is
/// held the pointer is at `from` and goes on from there, so nothing is drawn through a point in between.
fn motions((width, height): (f64, f64), scale: f64, from: Option<Point>, to: Point) -> Vec<Motion> {
    if (0.0..width).contains(&to.0) && (0.0..height).contains(&to.1) {
        return vec![Motion::To(to)];
    }
    let by = |from: Point| Motion::By(((to.0 - from.0) / scale, (to.1 - from.1) / scale));
    if let Some(from) = from {
        return vec![by(from)];
    }
    let reachable = (to.0.clamp(0.0, width - 1.0), to.1.clamp(0.0, height - 1.0));
    vec![Motion::To(reachable), by(reachable)]
}

/// `event` on `monitor`, its positions in points of which `scale` make a logical pixel.
pub(super) async fn perform(on: &Session, monitor: &Monitor, scale: f64, event: &Event) -> Result<()> {
    let (rd, session) = (&on.remote, &on.handle);
    let size = (f64::from(monitor.size.0), f64::from(monitor.size.1));
    let go = |from: Option<Point>, to: Point| async move {
        for motion in motions(size, scale, from, to) {
            match motion {
                Motion::To((x, y)) => {
                    rd.notify_pointer_motion_absolute(session, monitor.node, x, y, Default::default()).await?;
                }
                Motion::By((dx, dy)) => rd.notify_pointer_motion(session, dx, dy, Default::default()).await?,
            }
        }
        anyhow::Ok(())
    };
    let move_to = |to: Point| go(None, to);
    let press =
        |button: Button, state: KeyState| rd.notify_pointer_button(session, code(button), state, Default::default());
    let key = |sym: i32, state: KeyState| rd.notify_keyboard_keysym(session, sym, state, Default::default());
    let hold = |modifiers: &[i32], state: KeyState| {
        let modifiers = modifiers.to_vec();
        async move {
            for m in modifiers {
                key(m, state).await?;
            }
            anyhow::Ok(())
        }
    };
    match event {
        Event::Move(at) => {
            let from = on.held().as_mut().map(|held| std::mem::replace(held, *at));
            go(from, *at).await?;
        }
        Event::Down(Press { at, button, modifiers }) => {
            move_to(*at).await?;
            hold(modifiers, KeyState::Pressed).await?;
            press(*button, KeyState::Pressed).await?;
            *on.held() = Some(*at);
        }
        Event::Up(Press { at, button, modifiers }) => {
            let from = on.held().take();
            go(from, *at).await?;
            press(*button, KeyState::Released).await?;
            hold(modifiers, KeyState::Released).await?;
        }
        Event::Click { at, button, count, modifiers } => {
            move_to(*at).await?;
            hold(modifiers, KeyState::Pressed).await?;
            for _ in 0..*count {
                press(*button, KeyState::Pressed).await?;
                press(*button, KeyState::Released).await?;
            }
            hold(modifiers, KeyState::Released).await?;
        }
        Event::Drag { from, to } => {
            move_to(*from).await?;
            press(Button::Left, KeyState::Pressed).await?;
            let mut at = *from;
            for point in drag_path(*from, *to) {
                tokio::time::sleep(DRAG_STEP).await;
                go(Some(std::mem::replace(&mut at, point)), point).await?;
            }
            press(Button::Left, KeyState::Released).await?;
        }
        Event::Scroll { at, dx, dy, unit } => {
            move_to(*at).await?;
            match unit {
                ScrollUnit::Pixel => {
                    rd.notify_pointer_axis(session, *dx, *dy, NotifyPointerAxisOptions::default().set_finish(true))
                        .await?;
                }
                ScrollUnit::Line => {
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "float to integer, which std can't check: clamped to MAX_LINES"
                    )]
                    for (axis, steps) in [
                        (Axis::Vertical, dy.round().clamp(-MAX_LINES, MAX_LINES) as i32),
                        (Axis::Horizontal, dx.round().clamp(-MAX_LINES, MAX_LINES) as i32),
                    ] {
                        if steps != 0 {
                            rd.notify_pointer_axis_discrete(session, axis, steps, Default::default()).await?;
                        }
                    }
                }
            }
        }
        Event::Text(text) => {
            for c in text.chars() {
                let sym = crate::input::char_keysym(c);
                key(sym, KeyState::Pressed).await?;
                key(sym, KeyState::Released).await?;
            }
        }
        Event::Key { sym, modifiers } => {
            hold(modifiers, KeyState::Pressed).await?;
            key(*sym, KeyState::Pressed).await?;
            key(*sym, KeyState::Released).await?;
            hold(modifiers, KeyState::Released).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_reaches_the_whole_monitor_at_any_scale() {
        // GNOME's fractional scaling at 200 %: 1920×1080 pixels, 960×540 logical ones.
        let go = |from, to| motions((960.0, 540.0), 2.0, from, to);
        assert_eq!(go(None, (480.0, 324.0)), [Motion::To((480.0, 324.0))]);
        assert_eq!(
            go(None, (1440.0, 864.0)),
            [Motion::To((959.0, 539.0)), Motion::By((240.5, 162.5))],
            "past what the portal takes"
        );
        assert_eq!(go(Some((1440.0, 864.0)), (1500.0, 864.0)), [Motion::By((30.0, 0.0))], "a drag goes straight on");
        assert_eq!(go(Some((1440.0, 864.0)), (100.0, 100.0)), [Motion::To((100.0, 100.0))]);
        assert_eq!(
            motions((1920.0, 1080.0), 1.0, None, (1920.0, 500.0)),
            [Motion::To((1919.0, 500.0)), Motion::By((1.0, 0.0))],
            "the very edge"
        );
    }
}
