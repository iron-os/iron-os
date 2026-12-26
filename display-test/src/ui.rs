use crate::canvas::{Canvas, Rect, LARGE, SMALL};
use crate::info;
use crate::service::Service;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

const BACKGROUND: u32 = 0x101820;
const WHITE: u32 = 0xffffff;
const GREY: u32 = 0x9aa5b1;
const BUTTON: u32 = 0x2b3a4a;
const BUTTON_DOWN: u32 = 0x3f7fbf;
const FINGERS: [u32; 5] = [0xffb000, 0x40d0ff, 0xff60a0, 0x80ff60, 0xc090ff];

/// Buttons keep away from the border, the compositor ignores touches there.
const MARGIN: usize = 20;
const BUTTON_HEIGHT: usize = 64;
const CORNER: usize = 14;
const SQUARE: usize = 16;

/// dark enough to see the difference, but never black
const MIN_BRIGHTNESS: u8 = 15;
const BRIGHTNESS_STEP: u8 = 48;
const OFF_TIME: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Action {
	Darker,
	Brighter,
	Off,
	Clear,
}

const BUTTONS: [(Action, &str); 4] = [
	(Action::Darker, "Darker"),
	(Action::Brighter, "Brighter"),
	(Action::Off, "Off 3s"),
	(Action::Clear, "Clear"),
];

struct Finger {
	x: f64,
	y: f64,
	button: Option<Action>,
}

pub struct Ui {
	service: Service,
	/// everything which stays: borders, colours and the trails
	base: Canvas,
	frame: Canvas,
	buttons: Vec<(Action, &'static str, Rect)>,
	fingers: BTreeMap<i32, Finger>,
	touches: usize,
	max_fingers: usize,
	brightness: u8,
	square_y: usize,
	started: Instant,
	device: Vec<String>,
	status: Vec<String>,
	/// frames since and when the fps got counted
	frames: usize,
	counted: Instant,
	fps: usize,
}

impl Ui {
	pub fn new(service: Service) -> Self {
		let brightness = 255;
		service.brightness(brightness);
		Self {
			service,
			base: Canvas::new(0, 0),
			frame: Canvas::new(0, 0),
			buttons: vec![],
			fingers: BTreeMap::new(),
			touches: 0,
			max_fingers: 0,
			brightness,
			square_y: 0,
			started: Instant::now(),
			device: vec![],
			status: vec![],
			frames: 0,
			counted: Instant::now(),
			fps: 0,
		}
	}

	pub fn size(&self) -> (usize, usize) {
		(self.base.w, self.base.h)
	}

	pub fn resize(&mut self, w: usize, h: usize) {
		self.base = Canvas::new(w, h);
		self.frame = Canvas::new(w, h);

		// two rows on a narrow display
		let columns = if w < 600 { 2 } else { 4 };
		let rows = BUTTONS.len() / columns;
		let bw = (w - MARGIN * (columns + 1)) / columns;
		let top = h - rows * (BUTTON_HEIGHT + MARGIN);
		self.buttons = BUTTONS
			.iter()
			.enumerate()
			.map(|(i, (action, name))| {
				let x = MARGIN + i % columns * (bw + MARGIN);
				let y = top + i / columns * (BUTTON_HEIGHT + MARGIN);
				(*action, *name, Rect::new(x, y, bw, BUTTON_HEIGHT))
			})
			.collect();

		// a ramp of every colour above the buttons
		self.square_y = top - MARGIN - 5 * SQUARE;
		self.draw_base();
		self.refresh_info();
	}

	fn draw_base(&mut self) {
		let (w, h) = self.size();
		let base = &mut self.base;
		base.fill(Rect::new(0, 0, w, h), BACKGROUND);

		let ramp = w - 2 * MARGIN;
		for (i, color) in [0xff0000, 0x00ff00, 0x0000ff, 0xffffff]
			.into_iter()
			.enumerate()
		{
			for x in 0..ramp {
				let level = (x * 255 / ramp) as u32;
				let color = (level << 16 | level << 8 | level) & color;
				let y = self.square_y + (i + 1) * SQUARE;
				base.fill(Rect::new(MARGIN + x, y, 1, SQUARE), color);
			}
		}

		base.border(Rect::new(0, 0, w, h), 1, WHITE);
		for (x, y, color) in [
			(1, 1, 0xff0000),
			(w - CORNER - 1, 1, 0x00ff00),
			(1, h - CORNER - 1, 0x0000ff),
			(w - CORNER - 1, h - CORNER - 1, 0xffff00),
		] {
			base.fill(Rect::new(x, y, CORNER, CORNER), color);
		}
	}

	fn refresh_info(&mut self) {
		self.device = info::device();
		self.status = info::status();
	}

