//! A client of the live channel, over real sockets, for tests of what answers it.
//! See: context/lib/networking.md §Not netcode: the live introspection channel

use std::net::SocketAddr;
use std::time::Instant;

use super::*;

pub(crate) const TEST_WAIT: Duration = Duration::from_secs(2);

pub(crate) fn hello() -> ServerHello {
    ServerHello {
        protocol: OBSERVE_LIVE_PROTOCOL,
        map: String::from("spawn-map"),
        engine: String::from("test-engine"),
        run: String::from("test-run"),
    }
}

pub(crate) fn connect_when_ready(port: u16) -> TcpStream {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let deadline = Instant::now() + TEST_WAIT;
    loop {
        match TcpStream::connect_timeout(&address, Duration::from_millis(50)) {
            Ok(stream) => return stream,
            Err(error) if Instant::now() < deadline => {
                // One short connect attempt can time out while the overall
                // readiness budget still has time for the daemon to start.
                if !matches!(
                    error.kind(),
                    io::ErrorKind::ConnectionRefused | io::ErrorKind::TimedOut
                ) {
                    panic!("connect to transport: {error}");
                }
            }
            Err(error) => panic!("transport did not begin listening: {error}"),
        }
    }
}

pub(crate) fn read_frame(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
    let mut prefix = [0; 4];
    stream.read_exact(&mut prefix)?;
    let mut body = vec![0; u32::from_le_bytes(prefix) as usize];
    stream.read_exact(&mut body)?;
    Ok(body)
}

pub(crate) fn send_frame(stream: &mut TcpStream, body: &[u8]) {
    write_frame(stream, body).expect("write framed client request");
}

pub(crate) fn spawn_test_transport() -> (u16, mpsc::Receiver<ServiceRequest>, JoinHandle<()>) {
    // Regression: releasing a reserved port before the worker rebound it let
    // another listener steal it, causing timeouts and a poisoned suite lock.
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind test listener");
    let port = listener.local_addr().expect("read test port").port();
    let hello_bytes = serde_json::to_vec(&hello()).expect("serialize hello");
    let (service_tx, service_rx) = mpsc::sync_channel(OBSERVE_LIVE_REQUEST_QUEUE_CAPACITY);
    let handle = thread::spawn(move || serve_listener(listener, &hello_bytes, &service_tx));
    (port, service_rx, handle)
}

pub(crate) fn run_ingress_when_ready(
    service_rx: &mpsc::Receiver<ServiceRequest>,
    mut service: impl FnMut(&[u8]) -> Vec<u8>,
) -> usize {
    let deadline = Instant::now() + TEST_WAIT;
    loop {
        let serviced = run_observe_ingress_stage(service_rx, &mut service);
        if serviced != 0 {
            return serviced;
        }
        assert!(
            Instant::now() < deadline,
            "transport did not enqueue the request"
        );
        thread::yield_now();
    }
}

/// A transport whose thread reads `hub` for `events`, with nothing
/// servicing the main-thread queue: the frame loop is blocked.
pub(crate) fn spawn_events_transport(
    hub: std::sync::Arc<postretro_telemetry::Hub>,
) -> (u16, mpsc::Receiver<ServiceRequest>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind test listener");
    let port = listener.local_addr().expect("read test port").port();
    let hello_bytes = serde_json::to_vec(&hello()).expect("serialize hello");
    let (service_tx, service_rx) = mpsc::sync_channel(OBSERVE_LIVE_REQUEST_QUEUE_CAPACITY);
    thread::spawn(move || {
        let _scope = postretro_telemetry::scoped::install(hub);
        serve_listener(listener, &hello_bytes, &service_tx);
    });
    (port, service_rx)
}

/// The reply to `request` alone, from a client that connects for it and leaves.
pub(crate) fn ask(port: u16, request: &str) -> serde_json::Value {
    let mut client = connect_when_ready(port);
    client.set_read_timeout(Some(TEST_WAIT)).unwrap();
    let _ = read_frame(&mut client).expect("read hello");
    send_frame(&mut client, request.as_bytes());
    let reply = read_frame(&mut client).expect("a reply");
    serde_json::from_slice(&reply).expect("a JSON reply")
}
