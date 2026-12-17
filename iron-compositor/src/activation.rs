//! xdg-activation: a client brings one of its windows to the front, e.g.
//! gliss goes back home when its top bar is tapped while an app runs.
//!
//! The device is a kiosk and every client is trusted, so every token is
//! valid and the window is raised and focused.

use crate::state::State;

use smithay::delegate_xdg_activation;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::xdg_activation::{
	XdgActivationHandler, XdgActivationState, XdgActivationToken,
	XdgActivationTokenData,
};
use tracing::info;

impl XdgActivationHandler for State {
	fn activation_state(&mut self) -> &mut XdgActivationState {
		&mut self.activation_state
	}

	fn request_activation(
		&mut self,
		_token: XdgActivationToken,
		_token_data: XdgActivationTokenData,
		surface: WlSurface,
	) {
		let Some(window) = self.window_for(&surface).cloned() else {
			return;
		};
		info!("window activated");
		self.debug.event(
			"window_activated",
			serde_json::json!({ "surface": surface_id(&surface) }),
		);
		self.space.raise_element(&window, true);
		self.focus_top();
		self.schedule_render();
	}
}

fn surface_id(surface: &WlSurface) -> u32 {
	use smithay::reexports::wayland_server::Resource;
	surface.id().protocol_id()
}

delegate_xdg_activation!(State);