	pub fn down(&mut self, id: i32, x: f64, y: f64) {
		let button = self
			.buttons
			.iter()
			.find(|(_, _, rect)| rect.contains(x, y))
			.map(|(action, _, _)| *action);
		println!("down {id} {x:.0},{y:.0} {button:?}");
		self.touches += 1;
		self.fingers.insert(id, Finger { x, y, button });
		self.max_fingers = self.max_fingers.max(self.fingers.len());

		match button {
			Some(Action::Darker) => {
				self.set_brightness(
					self.brightness
						.saturating_sub(BRIGHTNESS_STEP)
						.max(MIN_BRIGHTNESS),
				);
			}
			Some(Action::Brighter) => {
				self.set_brightness(
					self.brightness.saturating_add(BRIGHTNESS_STEP),
				);
			}
			Some(Action::Off) => self.service.off(OFF_TIME),
			Some(Action::Clear) => {
				self.touches = 0;
				self.max_fingers = 0;
				self.draw_base();
			}
			None => self.trail(id, (x, y), (x, y)),
		}
	}

	pub fn motion(&mut self, id: i32, x: f64, y: f64) {
		let Some(finger) = self.fingers.get_mut(&id) else {
			return;
		};
		let from = (finger.x, finger.y);
		(finger.x, finger.y) = (x, y);
		if finger.button.is_none() {
			self.trail(id, from, (x, y));
		}
	}

	pub fn up(&mut self, id: i32) {
		if let Some(f) = self.fingers.remove(&id) {
			println!("up {id} {:.0},{:.0}", f.x, f.y);
		}
	}

	pub fn cancel(&mut self) {
		println!("touches cancelled");
		self.fingers.clear();
	}

	fn set_brightness(&mut self, brightness: u8) {
		self.brightness = brightness;
		self.service.brightness(brightness);
	}

	/// Draws a line which stays.
	fn trail(&mut self, id: i32, from: (f64, f64), to: (f64, f64)) {
		let (dx, dy) = (to.0 - from.0, to.1 - from.1);
		let steps = dx.hypot(dy).ceil().max(1.) as usize;
		for i in 0..=steps {
			let t = i as f64 / steps as f64;
			let (x, y) = (from.0 + dx * t, from.1 + dy * t);
			self.base.ring(x, y, 0., 2., color(id));
		}
	}

	pub fn draw(&mut self, to: &mut [u8]) {
		self.frames += 1;
		let elapsed = self.counted.elapsed();
		if elapsed >= Duration::from_secs(1) {
			self.fps =
				(self.frames as f32 / elapsed.as_secs_f32()).round() as usize;
			self.frames = 0;
			self.counted = Instant::now();
			self.refresh_info();
		}

		let w = self.base.w;
		let frame = &mut self.frame;
		frame.copy_from(&self.base);

		// goes over the screen every 4 seconds
		let ramp = w - 2 * MARGIN - SQUARE;
		let t = self.started.elapsed().as_secs_f32() % 4. / 4.;
		let x = MARGIN + (ramp as f32 * t) as usize;
		frame.fill(Rect::new(x, self.square_y, SQUARE, SQUARE), WHITE);

		frame.text(MARGIN, MARGIN, LARGE, WHITE, "Iron OS display test");
		let mut lines = self.device.clone();
		lines.extend_from_slice(&self.status);
		lines.push(format!("{w}x{} {} fps", self.base.h, self.fps));
		lines.push(format!(
			"brightness {}/255 {}",
			self.brightness,
			self.service.result()
		));
		lines.push(format!(
			"touches {}, most fingers {}",
			self.touches, self.max_fingers
		));
		for (i, line) in lines.iter().enumerate() {
			let y = MARGIN + 32 + i * 20;
			frame.text(MARGIN, y, SMALL, GREY, line);
		}

		for (action, name, rect) in &self.buttons {
			let down = self.fingers.values().any(|f| f.button == Some(*action));
			let color = if down { BUTTON_DOWN } else { BUTTON };
			frame.fill(*rect, color);
			frame.text_centered(*rect, LARGE, WHITE, name);
		}

		for (id, f) in &self.fingers {
			frame.ring(f.x, f.y, 36., 40., color(*id));
			let text = format!("{id}: {:.0},{:.0}", f.x, f.y);
			// above the finger, below it at the top of the screen
			let y = if f.y > 70. { f.y - 66. } else { f.y + 46. };
			frame.text(
				(f.x - 40.).max(0.) as usize,
				y as usize,
				SMALL,
				WHITE,
				&text,
			);
		}

		frame.write_to(to);
	}
}

fn color(id: i32) -> u32 {
	FINGERS[id.rem_euclid(FINGERS.len() as i32) as usize]
}
