//! Touch input between the touchscreen and the client.
//!
//! eGalax controllers lose releases and report phantom touches, so:
//! - a touch on a dark display only wakes it, the client doesn't get it
//! - a new down on a slot which is still down first ends the old touch
//! - all touches are cancelled when the display turns off or the
//!   touchscreen disappears
//! - a touch without any motion for 30s is stuck (a real finger always
//!   jitters), the client gets it cancelled (or an up if another finger is
//!   down) and the rest of it is ignored

use crate::state::State;
use crate::touch_stats::HELD_TOO_LONG;

use std::time::Instant;

use serde_json::json;
use smithay::backend::input::TouchSlot;
use smithay::input::touch::{DownEvent, MotionEvent, UpEvent};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};

type Pos = Point<f64, Logical>;

#[derive(Default)]
pub struct Touches {
	/// touch points that woke the display, these are not forwarded
	swallowed: Vec<TouchSlot>,
	/// touch points the client got a down for and no up yet
	forwarded: Vec<Forwarded>,
}

struct Forwarded {
	slot: TouchSlot,
	/// the last position
	pos: Pos,
	/// the last down or motion
	moved: Instant,
}

impl Touches {
	/// Touch points without a motion for longer than HELD_TOO_LONG.
	fn stuck(&self, now: Instant) -> Vec<(TouchSlot, Pos)> {
		self.forwarded
			.iter()
			.filter(|f| now.duration_since(f.moved) > HELD_TOO_LONG)
			.map(|f| (f.slot, f.pos))
			.collect()
	}
}

impl State {
	pub fn touch_down(&mut self, slot: TouchSlot, pos: Option<Pos>, time: u32) {
		let size = self.output_size().map(|g| g.size);
		self.touch_stats.down(slot.into(), pos, size, !self.awake);

		// a new down means the controller lost the up of the last touch on
		// this slot, end that one first
		self.touches.swallowed.retain(|s| *s != slot);
		self.end_forwarded(slot, time);

		// a touch on a dark display only wakes it up, the client should not
		// get a tap the user could not see
		if !self.awake {
			self.touch_event("touch_down", slot, pos, false, true);
			self.set_awake(true);
			self.touches.swallowed.push(slot);
			return;
		}

		let (Some(touch), Some(pos)) = (self.seat.get_touch(), pos) else {
			return;
		};
		let under = self.surface_under(pos);
		self.touch_event("touch_down", slot, Some(pos), under.is_some(), false);
		self.touches.forwarded.push(Forwarded {
			slot,
			pos,
			moved: Instant::now(),
		});
		touch.down(
			self,
			under,
			&DownEvent {
				slot,
				location: pos,
				serial: SERIAL_COUNTER.next_serial(),
				time,
			},
		);
	}

	pub fn touch_motion(
		&mut self,
		slot: TouchSlot,
		pos: Option<Pos>,
		time: u32,
	) {
		let Some(pos) = pos else {
			return;
		};
		let Some(f) =
			self.touches.forwarded.iter_mut().find(|f| f.slot == slot)
		else {
			// swallowed, stuck or never seen
			return;
		};
		f.pos = pos;
		f.moved = Instant::now();

		let Some(touch) = self.seat.get_touch() else {
			return;
		};
		let under = self.surface_under(pos);
		self.touch_event(
			"touch_motion",
			slot,
			Some(pos),
			under.is_some(),
			false,
		);
		touch.motion(
			self,
			under,
			&MotionEvent {
				slot,
				location: pos,
				time,
			},
		);
	}

	pub fn touch_up(&mut self, slot: TouchSlot, time: u32) {
		self.touch_stats.up(slot.into());

		let swallowed = self.touches.swallowed.iter().position(|s| *s == slot);
		if let Some(i) = swallowed {
			self.touch_event("touch_up", slot, None, false, true);
			self.touches.swallowed.swap_remove(i);
			return;
		}

		self.touch_event("touch_up", slot, None, false, false);
		// an up the client never got a down for is not forwarded
		self.end_forwarded(slot, time);
	}

