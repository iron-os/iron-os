//! Holds the last frame while the windows and bars draw themselves at a
//! new size (the screen turned, a bar came or went) and after the last
//! window closed, until the next one shows (gliss' launcher after an app
//! ended).
//!
//! Without it the next frames showed their old buffers in the new layout
//! and the white clear color where they didn't reach: a flash on every
//! rotation of the Surface and after every app. A client which never draws
//! at the size it was given (or takes too long) only holds the frame for
//! the time given.

use crate::state::State;

use std::time::{Duration, Instant};

use serde_json::json;
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::desktop::layer_map_for_output;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Size};
use tracing::{info, warn};

/// how long a new size may take
pub const RESIZE: Duration = Duration::from_millis(700);
/// how long the next window may take after the last one closed, gliss
/// looks for ended apps once a second
pub const EMPTY: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub struct Settle {
	/// since when and for how long at most
	hold: Option<(Instant, Duration)>,
}

/// The size of the surface's current buffer, None before it has one.
fn buffer_size(surface: &WlSurface) -> Option<Size<i32, Logical>> {
	with_renderer_surface_state(surface, |s| s.surface_size()).flatten()
}

impl State {
	/// The windows or bars got a new size or a window closed: the frame on
	/// screen stays until they drew at it and a window shows, at most for
	/// `max`.
	pub fn start_settle(&mut self, max: Duration) {
		let now = Instant::now();
		if let Some((since, held)) = self.settle.hold {
			if since + held >= now + max {
				return;
			}
		}
		self.settle.hold = Some((now, max));
		let res = self.loop_handle.insert_source(
			Timer::from_duration(max),
			|_, _, state| {
				state.schedule_render();
				TimeoutAction::Drop
			},
		);
		if let Err(e) = res {
			warn!("could not insert the settle timer {e}");
			self.settle.hold = None;
		}
	}

	/// If the next frame should not be drawn, ends the hold once every
	/// window and bar fits or the time is up.
	pub fn holding(&mut self) -> bool {
		let Some((since, max)) = self.settle.hold else {
			return false;
		};
		let fits = self.sizes_fit();
		if !fits && since.elapsed() < max {
			return true;
		}
		self.settle.hold = None;
		let ms = since.elapsed().as_millis() as u64;
		if !fits {
			info!("drawing without waiting for every surface ({ms} ms)");
		}
		self.debug
			.event("settled", json!({ "ms": ms, "timed_out": !fits }));
		false
	}

	/// If a window shows and every window and layer surface with a buffer
	/// has the size it was given.
	fn sizes_fit(&self) -> bool {
		let shown = self.space.elements().any(|window| {
			window
				.toplevel()
				.is_some_and(|t| buffer_size(t.wl_surface()).is_some())
		});
		let windows = shown
			&& self.space.elements().all(|window| {
				let Some(toplevel) = window.toplevel() else {
					return true;
				};
				let want = toplevel.with_pending_state(|s| s.size);
				match (want, buffer_size(toplevel.wl_surface())) {
					(Some(want), Some(have)) => want == have,
					_ => true,
				}
			});
		let Some(output) = &self.output else {
			return windows;
		};
		let map = layer_map_for_output(output);
		windows
			&& map.layers().all(|layer| {
				match (
					map.layer_geometry(layer),
					buffer_size(layer.wl_surface()),
				) {
					(Some(geo), Some(have)) => geo.size == have,
					_ => true,
				}
			})
	}
}
