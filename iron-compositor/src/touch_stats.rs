//! Touch statistics for the journal, the only log we get from devices in
//! the field (journald keeps 40M, so at most one line a minute plus
//! warnings).
//!
//! Once a minute with touches a line with: touches, how many only woke the
//! display, how long fingers were down, touches that came again without a
//! release, touches ignored at the screen edge, fingers still down (edge
//! touches too) and where on the screen the touches were (a 4x3 grid). A
//! finger held for more than 30s is logged right away (edge touches too),
//! that's what a controller looks like which lost a release or makes up
//! touches, as is a touch the compositor cancelled because it was stuck
//! without motion.

use crate::state::State;
use crate::stats::LimitedWarn;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Logical, Point, Size};
use tracing::{info, warn};

const SUMMARY: Duration = Duration::from_secs(60);
const CHECK: Duration = Duration::from_secs(10);
pub const HELD_TOO_LONG: Duration = Duration::from_secs(30);
// every minute for now, while we watch the stuck touches of the lvgd frames
// (the issue check only sees the last lines of the journal), was an hour
const STUCK_REPEAT: Duration = SUMMARY;
const SHORT: Duration = Duration::from_millis(50);
const COLS: usize = 4;
const ROWS: usize = 3;

struct Finger {
	since: Instant,
	pos: Option<(i32, i32)>,
	warned: bool,
	/// ignored at the screen edge, not a real touch
	edge: bool,
}

pub struct TouchStats {
	since: Instant,
	downs: u32,
	woke: u32,
	ups: u32,
	cancels: u32,
	again: u32,
	edge: u32,
	stuck: u32,
	/// how long real fingers were down
	held: Vec<Duration>,
	grid: [u32; COLS * ROWS],
	fingers: HashMap<i32, Finger>,
	/// when only fingers still down were logged
	stuck_logged: Option<Instant>,
	again_warn: LimitedWarn,
}

impl TouchStats {
	pub fn new() -> Self {
		Self {
			since: Instant::now(),
			downs: 0,
			woke: 0,
			ups: 0,
			cancels: 0,
			again: 0,
			edge: 0,
			stuck: 0,
			held: vec![],
			grid: [0; COLS * ROWS],
			fingers: HashMap::new(),
			stuck_logged: None,
			again_warn: LimitedWarn::default(),
		}
	}

	pub fn down(
		&mut self,
		slot: i32,
		pos: Option<Point<f64, Logical>>,
		size: Option<Size<i32, Logical>>,
		woke: bool,
		edge: bool,
	) {
		self.downs += 1;
		if woke {
			self.woke += 1;
		}
		if edge {
			self.edge += 1;
		}

		if let (Some(pos), Some(size)) = (pos, size) {
			let col = (pos.x / size.w as f64 * COLS as f64) as usize;
			let row = (pos.y / size.h as f64 * ROWS as f64) as usize;
			self.grid[row.min(ROWS - 1) * COLS + col.min(COLS - 1)] += 1;
		}

		let pos = pos.map(|p| (p.x as i32, p.y as i32));
		let old = self.fingers.insert(
			slot,
			Finger {
				since: Instant::now(),
				pos,
				warned: false,
				edge,
			},
		);
		if let Some(old) = old {
			self.again += 1;
			// a noisy controller can do this all the time
			self.again_warn.warn(format!(
				"touch: slot {slot} down again without a release, it was \
				 down for {:.1}s",
				old.since.elapsed().as_secs_f32()
			));
		}
	}

	pub fn up(&mut self, slot: i32) {
		self.ups += 1;
		if let Some(f) = self.fingers.remove(&slot).filter(|f| !f.edge) {
			self.held.push(f.since.elapsed());
		}
	}

	/// The edge touch on this slot moved further in, it is a real one from
	/// now on (it still counts as went down at the edge, it may have gone
	/// down before the last summary).
	pub fn edge_left(
		&mut self,
		slot: i32,
		pos: Point<f64, Logical>,
		woke: bool,
	) {
		if woke {
			self.woke += 1;
		}
		if let Some(f) = self.fingers.get_mut(&slot) {
			f.edge = false;
			f.since = Instant::now();
			f.pos = Some((pos.x as i32, pos.y as i32));
			f.warned = false;
		}
	}

	/// The touch device cancelled all touches or disappeared.
	pub fn cancel(&mut self) {
		self.cancels += 1;
		self.fingers.clear();
	}

	/// The touch on this slot had no motion for too long and was cancelled.
	pub fn stuck(&mut self, slot: i32, pos: Point<f64, Logical>) {
		self.stuck += 1;
		let held = self.fingers.get_mut(&slot).map(|f| {
			// no second warning that it is held
			f.warned = true;
			f.since.elapsed()
		});
		warn!(
			"touch: slot {slot} down for {}s without motion at {}, cancelled",
			held.unwrap_or_default().as_secs(),
			fmt_pos(Some((pos.x as i32, pos.y as i32)))
		);
	}

