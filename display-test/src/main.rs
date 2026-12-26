//! Shows what works on a new touch display: picture, touch and brightness.

mod canvas;
mod info;
mod service;
mod ui;

use service::Service;
use ui::Ui;

use std::os::fd::AsFd;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use memmap2::MmapMut;
use rustix::fs::{ftruncate, memfd_create, MemfdFlags};
use wayland_client::protocol::{
	wl_buffer, wl_callback, wl_compositor, wl_pointer, wl_registry, wl_seat,
	wl_shm, wl_shm_pool, wl_surface, wl_touch,
};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::xdg::shell::client::{
	xdg_surface, xdg_toplevel, xdg_wm_base,
};

/// the finger id of the mouse
const MOUSE: i32 = -1;

struct Buffer {
	wl: wl_buffer::WlBuffer,
	map: MmapMut,
	busy: bool,
}

struct App {
	compositor: Option<wl_compositor::WlCompositor>,
	shm: Option<wl_shm::WlShm>,
	wm_base: Option<xdg_wm_base::XdgWmBase>,
	surface: Option<wl_surface::WlSurface>,
	touch: Option<wl_touch::WlTouch>,
	pointer: Option<wl_pointer::WlPointer>,
	pointer_pos: (f64, f64),
	buffers: Vec<Buffer>,
	/// size of the last configure
	size: (usize, usize),
	/// a frame callback arrived but there was no free buffer
	draw_pending: bool,
	ui: Ui,
}

fn main() -> ExitCode {
	// the compositor starts at the same time
	loop {
		match run() {
			Ok(()) => return ExitCode::SUCCESS,
			Err(e) => eprintln!("{e}, retrying"),
		}
		thread::sleep(Duration::from_secs(1));
	}
}

fn run() -> Result<(), String> {
	let conn =
		Connection::connect_to_env().map_err(|e| format!("wayland {e}"))?;
	let mut queue = conn.new_event_queue::<App>();
	let qh = queue.handle();
	conn.display().get_registry(&qh, ());

	let mut app = App {
		compositor: None,
		shm: None,
		wm_base: None,
		surface: None,
		touch: None,
		pointer: None,
		pointer_pos: (0., 0.),
		buffers: vec![],
		size: (0, 0),
		draw_pending: false,
		ui: Ui::new(Service::start()),
	};
	queue
		.roundtrip(&mut app)
		.map_err(|e| format!("registry {e}"))?;

	let compositor = app.compositor.as_ref().ok_or("no wl_compositor")?;
	let wm_base = app.wm_base.as_ref().ok_or("no xdg_wm_base")?;
	app.shm.as_ref().ok_or("no wl_shm")?;

	let surface = compositor.create_surface(&qh, ());
	let xdg = wm_base.get_xdg_surface(&surface, &qh, ());
	let toplevel = xdg.get_toplevel(&qh, ());
	toplevel.set_title("display-test".into());
	toplevel.set_fullscreen(None);
	surface.commit();
	app.surface = Some(surface);

	loop {
		queue
			.blocking_dispatch(&mut app)
			.map_err(|e| format!("wayland connection {e}"))?;
	}
}

impl App {
	/// Creates the buffers after the size changed and draws the first frame.
	fn resize(&mut self, qh: &QueueHandle<Self>) -> Result<(), String> {
		let (w, h) = self.size;
		if (w, h) == self.ui.size() {
			return Ok(());
		}
		println!("size {w}x{h}");

		for buffer in self.buffers.drain(..) {
			buffer.wl.destroy();
		}
		let Some(shm) = &self.shm else {
			return Ok(());
		};
		let len = w * h * 4;
		for _ in 0..2 {
			let fd = memfd_create("display-test", MemfdFlags::CLOEXEC)
				.map_err(|e| format!("memfd {e}"))?;
			ftruncate(&fd, len as u64).map_err(|e| format!("memfd {e}"))?;
			// safe since only we and the compositor, which only reads, have it
			let map = unsafe { MmapMut::map_mut(&fd) }
				.map_err(|e| format!("mmap {e}"))?;
			let pool = shm.create_pool(fd.as_fd(), len as i32, qh, ());
			let wl = pool.create_buffer(
				0,
				w as i32,
				h as i32,
				w as i32 * 4,
				wl_shm::Format::Xrgb8888,
				qh,
				(),
			);
			pool.destroy();
			self.buffers.push(Buffer {
				wl,
				map,
				busy: false,
			});
		}
		self.ui.resize(w, h);
		self.draw(qh);
		Ok(())
	}

	fn draw(&mut self, qh: &QueueHandle<Self>) {
		let Some(surface) = &self.surface else {
			return;
		};
		let Some(buffer) = self.buffers.iter_mut().find(|b| !b.busy) else {
			self.draw_pending = true;
			return;
		};
		self.draw_pending = false;

		self.ui.draw(&mut buffer.map);
		buffer.busy = true;
		surface.frame(qh, ());
		surface.attach(Some(&buffer.wl), 0, 0);
		surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
		surface.commit();
	}
}

