//! A shell like gliss: a top bar as layer surface with an exclusive zone,
//! windows below it and xdg-activation to bring a window back to the front.
//!
//! Needs a render node and the test-input feature:
//! `cargo test --features test-input`

#![cfg(feature = "test-input")]

use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread::sleep;
use std::time::{Duration, Instant};

use wayland_client::protocol::{
	wl_buffer, wl_compositor, wl_pointer, wl_registry, wl_seat, wl_shm,
	wl_shm_pool, wl_surface,
};
use wayland_client::{
	delegate_noop, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
};
use wayland_protocols::xdg::activation::v1::client::{
	xdg_activation_token_v1, xdg_activation_v1,
};
use wayland_protocols::xdg::shell::client::{
	xdg_surface, xdg_toplevel, xdg_wm_base,
};
use wayland_protocols_wlr::layer_shell::v1::client::{
	zwlr_layer_shell_v1, zwlr_layer_surface_v1,
};

const W: i32 = 640;
const H: i32 = 480;
const BAR: i32 = 44;

#[derive(Default)]
struct Client {
	compositor: Option<wl_compositor::WlCompositor>,
	shm: Option<wl_shm::WlShm>,
	wm_base: Option<xdg_wm_base::XdgWmBase>,
	layer_shell: Option<zwlr_layer_shell_v1::ZwlrLayerShellV1>,
	activation: Option<xdg_activation_v1::XdgActivationV1>,
	seat: Option<wl_seat::WlSeat>,
	pointer: Option<wl_pointer::WlPointer>,
	/// names of the surfaces by protocol id
	names: Vec<(u32, &'static str)>,
	/// configures not acked yet: (name, serial, width, height)
	configures: Vec<(&'static str, u32, i32, i32)>,
	token: Option<String>,
	events: Vec<String>,
}

impl Client {
	fn name(&self, surface: &wl_surface::WlSurface) -> &'static str {
		let id = surface.id().protocol_id();
		self.names
			.iter()
			.find(|(i, _)| *i == id)
			.map(|(_, n)| *n)
			.unwrap_or("?")
	}
}

impl Dispatch<wl_registry::WlRegistry, ()> for Client {
	fn event(
		c: &mut Self,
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
				c.compositor = Some(registry.bind(name, 4, qh, ()))
			}
			"wl_shm" => c.shm = Some(registry.bind(name, 1, qh, ())),
			"xdg_wm_base" => c.wm_base = Some(registry.bind(name, 1, qh, ())),
			"zwlr_layer_shell_v1" => {
				c.layer_shell = Some(registry.bind(name, 4, qh, ()))
			}
			"xdg_activation_v1" => {
				c.activation = Some(registry.bind(name, 1, qh, ()))
			}
			"wl_seat" => c.seat = Some(registry.bind(name, 5, qh, ())),
			_ => {}
		}
	}
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Client {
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

impl Dispatch<xdg_surface::XdgSurface, &'static str> for Client {
	fn event(
		c: &mut Self,
		surface: &xdg_surface::XdgSurface,
		event: xdg_surface::Event,
		name: &&'static str,
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
		if let xdg_surface::Event::Configure { serial } = event {
			surface.ack_configure(serial);
			c.configures.push((name, serial, -1, -1));
		}
	}
}

impl Dispatch<xdg_toplevel::XdgToplevel, &'static str> for Client {
	fn event(
		c: &mut Self,
		_: &xdg_toplevel::XdgToplevel,
		event: xdg_toplevel::Event,
		name: &&'static str,
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
		if let xdg_toplevel::Event::Configure { width, height, .. } = event {
			c.events.push(format!("configure {name} {width}x{height}"));
		}
	}
}

