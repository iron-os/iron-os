//! On-screen keyboard: text-input-v3 for the apps, input-method-v2 and
//! virtual-keyboard-v1 for the shell that draws the keyboard (gliss).
//!
//! A text field of the focused app enables its text input, smithay
//! activates the input method and gliss shows its keyboard as a layer
//! surface. It types with commit_string and sends keys like backspace
//! and enter through a virtual keyboard. The device is a kiosk and every
//! client is trusted, so every client may be the input method.

use crate::state::State;

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::input_method::{
	InputMethodHandler, InputMethodManagerState, PopupSurface,
};
use smithay::wayland::text_input::TextInputManagerState;
use smithay::wayland::virtual_keyboard::VirtualKeyboardManagerState;
use smithay::{
	delegate_input_method_manager, delegate_text_input_manager,
	delegate_virtual_keyboard_manager,
};

pub fn init(dh: &smithay::reexports::wayland_server::DisplayHandle) {
	TextInputManagerState::new::<State>(dh);
	InputMethodManagerState::new::<State, _>(dh, |_client| true);
	VirtualKeyboardManagerState::new::<State, _>(dh, |_client| true);
}

impl InputMethodHandler for State {
	// gliss draws its keyboard as a layer surface, candidate popups
	// next to the cursor are not shown
	fn new_popup(&mut self, _surface: PopupSurface) {}

	fn dismiss_popup(&mut self, _surface: PopupSurface) {}

	fn popup_repositioned(&mut self, _surface: PopupSurface) {}

	fn parent_geometry(&self, parent: &WlSurface) -> Rectangle<i32, Logical> {
		self.window_for(parent)
			.and_then(|w| self.space.element_geometry(w))
			.unwrap_or_default()
	}
}

delegate_text_input_manager!(State);
delegate_input_method_manager!(State);
delegate_virtual_keyboard_manager!(State);
