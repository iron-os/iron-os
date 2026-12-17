//! The weston_kiosk_shell protocol which the Iron OS service uses to turn the
//! display on and off, set the brightness and click.

use crate::backlight;
use crate::protocols::kiosk_shell::weston_kiosk_shell::{
	self, WestonKioskShell,
};
use crate::state::State;

use std::time::Duration;

use serde_json::json;
use smithay::backend::input::ButtonState;
use smithay::input::pointer::{ButtonEvent, MotionEvent};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::{
	Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::utils::{Logical, Point, Transform, SERIAL_COUNTER};
use tracing::{debug, info, warn};

const BTN_LEFT: u32 = 0x110;
/// time a client gets to bind the pointer if we had to create one
const POINTER_BIND_DELAY: Duration = Duration::from_millis(50);

pub struct KioskState {
	resources: Vec<WestonKioskShell>,
	click_pending: bool,
}

impl KioskState {
	pub fn new(dh: &DisplayHandle) -> Self {
		dh.create_global::<State, WestonKioskShell, ()>(3, ());

		Self {
			resources: vec![],
			click_pending: false,
		}
	}

	pub fn send_state_change(&mut self, awake: bool) {
		self.resources.retain(|r| r.is_alive());
		for resource in &self.resources {
			resource.state_change(awake as u32);
		}
	}
}

impl GlobalDispatch<WestonKioskShell, ()> for State {
	fn bind(
		state: &mut Self,
		_dh: &DisplayHandle,
		_client: &Client,
		resource: New<WestonKioskShell>,
		_data: &(),
		data_init: &mut DataInit<'_, Self>,
	) {
		info!("bind kiosk shell");
		let resource = data_init.init(resource, ());
		// after a compositor restart the service would not know the state
		resource.state_change(state.awake as u32);
		state.kiosk.resources.retain(|r| r.is_alive());
		state.kiosk.resources.push(resource);
	}
}

impl Dispatch<WestonKioskShell, ()> for State {
	fn request(
		state: &mut Self,
		_client: &Client,
		_resource: &WestonKioskShell,
		request: weston_kiosk_shell::Request,
		_data: &(),
		_dh: &DisplayHandle,
		_data_init: &mut DataInit<'_, Self>,
	) {
		match request {
			weston_kiosk_shell::Request::SetState { state: s } => {
				let awake = s != 0;
				state.debug.event("kiosk_set_state", json!({ "on": awake }));
				state.set_awake(awake);
			}
			weston_kiosk_shell::Request::SetBrightness { brightness } => {
				// same limits as weston, never fully dark
				let brightness = brightness.clamp(5, 255);
				state.debug.event(
					"kiosk_brightness",
					json!({ "brightness": brightness }),
				);
				info!("set brightness {brightness}");
				if let Err(e) = backlight::set(brightness) {
					warn!("could not set brightness {e}");
				}
			}
			weston_kiosk_shell::Request::MouseClick { x, y } => {
				state.debug.event("kiosk_click", json!({ "x": x, "y": y }));
				mouse_click(state, x, y);
			}
			weston_kiosk_shell::Request::Raise { pid } => {
				state.debug.event("kiosk_raise", json!({ "pid": pid }));
				raise(state, pid);
			}
			weston_kiosk_shell::Request::SetTransform { transform } => {
				state.debug.event(
					"kiosk_transform",
					json!({ "transform": transform }),
				);
				let transform = match transform {
					1 => Transform::_90,
					2 => Transform::_180,
					3 => Transform::_270,
					4 => Transform::Flipped,
					5 => Transform::Flipped90,
					6 => Transform::Flipped180,
					7 => Transform::Flipped270,
					_ => Transform::Normal,
				};
				state.set_transform(transform);
			}
		}
	}
}

fn mouse_click(state: &mut State, x: f64, y: f64) {
	if state.kiosk.click_pending {
		debug!("click dropped, the last one is still pending");
		return;
	}

	// weston wakes up on any input, so does a click
	state.set_awake(true);

	if state.seat.get_pointer().is_some() {
		execute_click(state, x, y);
		return;
	}

	// touch only devices have no pointer, create one for this click and give
	// the client some time to bind it
	state.seat.add_pointer();
	state.kiosk.click_pending = true;

	let res = state.loop_handle.insert_source(
		Timer::from_duration(POINTER_BIND_DELAY),
		move |_, _, state| {
			state.kiosk.click_pending = false;
			execute_click(state, x, y);
			if state.pointer_devices == 0 && !state.touch_pointer {
				state.seat.remove_pointer();
			}
			TimeoutAction::Drop
		},
	);
	if let Err(e) = res {
		warn!("could not schedule click {e}");
		state.kiosk.click_pending = false;
	}
}

fn execute_click(state: &mut State, x: f64, y: f64) {
	let (Some(pointer), Some(geo)) =
		(state.seat.get_pointer(), state.output_size())
	else {
		warn!("click: no pointer or output");
		return;
	};

	let pos: Point<f64, Logical> = (
		geo.loc.x as f64 + x.clamp(0.0, 1.0) * geo.size.w as f64,
		geo.loc.y as f64 + y.clamp(0.0, 1.0) * geo.size.h as f64,
	)
		.into();
	let time = state.start_time.elapsed().as_millis() as u32;

	let under = state.surface_under(pos);
	if under.is_none() {
		warn!("click: no surface at {pos:?}");
	}

	pointer.motion(
		state,
		under,
		&MotionEvent {
			location: pos,
			serial: SERIAL_COUNTER.next_serial(),
			time,
		},
	);
	for button_state in [ButtonState::Pressed, ButtonState::Released] {
		pointer.button(
			state,
			&ButtonEvent {
				button: BTN_LEFT,
				state: button_state,
				serial: SERIAL_COUNTER.next_serial(),
				time,
			},
		);
	}
	pointer.frame(state);
}

/// Puts the windows of the process on top, in their order.
fn raise(state: &mut State, pid: u32) {
	let dh = state.display_handle.clone();
	let windows: Vec<_> = state
		.space
		.elements()
		.filter(|w| {
			w.toplevel()
				.and_then(|t| t.wl_surface().client())
				.and_then(|c| c.get_credentials(&dh).ok())
				.is_some_and(|c| c.pid as u32 == pid)
		})
		.cloned()
		.collect();
	if windows.is_empty() {
		debug!("no window of pid {pid} to raise");
		return;
	}
	for window in &windows {
		state.space.raise_element(window, true);
	}
	state.focus_top();
	state.schedule_render();
}
