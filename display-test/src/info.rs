//! What the kernel knows about the device.

use std::fs;
use std::net::UdpSocket;
use std::path::Path;

/// Lines which don't change while running.
pub fn device() -> Vec<String> {
	let model = read("/proc/device-tree/model");
	let kernel = read("/proc/sys/kernel/osrelease");
	vec![
		model.trim_end_matches('\0').to_string(),
		format!("kernel {kernel}"),
		format!("displays {}", list(connectors())),
		format!("backlight {}", list(names("/sys/class/backlight"))),
	]
}

/// Lines which change.
pub fn status() -> Vec<String> {
	let temp = read("/sys/class/thermal/thermal_zone0/temp")
		.parse::<f32>()
		.map(|t| format!("{:.0} C", t / 1000.))
		.unwrap_or("?".into());
	vec![format!("ip {}", ip()), format!("cpu {temp}")]
}

fn read(path: impl AsRef<Path>) -> String {
	fs::read_to_string(path)
		.map(|s| s.trim().to_string())
		.unwrap_or_default()
}

fn names(dir: &str) -> Vec<String> {
	let mut names = fs::read_dir(dir)
		.into_iter()
		.flatten()
		.flatten()
		.map(|e| e.file_name().to_string_lossy().into_owned())
		.collect::<Vec<_>>();
	names.sort();
	names
}

/// The connected displays, e.g. DSI-1.
fn connectors() -> Vec<String> {
	const DIR: &str = "/sys/class/drm";
	names(DIR)
		.into_iter()
		.filter(|n| read(Path::new(DIR).join(n).join("status")) == "connected")
		.filter_map(|n| n.split_once('-').map(|(_, name)| name.to_string()))
		.collect()
}

fn list(names: Vec<String>) -> String {
	if names.is_empty() {
		"none".into()
	} else {
		names.join(", ")
	}
}

/// The address used for the default route, nothing gets sent.
fn ip() -> String {
	UdpSocket::bind("0.0.0.0:0")
		.and_then(|s| {
			s.connect("192.0.2.1:9")?;
			s.local_addr()
		})
		.map(|a| a.ip().to_string())
		.unwrap_or("none".into())
}
