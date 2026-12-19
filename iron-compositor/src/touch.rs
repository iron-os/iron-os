//! Touch input between the touchscreen and the client.
//!
//! eGalax controllers lose releases and report phantom touches, so:
//! - a touch on a dark display only wakes it, the client doesn't get it
//! - on a controller with phantom touches (PHANTOM_EDGES, the eGalax of
//!   the lvgd frames) a touch which goes down within EDGE px of a screen
//!   border is ignored (no down for the client, no wake up), the phantom
//!   touches always are at the very edge; once it moves further than
//!   EDGE_LEAVE px in it is a real touch (a swipe from the edge) and the
//!   client gets a down there, the phantoms jitter a few px, so leaving
//!   needs more than going down. Other touchscreens (the Surface's) keep
//!   their edges: a bar at the top edge gets taps on its upper rim
//! - a new down on a slot which is still down first ends the old touch
//! - all touches are cancelled when the display turns off or the
//!   touchscreen disappears
//! - a touch without any motion for 30s is stuck (a real finger always
//!   jitters), the client gets it cancelled (or an up if another finger is
//!   down) and the rest of it is ignored
//! - a client without wl_touch (e.g. gpui apps) gets the first finger as a
//!   pointer with the left button pressed, the seat keeps a pointer for it

use crate::state::State;
use crate::touch_stats::HELD_TOO_LONG;

use std::time::Instant;

use serde_json::json;
use smithay::backend::input::ButtonState;
use smithay::backend::input::TouchSlot;
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::input::pointer::{self, ButtonEvent};
use smithay::input::touch::{DownEvent, MotionEvent, UpEvent};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{Logical, Point, Rectangle, SERIAL_COUNTER};
use tracing::info;

type Pos = Point<f64, Logical>;

/// Marks a window whose client was checked for wl_touch.
struct TouchChecked;

/// USB vendors of touch controllers with phantom touches at the screen
/// edge: eGalax (0eef), the lvgd frames' P80H100.
const PHANTOM_EDGES: &[u32] = &[0x0eef];

/// If the edges of this touch device are filtered, by its USB id.
pub fn phantom_edges(usb_id: Option<(u32, u32)>) -> bool {
	usb_id.is_some_and(|(vendor, _)| PHANTOM_EDGES.contains(&vendor))
}

/// Distance in px from a screen border in which a touch going down is
/// ignored, on a controller with phantom touches.
const EDGE: f64 = 10.0;
/// Distance in px from every screen border an ignored edge touch has to
/// reach to become a real touch.
const EDGE_LEAVE: f64 = 40.0;
const BTN_LEFT: u32 = 0x110;

#[derive(Default)]
pub struct Touches {
	/// touch points that woke the display, these are not forwarded
	swallowed: Vec<TouchSlot>,
	/// touch points which went down at the screen edge and stayed there,
	/// these are not forwarded
	edge: Vec<TouchSlot>,
	/// touch points the client got a down for and no up yet
	forwarded: Vec<Forwarded>,
	/// the touch point a client without wl_touch gets as the pointer
	pointer: Option<TouchSlot>,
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

/// If the position is within EDGE px of a border of the output.
fn at_edge(pos: Pos, output: Rectangle<i32, Logical>) -> bool {
	edge_distance(pos, output) <= EDGE
}

/// Distance in px to the nearest border of the output.
fn edge_distance(pos: Pos, output: Rectangle<i32, Logical>) -> f64 {
	let left = pos.x - output.loc.x as f64;
	let top = pos.y - output.loc.y as f64;
	let right = (output.loc.x + output.size.w - 1) as f64 - pos.x;
	let bottom = (output.loc.y + output.size.h - 1) as f64 - pos.y;
	left.min(top).min(right).min(bottom)
}

impl State {
	/// A finger went down; `filter_edges` for a controller with phantom
	/// touches at the edge.
	pub fn touch_down(
		&mut self,
		slot: TouchSlot,
		pos: Option<Pos>,
		time: u32,
		filter_edges: bool,
	) {
		let output = self.output_size();
		let edge =
			filter_edges && pos.zip(output).is_some_and(|(p, o)| at_edge(p, o));
		self.touch_stats.down(
			slot.into(),
			pos,
			output.map(|g| g.size),
			!self.awake && !edge,
			edge,
		);

		// a new down means the controller lost the up of the last touch on
		// this slot, end that one first
		self.touches.swallowed.retain(|s| *s != slot);
		self.touches.edge.retain(|s| *s != slot);
		self.end_forwarded(slot, time);

		// the controller's phantom touches are at the very edge, neither
		// the client nor the display should see them
		if edge {
			self.touch_event("touch_down", slot, pos, false, true);
			self.touches.edge.push(slot);
			return;
		}

		self.touch_start(slot, pos, time);
	}

