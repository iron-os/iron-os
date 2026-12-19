//! BlueZ over the system D-Bus (org.bluez), blocking like the network
//! manager: run it in spawn_blocking.
//!
//! - a device is pointed to by its address, which is checked before it
//!   becomes a D-Bus path
//! - pairing uses no agent: BlueZ pairs NoInputNoOutput (Just Works),
//!   which headsets use; a paired device is trusted, so it may connect
//!   again by itself (BlueZ's default behaviour)
//! - BlueZ stops discovery when the D-Bus connection that started it
//!   closes, so a scan runs on a thread with its own connection and ends
//!   after SCAN_FOR or when asked

use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::Duration;

use dbus::arg::{prop_cast, PropMap};
use dbus::blocking::stdintf::org_freedesktop_dbus::{
	ObjectManager, Properties,
};
use dbus::blocking::{Connection, Proxy};
use dbus::{Error, Path};

const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const TIMEOUT: Duration = Duration::from_secs(10);
/// pairing waits for the other side, a headset may take a while
const PAIR_TIMEOUT: Duration = Duration::from_secs(60);
const SCAN_FOR: Duration = Duration::from_secs(60);

/// The running scan: sending on it (or dropping it) ends it.
static SCAN: Mutex<Option<mpsc::Sender<()>>> = Mutex::new(None);

pub struct Device {
	pub address: String,
	pub name: String,
	pub icon: Option<String>,
	pub paired: bool,
	pub connected: bool,
	pub rssi: Option<i16>,
}

pub struct State {
	pub available: bool,
	pub powered: bool,
	pub discovering: bool,
	pub devices: Vec<Device>,
}

fn connect() -> Result<Connection, Error> {
	Connection::new_system()
}

fn proxy<'a>(
	conn: &'a Connection,
	path: impl Into<Path<'a>>,
	timeout: Duration,
) -> Proxy<'a, &'a Connection> {
	conn.with_proxy(BLUEZ, path, timeout)
}

type Objects = HashMap<Path<'static>, HashMap<String, PropMap>>;

fn objects(conn: &Connection) -> Result<Objects, Error> {
	proxy(conn, "/", TIMEOUT).get_managed_objects()
}

/// The first adapter's path, e.g. /org/bluez/hci0.
fn adapter(objects: &Objects) -> Option<Path<'static>> {
	let mut paths: Vec<_> = objects
		.iter()
		.filter(|(_, ifaces)| ifaces.contains_key(ADAPTER))
		.map(|(path, _)| path.clone())
		.collect();
	paths.sort();
	paths.into_iter().next()
}

/// A device address as BlueZ writes it, the only thing that may become
/// part of a path.
fn valid_address(address: &str) -> bool {
	let parts: Vec<_> = address.split(':').collect();
	parts.len() == 6
		&& parts
			.iter()
			.all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()))
}

fn device_path(adapter: &Path, address: &str) -> Result<Path<'static>, Error> {
	if !valid_address(address) {
		return Err(Error::new_failed("not a bluetooth address"));
	}
	let path = format!(
		"{}/dev_{}",
		adapter,
		address.to_ascii_uppercase().replace(':', "_")
	);
	Path::new(path).map_err(|e| Error::new_failed(&e))
}

fn adapter_path(conn: &Connection) -> Result<Path<'static>, Error> {
	adapter(&objects(conn)?)
		.ok_or_else(|| Error::new_failed("no bluetooth adapter"))
}

pub fn state() -> Result<State, Error> {
	let conn = connect()?;
	// without bluetoothd (no adapter yet) there is nothing to show
	let Ok(objects) = objects(&conn) else {
		return Ok(State {
			available: false,
			powered: false,
			discovering: false,
			devices: vec![],
		});
	};
	let Some(adapter) = adapter(&objects) else {
		return Ok(State {
			available: false,
			powered: false,
			discovering: false,
			devices: vec![],
		});
	};
	let props = &objects[&adapter][ADAPTER];
	let powered = prop_cast::<bool>(props, "Powered")
		.copied()
		.unwrap_or(false);
	let discovering = prop_cast::<bool>(props, "Discovering")
		.copied()
		.unwrap_or(false);

	let prefix = format!("{adapter}/");
	let mut devices: Vec<Device> = objects
		.iter()
		.filter(|(path, _)| path.starts_with(&prefix))
		.filter_map(|(_, ifaces)| ifaces.get(DEVICE))
		.filter_map(|p| {
			let address = prop_cast::<String>(p, "Address")?.clone();
			let name = prop_cast::<String>(p, "Name").cloned();
			let paired =
				prop_cast::<bool>(p, "Paired").copied().unwrap_or(false);
			// unnamed devices nearby are noise (beacons, phones in the
			// next room); paired ones always show
			if name.is_none() && !paired {
				return None;
			}
			Some(Device {
				name: prop_cast::<String>(p, "Alias")
					.cloned()
					.or(name)
					.unwrap_or_else(|| address.clone()),
				address,
				icon: prop_cast::<String>(p, "Icon").cloned(),
				paired,
				connected: prop_cast::<bool>(p, "Connected")
					.copied()
					.unwrap_or(false),
				rssi: prop_cast::<i16>(p, "RSSI").copied(),
			})
		})
		.collect();
	// connected first, then paired, then the strongest
	devices.sort_by_key(|d| {
		(!d.connected, !d.paired, -(d.rssi.unwrap_or(-127) as i32))
	});

	Ok(State {
		available: true,
		powered,
		discovering,
		devices,
	})
}