	pub fn touch_frame(&mut self) {
		if let Some(touch) = self.seat.get_touch() {
			touch.frame(self);
		}
	}

	/// The touchscreen cancelled its touches or disappeared.
	pub fn touch_device_cancel(&mut self) {
		self.debug.event("touch_cancel", json!({}));
		self.touch_stats.cancel();
		self.touches.swallowed.clear();
		self.cancel_touches();
	}

	/// Tells the client that all its touch points are gone.
	pub fn cancel_touches(&mut self) {
		let forwarded = std::mem::take(&mut self.touches.forwarded);
		let Some(touch) = self.seat.get_touch() else {
			return;
		};
		if forwarded.is_empty() {
			return;
		}

		// smithay only cancels touch points with an event after their last
		// frame, so give every point one more motion
		for f in forwarded {
			touch.motion(
				self,
				None,
				&MotionEvent {
					slot: f.slot,
					location: f.pos,
					time: self.start_time.elapsed().as_millis() as u32,
				},
			);
		}
		touch.cancel(self);
	}

	/// Ends the touch points the controller holds down without any motion,
	/// it lost their release. The rest of such a touch is ignored like an up
	/// the client never got a down for.
	pub fn cancel_stuck_touches(&mut self) {
		let stuck = self.touches.stuck(Instant::now());
		if stuck.is_empty() {
			return;
		}

		for (slot, pos) in &stuck {
			self.touch_stats.stuck(i32::from(*slot), *pos);
			self.touch_event("touch_stuck", *slot, Some(*pos), false, false);
		}

		// wl_touch can only cancel all points, so if a real finger is down
		// too only end the stuck ones with an up (the client may take that
		// as a release)
		if stuck.len() == self.touches.forwarded.len() {
			self.cancel_touches();
			return;
		}
		let time = self.start_time.elapsed().as_millis() as u32;
		for (slot, _) in stuck {
			self.end_forwarded(slot, time);
		}
		self.touch_frame();
	}

	/// Sends the client an up for a touch it still has down on this slot.
	fn end_forwarded(&mut self, slot: TouchSlot, time: u32) {
		let Some(i) =
			self.touches.forwarded.iter().position(|f| f.slot == slot)
		else {
			return;
		};
		self.touches.forwarded.swap_remove(i);
		let Some(touch) = self.seat.get_touch() else {
			return;
		};
		touch.up(
			self,
			&UpEvent {
				slot,
				serial: SERIAL_COUNTER.next_serial(),
				time,
			},
		);
	}

	fn touch_event(
		&mut self,
		kind: &str,
		slot: TouchSlot,
		pos: Option<Pos>,
		focused: bool,
		swallowed: bool,
	) {
		let data = json!({
			"slot": i32::from(slot),
			"x": pos.map(|p| p.x.round()),
			"y": pos.map(|p| p.y.round()),
			"focused": focused,
			"swallowed": swallowed,
		});
		if kind == "touch_motion" {
			self.debug.frequent(kind, data);
		} else {
			self.debug.event(kind, data);
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	use std::time::Duration;

	#[test]
	fn stuck() {
		let now = Instant::now();
		let at = |secs| now - Duration::from_secs(secs);
		let touches = Touches {
			swallowed: vec![],
			forwarded: vec![
				Forwarded {
					slot: Some(0).into(),
					pos: (10.0, 20.0).into(),
					moved: at(5),
				},
				Forwarded {
					slot: Some(1).into(),
					pos: (30.0, 40.0).into(),
					moved: at(31),
				},
			],
		};
		assert_eq!(touches.stuck(now), [(Some(1).into(), (30.0, 40.0).into())]);
		assert!(touches.stuck(at(2)).is_empty());
	}
}
