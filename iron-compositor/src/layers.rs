//! wlr-layer-shell: bars and overlays of a shell (e.g. the top bar of gliss).
//!
//! Layer surfaces sit on the one output, the top and overlay layers above
//! the windows, background and bottom below. Their exclusive zones shrink
//! the area the fullscreen windows get, so a bar is never covered.

use crate::state::State;

use smithay::delegate_layer_shell;
use smithay::desktop::{layer_map_for_output, LayerSurface, WindowSurfaceType};
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::wlr_layer::{
	Layer, LayerSurface as WlrLayerSurface, LayerSurfaceData,
	WlrLayerShellHandler, WlrLayerShellState,
};
use tracing::info;

impl WlrLayerShellHandler for State {
	fn shell_state(&mut self) -> &mut WlrLayerShellState {
		&mut self.layer_shell_state
	}

	fn new_layer_surface(
		&mut self,
		surface: WlrLayerSurface,
		wl_output: Option<WlOutput>,
		layer: Layer,
		namespace: String,
	) {
		info!("new layer surface {namespace} on {layer:?}");
		// there is only one output, the one asked for or not
		let _ = wl_output;
		let Some(output) = self.output.clone() else {
			// without an output the client never gets a configure, it
			// has to wait for one like for a window
			return;
		};
		let mut map = layer_map_for_output(&output);
		if let Err(e) = map.map_layer(&LayerSurface::new(surface, namespace)) {
			tracing::warn!("could not map the layer surface {e}");
		}
	}

	fn layer_destroyed(&mut self, surface: WlrLayerSurface) {
		let Some(output) = self.output.clone() else {
			return;
		};
		{
			let mut map = layer_map_for_output(&output);
			let layer = map
				.layers()
				.find(|l| l.layer_surface() == &surface)
				.cloned();
			if let Some(layer) = layer {
				map.unmap_layer(&layer);
			}
		}
		self.arrange();
	}
}

delegate_layer_shell!(State);

impl State {
	/// A commit of a layer surface: its first one gets the initial
	/// configure, every one can change its size or exclusive zone.
	pub fn layer_commit(&mut self, surface: &WlSurface) {
		let Some(output) = self.output.clone() else {
			return;
		};
		let initial_sent = {
			let map = layer_map_for_output(&output);
			if map
				.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)
				.is_none()
			{
				return;
			}
			with_states(surface, |states| {
				states
					.data_map
					.get::<LayerSurfaceData>()
					.map(|d| d.lock().unwrap().initial_configure_sent)
					.unwrap_or(true)
			})
		};

		self.arrange();
		if !initial_sent {
			let map = layer_map_for_output(&output);
			if let Some(layer) =
				map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)
			{
				layer.layer_surface().send_configure();
			}
		}
	}

	/// Lays out the layer surfaces and gives the windows the area left.
	pub fn arrange(&mut self) {
		if let Some(output) = &self.output {
			layer_map_for_output(output).arrange();
		}
		let area = self.work_area();
		let windows: Vec<_> = self.space.elements().cloned().collect();
		let mut resized = false;
		for window in windows {
			if let Some(area) = area {
				self.space.map_element(window.clone(), area.loc, false);
			}
			let size = || {
				window
					.toplevel()
					.and_then(|t| t.with_pending_state(|s| s.size))
			};
			let before = size();
			self.configure_fullscreen(&window);
			resized |= before.is_some() && before != size();
		}
		if resized {
			self.start_settle(crate::settle::RESIZE);
		}
		self.schedule_render();
	}

	/// The part of the output not covered by an exclusive zone, the
	/// windows fill it.
	pub fn work_area(&self) -> Option<Rectangle<i32, Logical>> {
		let output = self.output.as_ref()?;
		let geo = self.space.output_geometry(output)?;
		let mut zone = layer_map_for_output(output).non_exclusive_zone();
		zone.loc += geo.loc;
		Some(zone)
	}

	/// The surface of a layer at this position, only the layers given.
	pub fn layer_surface_under(
		&self,
		pos: Point<f64, Logical>,
		layers: &[Layer],
	) -> Option<(WlSurface, Point<f64, Logical>)> {
		let output = self.output.as_ref()?;
		let output_loc = self.space.output_geometry(output)?.loc.to_f64();
		let map = layer_map_for_output(output);
		let local = pos - output_loc;
		layers.iter().find_map(|layer| {
			let surface = map.layer_under(*layer, local)?;
			let geo = map.layer_geometry(surface)?;
			surface
				.surface_under(local - geo.loc.to_f64(), WindowSurfaceType::ALL)
				.map(|(s, p)| (s, (p + geo.loc).to_f64() + output_loc))
		})
	}

	/// Frame callbacks for the layer surfaces.
	pub fn send_layer_frames(&self, output: &Output) {
		let time = self.start_time.elapsed();
		for layer in layer_map_for_output(output).layers() {
			layer.send_frame(
				output,
				time,
				Some(std::time::Duration::ZERO),
				|_, _| Some(output.clone()),
			);
		}
	}
}