impl Dispatch<zwlr_layer_shell_v1::ZwlrLayerShellV1, ()> for Client {
	fn event(
		_: &mut Self,
		_: &zwlr_layer_shell_v1::ZwlrLayerShellV1,
		_: zwlr_layer_shell_v1::Event,
		_: &(),
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
	}
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, &'static str>
	for Client
{
	fn event(
		c: &mut Self,
		surface: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
		event: zwlr_layer_surface_v1::Event,
		name: &&'static str,
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
		if let zwlr_layer_surface_v1::Event::Configure {
			serial,
			width,
			height,
		} = event
		{
			surface.ack_configure(serial);
			c.configures
				.push((name, serial, width as i32, height as i32));
			c.events.push(format!("configure {name} {width}x{height}"));
		}
	}
}

impl Dispatch<xdg_activation_token_v1::XdgActivationTokenV1, ()> for Client {
	fn event(
		c: &mut Self,
		_: &xdg_activation_token_v1::XdgActivationTokenV1,
		event: xdg_activation_token_v1::Event,
		_: &(),
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
		if let xdg_activation_token_v1::Event::Done { token } = event {
			c.token = Some(token);
		}
	}
}

impl Dispatch<wl_seat::WlSeat, ()> for Client {
	fn event(
		c: &mut Self,
		seat: &wl_seat::WlSeat,
		event: wl_seat::Event,
		_: &(),
		_: &Connection,
		qh: &QueueHandle<Self>,
	) {
		// like gpui: a pointer, no touch
		if let wl_seat::Event::Capabilities {
			capabilities: WEnum::Value(caps),
		} = event
		{
			if caps.contains(wl_seat::Capability::Pointer)
				&& c.pointer.is_none()
			{
				c.pointer = Some(seat.get_pointer(qh, ()));
			}
		}
	}
}

impl Dispatch<wl_pointer::WlPointer, ()> for Client {
	fn event(
		c: &mut Self,
		_: &wl_pointer::WlPointer,
		event: wl_pointer::Event,
		_: &(),
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
		let e = match event {
			wl_pointer::Event::Enter {
				surface, surface_y, ..
			} => format!("enter {} y={}", c.name(&surface), surface_y.round()),
			wl_pointer::Event::Button {
				state: WEnum::Value(wl_pointer::ButtonState::Pressed),
				..
			} => "press".into(),
			_ => return,
		};
		c.events.push(e);
	}
}

delegate_noop!(Client: ignore wl_compositor::WlCompositor);
delegate_noop!(Client: ignore wl_shm::WlShm);
delegate_noop!(Client: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Client: ignore wl_buffer::WlBuffer);
delegate_noop!(Client: ignore wl_surface::WlSurface);
delegate_noop!(Client: ignore xdg_activation_v1::XdgActivationV1);

struct Compositor {
	child: Child,
	dir: PathBuf,
}

impl Drop for Compositor {
	fn drop(&mut self) {
		let _ = self.child.kill();
		let _ = self.child.wait();
		let _ = std::fs::remove_dir_all(&self.dir);
	}
}

fn start() -> Compositor {
	let dir = std::env::temp_dir()
		.join(format!("iron-compositor-shell-{}", std::process::id()));
	std::fs::create_dir_all(&dir).unwrap();
	let child = Command::new(env!("CARGO_BIN_EXE_iron-compositor"))
		.args(["--headless", "--headless-size", &format!("{W}x{H}")])
		.args(["-S", "wayland-test"])
		.env("XDG_RUNTIME_DIR", &dir)
		.spawn()
		.unwrap();
	let comp = Compositor { child, dir };

	let start = Instant::now();
	while !comp.dir.join("wayland-test-debug.sock").exists() {
		assert!(start.elapsed() < Duration::from_secs(10), "no socket");
		sleep(Duration::from_millis(20));
	}
	comp
}

fn debug(dir: &Path, cmd: &str) -> String {
	let mut s =
		UnixStream::connect(dir.join("wayland-test-debug.sock")).unwrap();
	writeln!(s, "{cmd}").unwrap();
	let mut line = String::new();
	BufReader::new(s).read_line(&mut line).unwrap();
	line
}

/// A white buffer of this size.
fn buffer(
	c: &Client,
	dir: &Path,
	name: &str,
	w: i32,
	h: i32,
	qh: &QueueHandle<Client>,
) -> wl_buffer::WlBuffer {
	let file = OpenOptions::new()
		.read(true)
		.write(true)
		.create(true)
		.truncate(true)
		.open(dir.join(format!("buffer-{name}")))
		.unwrap();
	file.set_len((w * h * 4) as u64).unwrap();
	let pool =
		c.shm
			.as_ref()
			.unwrap()
			.create_pool(file.as_fd(), w * h * 4, qh, ());
	pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Xrgb8888, qh, ())
}

fn wait_configure(
	c: &mut Client,
	queue: &mut EventQueue<Client>,
	name: &str,
) -> (i32, i32) {
	loop {
		if let Some(i) = c.configures.iter().position(|(n, ..)| *n == name) {
			let (_, _, w, h) = c.configures.remove(i);
			return (w, h);
		}
		queue.blocking_dispatch(c).unwrap();
	}
}

fn window(
	c: &mut Client,
	queue: &mut EventQueue<Client>,
	dir: &Path,
	name: &'static str,
) -> wl_surface::WlSurface {
	let qh = queue.handle();
	let surface = c.compositor.as_ref().unwrap().create_surface(&qh, ());
	c.names.push((surface.id().protocol_id(), name));
	let xdg = c
		.wm_base
		.as_ref()
		.unwrap()
		.get_xdg_surface(&surface, &qh, name);
	let toplevel = xdg.get_toplevel(&qh, name);
	toplevel.set_app_id(name.into());
	surface.commit();
	wait_configure(c, queue, name);
	let buf = buffer(c, dir, name, W, H - BAR, &qh);
	surface.attach(Some(&buf), 0, 0);
	surface.damage_buffer(0, 0, W, H - BAR);
	surface.commit();
	queue.roundtrip(c).unwrap();
	queue.roundtrip(c).unwrap();
	surface
}