	/// A touch the client and the display should see.
	fn touch_start(&mut self, slot: TouchSlot, pos: Option<Pos>, time: u32) {
		// only a real touch hides the mouse cursor, not a phantom at the edge
		self.hide_cursor();

		// a touch on a dark display only wakes it up, the client should not
		// get a tap the user could not see
		if !self.awake {
			self.touch_event("touch_down", slot, pos, false, true);
			self.set_awake(true);
			self.touches.swallowed.push(slot);
			return;
		}

		let Some(pos) = pos else {
			return;
		};
		let under = self.surface_under(pos);
		if under
			.as_ref()
			.is_some_and(|(s, _)| !self.client_has_touch(s))
		{
			self.touch_event("touch_down", slot, Some(pos), true, false);
			self.pointer_touch_down(slot, pos, under, time);
			return;
		}

		let Some(touch) = self.seat.get_touch() else {
			return;
		};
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

		// an edge touch which moves further in is a real one from now on
		let edge = self.touches.edge.iter().position(|s| *s == slot);
		if let Some(i) = edge {
			let output = self.output_size();
			if output.is_none_or(|o| edge_distance(pos, o) <= EDGE_LEAVE) {
				return;
			}
			self.touches.edge.swap_remove(i);
			self.touch_stats.edge_left(slot.into(), pos, !self.awake);
			self.touch_start(slot, Some(pos), time);
			return;
		}

		if self.touches.pointer == Some(slot) {
			self.pointer_touch_motion(pos, time);
			return;
		}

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

		let ignored = self.touches.swallowed.contains(&slot)
			|| self.touches.edge.contains(&slot);
		if ignored {
			self.touch_event("touch_up", slot, None, false, true);
			self.touches.swallowed.retain(|s| *s != slot);
			self.touches.edge.retain(|s| *s != slot);
			return;
		}

		self.touch_event("touch_up", slot, None, false, false);
		if self.touches.pointer == Some(slot) {
			self.pointer_touch_up(time);
			return;
		}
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
		self.touches.edge.clear();
		self.cancel_touches();
	}

