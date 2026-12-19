//! Bluetooth through BlueZ: the adapter on or off, the devices it knows
//! or sees, scanning, pairing, connecting and forgetting. Headsets pair
//! without a code (Just Works) and are trusted once paired, so they may
//! connect again by themselves.

use crate::error::Error;
use crate::Action;

use serde::{Deserialize, Serialize};

use stream_api::{request::Request, FromMessage, IntoMessage};

use super::EmptyJson;

#[derive(Debug, Clone, Serialize, Deserialize, IntoMessage, FromMessage)]
#[serde(rename_all = "camelCase")]
#[message(json)]
pub struct BluetoothReq;

/// The state of the first adapter, None fields while there is none.
#[derive(Debug, Clone, Serialize, Deserialize, IntoMessage, FromMessage)]
#[serde(rename_all = "camelCase")]
#[message(json)]
pub struct Bluetooth {
	/// false without an adapter
	pub available: bool,
	pub powered: bool,
	pub discovering: bool,
	/// paired ones and the ones seen while scanning
	pub devices: Vec<BluetoothDevice>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BluetoothDevice {
	/// e.g. "AA:BB:CC:DD:EE:FF", identifies it in the other requests
	pub address: String,
	/// the name it shows, else its address
	pub name: String,
	/// BlueZ's icon name, e.g. "audio-headset", "input-keyboard"
	pub icon: Option<String>,
	pub paired: bool,
	pub connected: bool,
	/// signal strength while it is seen, dBm
	pub rssi: Option<i16>,
}

impl Request for BluetoothReq {
	type Action = Action;
	type Response = Bluetooth;
	type Error = Error;

	const ACTION: Action = Action::Bluetooth;
}

/// Switches the adapter on or off.
#[derive(Debug, Clone, Serialize, Deserialize, IntoMessage, FromMessage)]
#[serde(rename_all = "camelCase")]
#[message(json)]
pub struct BluetoothPowerReq {
	pub on: bool,
}

impl Request for BluetoothPowerReq {
	type Action = Action;
	type Response = EmptyJson;
	type Error = Error;

	const ACTION: Action = Action::BluetoothPower;
}

/// Starts or stops looking for devices; it stops by itself after a minute.
#[derive(Debug, Clone, Serialize, Deserialize, IntoMessage, FromMessage)]
#[serde(rename_all = "camelCase")]
#[message(json)]
pub struct BluetoothScanReq {
	pub on: bool,
}

impl Request for BluetoothScanReq {
	type Action = Action;
	type Response = EmptyJson;
	type Error = Error;

	const ACTION: Action = Action::BluetoothScan;
}

/// Pairs a device (without a code), trusts it and connects it.
#[derive(Debug, Clone, Serialize, Deserialize, IntoMessage, FromMessage)]
#[serde(rename_all = "camelCase")]
#[message(json)]
pub struct BluetoothPairReq {
	pub address: String,
}

impl Request for BluetoothPairReq {
	type Action = Action;
	type Response = EmptyJson;
	type Error = Error;

	const ACTION: Action = Action::BluetoothPair;
}

/// Connects or disconnects a paired device.
#[derive(Debug, Clone, Serialize, Deserialize, IntoMessage, FromMessage)]
#[serde(rename_all = "camelCase")]
#[message(json)]
pub struct BluetoothConnectReq {
	pub address: String,
	pub connect: bool,
}

impl Request for BluetoothConnectReq {
	type Action = Action;
	type Response = EmptyJson;
	type Error = Error;

	const ACTION: Action = Action::BluetoothConnect;
}

/// Forgets a device: unpaired, it has to pair again.
#[derive(Debug, Clone, Serialize, Deserialize, IntoMessage, FromMessage)]
#[serde(rename_all = "camelCase")]
#[message(json)]
pub struct BluetoothForgetReq {
	pub address: String,
}

impl Request for BluetoothForgetReq {
	type Action = Action;
	type Response = EmptyJson;
	type Error = Error;

	const ACTION: Action = Action::BluetoothForget;
}
