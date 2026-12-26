//! Sends the brightness and display state to the service, in its own thread
//! so the picture doesn't wait for it.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use service_api::client::Client;
use tokio::sync::mpsc;

const SOCKET: &str = "/data/service-api";

#[derive(Debug, Clone, Copy)]
enum Request {
	Brightness(u8),
	/// turns the display off for some seconds
	Off(Duration),
}

pub struct Service {
	tx: mpsc::UnboundedSender<Request>,
	/// how the last request went
	result: Arc<Mutex<String>>,
}

impl Service {
	pub fn start() -> Self {
		let (tx, mut rx) = mpsc::unbounded_channel();
		let result = Arc::new(Mutex::new(String::new()));

		let res = result.clone();
		thread::spawn(move || {
			let rt = tokio::runtime::Builder::new_current_thread()
				.enable_all()
				.build()
				.expect("no tokio runtime");
			rt.block_on(async {
				while let Some(req) = rx.recv().await {
					let text = match send(req).await {
						Ok(()) => "ok".into(),
						Err(e) => format!("failed: {e}"),
					};
					println!("{req:?} {text}");
					*res.lock().unwrap() = text;
				}
			});
		});

		Self { tx, result }
	}

	pub fn brightness(&self, brightness: u8) {
		let _ = self.tx.send(Request::Brightness(brightness));
	}

	pub fn off(&self, duration: Duration) {
		let _ = self.tx.send(Request::Off(duration));
	}

	pub fn result(&self) -> String {
		self.result.lock().unwrap().clone()
	}
}

async fn send(req: Request) -> Result<(), String> {
	let client = Client::connect(SOCKET)
		.await
		.map_err(|e| format!("service {e:?}"))?;
	let res = match req {
		Request::Brightness(b) => client.set_display_brightness(b).await,
		Request::Off(duration) => {
			let res = client.set_display_state(false).await;
			thread::sleep(duration);
			res.and(client.set_display_state(true).await)
		}
	};
	res.map_err(|e| format!("{e:?}"))
}