pub fn set_powered(on: bool) -> Result<(), Error> {
	let conn = connect()?;
	let adapter = adapter_path(&conn)?;
	if !on {
		stop_scan();
	}
	proxy(&conn, adapter, TIMEOUT).set(ADAPTER, "Powered", on)
}

fn stop_scan() {
	if let Some(stop) = SCAN.lock().unwrap().take() {
		let _ = stop.send(());
	}
}

/// Starts a scan of SCAN_FOR on its own thread, or ends the running one.
pub fn scan(on: bool) -> Result<(), Error> {
	stop_scan();
	if !on {
		return Ok(());
	}
	let conn = connect()?;
	let adapter = adapter_path(&conn)?;
	// BlueZ starts not pairable (bondable): a headset found now must be
	// able to pair
	proxy(&conn, adapter.clone(), TIMEOUT).set(ADAPTER, "Pairable", true)?;
	proxy(&conn, adapter.clone(), TIMEOUT).method_call::<(), _, _, _>(
		ADAPTER,
		"StartDiscovery",
		(),
	)?;
	let (tx, rx) = mpsc::channel::<()>();
	*SCAN.lock().unwrap() = Some(tx);
	std::thread::spawn(move || {
		// the connection lives as long as the scan
		let _ = rx.recv_timeout(SCAN_FOR);
		let _ = proxy(&conn, adapter, TIMEOUT).method_call::<(), _, _, _>(
			ADAPTER,
			"StopDiscovery",
			(),
		);
	});
	Ok(())
}

/// Pairs (Just Works), trusts and connects a device.
pub fn pair(address: &str) -> Result<(), Error> {
	let conn = connect()?;
	let adapter = adapter_path(&conn)?;
	let path = device_path(&adapter, address)?;
	// pairing works better without a scan running
	stop_scan();
	proxy(&conn, adapter.clone(), TIMEOUT).set(ADAPTER, "Pairable", true)?;
	let device = proxy(&conn, path.clone(), PAIR_TIMEOUT);
	let paired: bool = device.get(DEVICE, "Paired").unwrap_or(false);
	if !paired {
		device.method_call::<(), _, _, _>(DEVICE, "Pair", ())?;
	}
	device.set(DEVICE, "Trusted", true)?;
	device.method_call::<(), _, _, _>(DEVICE, "Connect", ())
}

pub fn set_connected(address: &str, connect_it: bool) -> Result<(), Error> {
	let conn = connect()?;
	let adapter = adapter_path(&conn)?;
	let path = device_path(&adapter, address)?;
	let method = if connect_it { "Connect" } else { "Disconnect" };
	proxy(&conn, path, PAIR_TIMEOUT).method_call::<(), _, _, _>(
		DEVICE,
		method,
		(),
	)
}

/// Unpairs and forgets a device.
pub fn forget(address: &str) -> Result<(), Error> {
	let conn = connect()?;
	let adapter = adapter_path(&conn)?;
	let path = device_path(&adapter, address)?;
	proxy(&conn, adapter, TIMEOUT).method_call::<(), _, _, _>(
		ADAPTER,
		"RemoveDevice",
		(path,),
	)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn addresses() {
		assert!(valid_address("AA:BB:CC:DD:EE:0f"));
		assert!(!valid_address("AA:BB:CC:DD:EE"));
		assert!(!valid_address("AA:BB:CC:DD:EE:F/"));
		assert!(!valid_address("../../x"));
		let adapter = Path::new("/org/bluez/hci0").unwrap();
		assert_eq!(
			&*device_path(&adapter, "aa:bb:cc:dd:ee:0f").unwrap(),
			"/org/bluez/hci0/dev_AA_BB_CC_DD_EE_0F"
		);
	}
}