impl Dispatch<wl_registry::WlRegistry, ()> for App {
	fn event(
		app: &mut Self,
		registry: &wl_registry::WlRegistry,
		event: wl_registry::Event,
		_: &(),
		_: &Connection,
		qh: &QueueHandle<Self>,
	) {
		let wl_registry::Event::Global {
			name, interface, ..
		} = event
		else {
			return;
		};
		match interface.as_str() {
			"wl_compositor" => {
				app.compositor = Some(registry.bind(name, 4, qh, ()));
			}
			"wl_shm" => app.shm = Some(registry.bind(name, 1, qh, ())),
			"xdg_wm_base" => {
				app.wm_base = Some(registry.bind(name, 1, qh, ()));
			}
			"wl_seat" => {
				let _: wl_seat::WlSeat = registry.bind(name, 5, qh, ());
			}
			_ => {}
		}
	}
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for App {
	fn event(
		_: &mut Self,
		base: &xdg_wm_base::XdgWmBase,
		event: xdg_wm_base::Event,
		_: &(),
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
		if let xdg_wm_base::Event::Ping { serial } = event {
			base.pong(serial);
		}
	}
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for App {
	fn event(
		app: &mut Self,
		_: &xdg_toplevel::XdgToplevel,
		event: xdg_toplevel::Event,
		_: &(),
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
		if let xdg_toplevel::Event::Configure { width, height, .. } = event {
			app.size = match (width, height) {
				(1.., 1..) => (width as usize, height as usize),
				_ => (800, 480),
			};
		}
	}
}

impl Dispatch<xdg_surface::XdgSurface, ()> for App {
	fn event(
		app: &mut Self,
		xdg: &xdg_surface::XdgSurface,
		event: xdg_surface::Event,
		_: &(),
		_: &Connection,
		qh: &QueueHandle<Self>,
	) {
		if let xdg_surface::Event::Configure { serial } = event {
			xdg.ack_configure(serial);
			if let Err(e) = app.resize(qh) {
				eprintln!("could not create the buffers: {e}");
			}
		}
	}
}

impl Dispatch<wl_callback::WlCallback, ()> for App {
	fn event(
		app: &mut Self,
		_: &wl_callback::WlCallback,
		event: wl_callback::Event,
		_: &(),
		_: &Connection,
		qh: &QueueHandle<Self>,
	) {
		if let wl_callback::Event::Done { .. } = event {
			app.draw(qh);
		}
	}
}

impl Dispatch<wl_buffer::WlBuffer, ()> for App {
	fn event(
		app: &mut Self,
		wl: &wl_buffer::WlBuffer,
		event: wl_buffer::Event,
		_: &(),
		_: &Connection,
		qh: &QueueHandle<Self>,
	) {
		if let wl_buffer::Event::Release = event {
			if let Some(b) = app.buffers.iter_mut().find(|b| b.wl == *wl) {
				b.busy = false;
			}
			if app.draw_pending {
				app.draw(qh);
			}
		}
	}
}

impl Dispatch<wl_seat::WlSeat, ()> for App {
	fn event(
		app: &mut Self,
		seat: &wl_seat::WlSeat,
		event: wl_seat::Event,
		_: &(),
		_: &Connection,
		qh: &QueueHandle<Self>,
	) {
		let wl_seat::Event::Capabilities {
			capabilities: WEnum::Value(caps),
		} = event
		else {
			return;
		};
		let touch = caps.contains(wl_seat::Capability::Touch);
		if touch && app.touch.is_none() {
			app.touch = Some(seat.get_touch(qh, ()));
		}
		let pointer = caps.contains(wl_seat::Capability::Pointer);
		if !pointer {
			app.pointer = None;
		} else if app.pointer.is_none() {
			app.pointer = Some(seat.get_pointer(qh, ()));
		}
		println!("touch {touch}, mouse {pointer}");
	}
}

impl Dispatch<wl_touch::WlTouch, ()> for App {
	fn event(
		app: &mut Self,
		_: &wl_touch::WlTouch,
		event: wl_touch::Event,
		_: &(),
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
		match event {
			wl_touch::Event::Down { id, x, y, .. } => app.ui.down(id, x, y),
			wl_touch::Event::Motion { id, x, y, .. } => app.ui.motion(id, x, y),
			wl_touch::Event::Up { id, .. } => app.ui.up(id),
			wl_touch::Event::Cancel => app.ui.cancel(),
			_ => {}
		}
	}
}

impl Dispatch<wl_pointer::WlPointer, ()> for App {
	fn event(
		app: &mut Self,
		_: &wl_pointer::WlPointer,
		event: wl_pointer::Event,
		_: &(),
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
		match event {
			wl_pointer::Event::Enter {
				surface_x: x,
				surface_y: y,
				..
			}
			| wl_pointer::Event::Motion {
				surface_x: x,
				surface_y: y,
				..
			} => {
				app.pointer_pos = (x, y);
				app.ui.motion(MOUSE, x, y);
			}
			wl_pointer::Event::Button {
				state: WEnum::Value(state),
				..
			} => {
				let (x, y) = app.pointer_pos;
				match state {
					wl_pointer::ButtonState::Pressed => {
						app.ui.down(MOUSE, x, y);
					}
					_ => app.ui.up(MOUSE),
				}
			}
			wl_pointer::Event::Leave { .. } => app.ui.up(MOUSE),
			_ => {}
		}
	}
}

delegate_noop!(App: ignore wl_compositor::WlCompositor);
delegate_noop!(App: ignore wl_shm::WlShm);
delegate_noop!(App: ignore wl_shm_pool::WlShmPool);
delegate_noop!(App: ignore wl_surface::WlSurface);
