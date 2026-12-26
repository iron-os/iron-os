//! Draws into a xrgb8888 picture.

use noto_sans_mono_bitmap::{
	get_raster, get_raster_width, FontWeight, RasterHeight,
};

pub const LARGE: RasterHeight = RasterHeight::Size24;
pub const SMALL: RasterHeight = RasterHeight::Size16;

#[derive(Debug, Clone, Copy)]
pub struct Rect {
	pub x: usize,
	pub y: usize,
	pub w: usize,
	pub h: usize,
}

impl Rect {
	pub fn new(x: usize, y: usize, w: usize, h: usize) -> Self {
		Self { x, y, w, h }
	}

	pub fn contains(&self, x: f64, y: f64) -> bool {
		x >= self.x as f64
			&& y >= self.y as f64
			&& x < (self.x + self.w) as f64
			&& y < (self.y + self.h) as f64
	}
}

pub struct Canvas {
	pub w: usize,
	pub h: usize,
	pub pixels: Vec<u32>,
}

impl Canvas {
	pub fn new(w: usize, h: usize) -> Self {
		Self {
			w,
			h,
			pixels: vec![0; w * h],
		}
	}

	pub fn copy_from(&mut self, other: &Canvas) {
		self.pixels.copy_from_slice(&other.pixels);
	}

	/// Writes the picture as bytes, `to` needs to have the same size.
	pub fn write_to(&self, to: &mut [u8]) {
		for (to, pixel) in
			to.as_chunks_mut::<4>().0.iter_mut().zip(&self.pixels)
		{
			to.copy_from_slice(&pixel.to_ne_bytes());
		}
	}

	pub fn set(&mut self, x: usize, y: usize, color: u32) {
		if x < self.w && y < self.h {
			self.pixels[y * self.w + x] = color;
		}
	}

	pub fn fill(&mut self, r: Rect, color: u32) {
		let end = (r.x + r.w).min(self.w);
		for y in r.y..(r.y + r.h).min(self.h) {
			if r.x < end {
				self.pixels[y * self.w + r.x..y * self.w + end].fill(color);
			}
		}
	}

	pub fn border(&mut self, r: Rect, size: usize, color: u32) {
		self.fill(Rect::new(r.x, r.y, r.w, size), color);
		self.fill(Rect::new(r.x, r.y + r.h - size, r.w, size), color);
		self.fill(Rect::new(r.x, r.y, size, r.h), color);
		self.fill(Rect::new(r.x + r.w - size, r.y, size, r.h), color);
	}

	/// A ring, with `inner` 0 a filled circle.
	pub fn ring(&mut self, x: f64, y: f64, inner: f64, outer: f64, color: u32) {
		let range = |c: f64, max: usize| {
			let from = (c - outer).max(0.) as usize;
			let to = ((c + outer).max(0.) as usize + 1).min(max);
			from..to
		};
		for py in range(y, self.h) {
			for px in range(x, self.w) {
				let (dx, dy) = (px as f64 - x, py as f64 - y);
				let d = dx * dx + dy * dy;
				if d >= inner * inner && d <= outer * outer {
					self.set(px, py, color);
				}
			}
		}
	}

	pub fn text(
		&mut self,
		x: usize,
		y: usize,
		size: RasterHeight,
		color: u32,
		text: &str,
	) {
		let width = text_width(size, 1);
		for (i, c) in text.chars().enumerate() {
			let raster = get_raster(c, FontWeight::Regular, size)
				.or_else(|| get_raster('?', FontWeight::Regular, size));
			let Some(raster) = raster else {
				continue;
			};
			for (py, row) in raster.raster().iter().enumerate() {
				for (px, alpha) in row.iter().enumerate() {
					self.blend(x + i * width + px, y + py, color, *alpha);
				}
			}
		}
	}

	pub fn text_centered(
		&mut self,
		r: Rect,
		size: RasterHeight,
		color: u32,
		text: &str,
	) {
		let w = text_width(size, text.chars().count());
		let x = r.x + r.w.saturating_sub(w) / 2;
		let y = r.y + r.h.saturating_sub(size.val()) / 2;
		self.text(x, y, size, color, text);
	}

	fn blend(&mut self, x: usize, y: usize, color: u32, alpha: u8) {
		if x >= self.w || y >= self.h || alpha == 0 {
			return;
		}
		let pixel = &mut self.pixels[y * self.w + x];
		let alpha = alpha as u32;
		let mix = |shift: u32| {
			let new = (color >> shift) & 0xff;
			let old = (*pixel >> shift) & 0xff;
			((new * alpha + old * (255 - alpha)) / 255) << shift
		};
		*pixel = mix(16) | mix(8) | mix(0);
	}
}

pub fn text_width(size: RasterHeight, chars: usize) -> usize {
	get_raster_width(FontWeight::Regular, size) * chars
}