fn tap(
	dir: &Path,
	c: &mut Client,
	queue: &mut EventQueue<Client>,
	slot: u32,
	y: f64,
) -> Vec<String> {
	for cmd in [
		format!("inject down {slot} 0.5 {y}"),
		"inject frame".into(),
		format!("inject up {slot}"),
		"inject frame".into(),
	] {
		let reply = debug(dir, &cmd);
		assert!(!reply.contains("\"inject\":false"), "{cmd}: {reply}");
	}
	queue.roundtrip(c).unwrap();
	std::mem::take(&mut c.events)
		.into_iter()
		.filter(|e| !e.starts_with("configure"))
		.collect()
}

#[test]
fn bar_windows_and_activation() {
	if !Path::new("/dev/dri/renderD128").exists() {
		eprintln!("no render node, skipping");
		return;
	}
	let comp = start();
	let dir = comp.dir.clone();

	let stream = UnixStream::connect(dir.join("wayland-test")).unwrap();
	let conn = Connection::from_socket(stream).unwrap();
	let mut queue = conn.new_event_queue();
	let qh = queue.handle();
	conn.display().get_registry(&qh, ());
	let mut c = Client::default();
	queue.roundtrip(&mut c).unwrap();
	assert!(c.layer_shell.is_some(), "no layer shell");
	assert!(c.activation.is_some(), "no xdg activation");

	// the bar: top, full width, BAR high, reserves its height
	let bar = c.compositor.as_ref().unwrap().create_surface(&qh, ());
	c.names.push((bar.id().protocol_id(), "bar"));
	let layer = c.layer_shell.as_ref().unwrap().get_layer_surface(
		&bar,
		None,
		zwlr_layer_shell_v1::Layer::Top,
		"bar".into(),
		&qh,
		"bar",
	);
	layer.set_anchor(
		zwlr_layer_surface_v1::Anchor::Top
			| zwlr_layer_surface_v1::Anchor::Left
			| zwlr_layer_surface_v1::Anchor::Right,
	);
	layer.set_size(0, BAR as u32);
	layer.set_exclusive_zone(BAR);
	bar.commit();
	let (w, h) = wait_configure(&mut c, &mut queue, "bar");
	assert_eq!((w, h), (W, BAR), "bar size");
	let buf = buffer(&c, &dir, "bar", W, BAR, &qh);
	bar.attach(Some(&buf), 0, 0);
	bar.damage_buffer(0, 0, W, BAR);
	bar.commit();
	queue.roundtrip(&mut c).unwrap();

	// a window only gets what the bar leaves
	let home = window(&mut c, &mut queue, &dir, "home");
	assert!(
		c.events
			.contains(&format!("configure home {W}x{}", H - BAR)),
		"{:?}",
		c.events
	);
	c.events.clear();

	// the gpui like client got a pointer for the touches
	queue.roundtrip(&mut c).unwrap();
	assert!(c.pointer.is_some(), "no pointer");

	// a tap on the bar goes to the bar, below it to the window
	// the pointer is in the bar already: the windows changed under it
	// (refresh_pointer_focus), so the tap only presses
	let ev = tap(&dir, &mut c, &mut queue, 0, 0.05);
	assert_eq!(ev, ["press"]);
	let ev = tap(&dir, &mut c, &mut queue, 1, 0.5);
	assert_eq!(ev, ["enter home y=196", "press"]);

	// an app on top of home: the pointer, still where the last tap was,
	// enters it as soon as it shows
	window(&mut c, &mut queue, &dir, "app");
	queue.roundtrip(&mut c).unwrap();
	assert!(
		c.events.contains(&"enter app y=196".to_string()),
		"{:?}",
		c.events
	);
	c.events.clear();
	let ev = tap(&dir, &mut c, &mut queue, 2, 0.5);
	assert_eq!(ev, ["press"]);

	// the bar is still on top of the app
	let ev = tap(&dir, &mut c, &mut queue, 3, 0.05);
	assert_eq!(ev, ["enter bar y=24", "press"]);

	// activation brings home back to the front
	let token = c.activation.as_ref().unwrap().get_activation_token(&qh, ());
	token.set_surface(&bar);
	token.commit();
	while c.token.is_none() {
		queue.blocking_dispatch(&mut c).unwrap();
	}
	c.activation
		.as_ref()
		.unwrap()
		.activate(c.token.take().unwrap(), &home);
	queue.roundtrip(&mut c).unwrap();
	let ev = tap(&dir, &mut c, &mut queue, 4, 0.5);
	// the pointer entered home when it came to the front, or at the tap
	assert_eq!(ev.last().map(String::as_str), Some("press"), "{ev:?}");
	assert!(
		c.events.iter().chain(&ev).any(|e| e == "enter home y=196"),
		"{:?} {ev:?}",
		c.events
	);
}