	fn check(&mut self) {
		for (slot, f) in &mut self.fingers {
			let held = f.since.elapsed();
			if held > HELD_TOO_LONG && !f.warned {
				f.warned = true;
				warn!(
					"touch: slot {slot} held for {}s at {} without a release",
					held.as_secs(),
					fmt_pos(f.pos)
				);
			}
		}

		if self.since.elapsed() < SUMMARY {
			return;
		}
		// a finger which is stuck for good is repeated every STUCK_REPEAT
		let stuck_logged = self
			.stuck_logged
			.is_some_and(|t| t.elapsed() < STUCK_REPEAT);
		if self.downs > 0
			|| self.stuck > 0
			|| (!self.fingers.is_empty() && !stuck_logged)
		{
			info!("{}", self.summary());
			if self.downs == 0 {
				self.stuck_logged = Some(Instant::now());
			}
		}

		let fingers = std::mem::take(&mut self.fingers);
		let stuck_logged = self.stuck_logged;
		let again_warn = std::mem::take(&mut self.again_warn);
		*self = Self::new();
		self.fingers = fingers;
		self.stuck_logged = stuck_logged;
		self.again_warn = again_warn;
	}

	fn summary(&self) -> String {
		let ms = |d: Duration| d.as_millis();
		let held = if self.held.is_empty() {
			"-".to_string()
		} else {
			let total: Duration = self.held.iter().sum();
			format!(
				"avg {}ms max {}ms, {} under {}ms",
				ms(total / self.held.len() as u32),
				ms(*self.held.iter().max().unwrap()),
				self.held.iter().filter(|d| **d < SHORT).count(),
				ms(SHORT)
			)
		};
		let fingers: Vec<_> = self
			.fingers
			.iter()
			.map(|(slot, f)| {
				format!(
					"slot {slot} {}s at {}",
					f.since.elapsed().as_secs(),
					fmt_pos(f.pos)
				)
			})
			.collect();
		let grid: Vec<_> = self
			.grid
			.chunks(COLS)
			.map(|row| {
				row.iter()
					.map(|c| c.to_string())
					.collect::<Vec<_>>()
					.join(",")
			})
			.collect();

		format!(
			"touch: {} down ({} woke the display), {} up, {} cancel, {} down \
			 again without release, {} edge ignored, {} stuck cancelled, \
			 held {held}, still down [{}], grid {}",
			self.downs,
			self.woke,
			self.ups,
			self.cancels,
			self.again,
			self.edge,
			self.stuck,
			fingers.join(", "),
			grid.join("/")
		)
	}
}

fn fmt_pos(pos: Option<(i32, i32)>) -> String {
	match pos {
		Some((x, y)) => format!("{x},{y}"),
		None => "?".into(),
	}
}

pub fn start(state: &mut State) {
	let res = state.loop_handle.insert_source(
		Timer::from_duration(CHECK),
		|_, _, state| {
			state.cancel_stuck_touches();
			state.touch_stats.check();
			TimeoutAction::ToDuration(CHECK)
		},
	);
	if let Err(e) = res {
		warn!("could not start touch stats {e}");
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn summary() {
		let size = Some((1200, 900).into());
		let mut s = TouchStats::new();
		// a normal tap top left which woke the display
		s.down(0, Some((10.0, 10.0).into()), size, true, false);
		s.up(0);
		// a finger which never gets released, then the same slot again
		s.down(1, Some((1190.0, 890.0).into()), size, false, false);
		s.down(1, Some((1190.0, 890.0).into()), size, false, false);

		let line = s.summary();
		assert!(line.starts_with("touch: 3 down (1 woke the display), 1 up"));
		assert!(line.contains("1 down again without release"));
		assert!(line.contains("1 under 50ms"));
		assert!(line.contains("still down [slot 1 0s at 1190,890]"));
		assert!(line.contains("0 stuck cancelled"));
		assert!(line.contains("0 edge ignored"));
		assert!(line.ends_with("grid 1,0,0,0/0,0,0,0/0,0,0,2"), "{line}");

		// the compositor cancels the finger as stuck
		s.stuck(1, (1190.0, 890.0).into());
		assert!(s.fingers[&1].warned);
		assert!(s.summary().contains("1 stuck cancelled"));

		s.cancel();
		assert!(s.summary().contains("still down []"));
	}

	#[test]
	fn edge() {
		let size = Some((1920, 1080).into());
		let mut s = TouchStats::new();
		// a phantom touch in the corner, held and released
		s.down(0, Some((0.0, 1078.0).into()), size, false, true);
		s.up(0);
		// another one the controller holds
		s.down(1, Some((1919.0, 1079.0).into()), size, false, true);
		// an edge touch which moves in on the dark display
		s.down(2, Some((5.0, 540.0).into()), size, false, true);
		s.edge_left(2, (20.0, 540.0).into(), true);
		s.up(2);

		let line = s.summary();
		assert!(line.starts_with("touch: 3 down (1 woke the display)"));
		assert!(line.contains("3 edge ignored"), "{line}");
		// only the real touch counts for how long fingers are down
		assert_eq!(s.held.len(), 1);
		assert!(line.contains("still down [slot 1 0s at 1919,1079]"));
		assert!(s.fingers[&1].edge);
	}
}