	/// Tells the client that all its touch points are gone.
	pub fn cancel_touches(&mut self) {
		if self.touches.pointer.is_some() {
			self.pointer_touch_up(self.start_time.elapsed().as_millis() as u32);
		}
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

	/// If the client of the surface bound wl_touch, gpui for example only
	/// binds wl_pointer.
	fn client_has_touch(&self, surface: &WlSurface) -> bool {
		let Some(client) = surface.client() else {
			return true;
		};
		let mut has_touch = false;
		let _ = self.display_handle.backend_handle().with_all_objects_for(
			client.id(),
			|id| {
				has_touch |= id.interface().name == "wl_touch";
			},
		);
		has_touch
	}

	/// Once a window shows its first buffer the client has bound its seat
	/// devices, without wl_touch it needs a pointer.
	pub fn check_touch_support(&mut self, surface: &WlSurface) {
		let Some(window) = self.window_for(surface) else {
			return;
		};
		if window.user_data().get::<TouchChecked>().is_some() {
			return;
		}
		let has_buffer =
			with_renderer_surface_state(surface, |s| s.buffer().is_some())
				.unwrap_or(false);
		if !has_buffer {
			return;
		}
		window.user_data().insert_if_missing(|| TouchChecked);
		self.pointer_for_touch(surface);
	}

	/// A client without wl_touch needs a pointer, touch only devices don't
	/// have one.
	fn pointer_for_touch(&mut self, surface: &WlSurface) {
		if self.touch_pointer || self.client_has_touch(surface) {
			return;
		}
		info!("client without touch support, touches become the pointer");
		self.touch_pointer = true;
		if self.seat.get_pointer().is_none() {
			self.seat.add_pointer();
		}
	}

	/// The first finger presses the left button at its position.
	fn pointer_touch_down(
		&mut self,
		slot: TouchSlot,
		pos: Pos,
		under: Option<(WlSurface, Pos)>,
		time: u32,
	) {
		if self.touches.pointer.is_some() {
			return;
		}
		if let Some((surface, _)) = &under {
			self.pointer_for_touch(surface);
		}
		// a pointer which was just created isn't bound by the client yet,
		// this touch is lost
		let Some(pointer) = self.seat.get_pointer() else {
			return;
		};
		self.touches.pointer = Some(slot);
		pointer.motion(
			self,
			under,
			&pointer::MotionEvent {
				location: pos,
				serial: SERIAL_COUNTER.next_serial(),
				time,
			},
		);
		self.pointer_button(ButtonState::Pressed, time);
	}

	fn pointer_touch_motion(&mut self, pos: Pos, time: u32) {
		let Some(pointer) = self.seat.get_pointer() else {
			return;
		};
		// the pressed button keeps the focus on the touched surface
		let under = self.surface_under(pos);
		pointer.motion(
			self,
			under,
			&pointer::MotionEvent {
				location: pos,
				serial: SERIAL_COUNTER.next_serial(),
				time,
			},
		);
		pointer.frame(self);
	}

	fn pointer_touch_up(&mut self, time: u32) {
		self.touches.pointer = None;
		self.pointer_button(ButtonState::Released, time);
	}

	fn pointer_button(&mut self, state: ButtonState, time: u32) {
		let Some(pointer) = self.seat.get_pointer() else {
			return;
		};
		pointer.button(
			self,
			&ButtonEvent {
				serial: SERIAL_COUNTER.next_serial(),
				time,
				button: BTN_LEFT,
				state,
			},
		);
		pointer.frame(self);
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
	fn phantom_edges_only_on_egalax() {
		// the lvgd frames' eGalax P80H100
		assert!(phantom_edges(Some((0x0eef, 0xc000))));
		// the Surface Go 2's ELAN touchscreen (i2c, 04f3:2a1c)
		assert!(!phantom_edges(Some((0x04f3, 0x2a1c))));
		assert!(!phantom_edges(None));
	}

	#[test]
	fn stuck() {
		let now = Instant::now();
		let at = |secs| now - Duration::from_secs(secs);
		let touches = Touches {
			swallowed: vec![],
			edge: vec![],
			pointer: None,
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

	#[test]
	fn edge() {
		let output = Rectangle::new((0, 0).into(), (1920, 1080).into());
		let edge = |x, y| at_edge((x, y).into(), output);
		// the phantom touches of the lvgd frames
		for (x, y) in [
			(0.0, 1078.0),
			(0.0, 1077.0),
			(1914.0, 1076.0),
			(1919.0, 1079.0),
			(1919.0, 1073.0),
		] {
			assert!(edge(x, y), "{x},{y}");
		}
		// corners
		assert!(edge(0.0, 0.0));
		assert!(edge(1919.0, 0.0));
		// borders
		assert!(edge(960.0, 10.0));
		assert!(edge(1909.0, 540.0));
		assert!(edge(960.0, 1069.0));
		// inside
		assert!(!edge(960.0, 540.0));
		assert!(!edge(10.5, 540.0));
		assert!(!edge(1908.0, 1068.0));

		// an output which is not at 0,0
		let output = Rectangle::new((1920, 0).into(), (1920, 1080).into());
		assert!(at_edge((1925.0, 540.0).into(), output));
		assert!(!at_edge((1940.0, 540.0).into(), output));

		// a phantom jittering a few px in stays in the zone for leaving
		let output = Rectangle::new((0, 0).into(), (1920, 1080).into());
		let leave = |x, y| edge_distance((x, y).into(), output) > EDGE_LEAVE;
		assert!(!leave(1904.0, 1066.0));
		assert!(!leave(39.0, 540.0));
		assert!(leave(960.0, 1000.0));
	}
}
