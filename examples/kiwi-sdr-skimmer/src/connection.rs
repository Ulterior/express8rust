// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! A WebSocket connection that works in a thread of its own.

use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

use tungstenite::protocol::WebSocketConfig;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Error, HandshakeError, Message, WebSocket};

use crate::constants::*;

/// What a connection tells.
pub enum Event {
    Open,
    Message(Vec<u8>),
    End(End),
}

/// Why it has ended.
#[derive(Default)]
pub struct End {
    pub reason: String,
    /// The name of the receiver is not known on the internet.
    pub is_unknown_host: bool,
    /// The address the server names instead.
    pub location: Option<String>,
}

impl End {
    fn new(reason: impl Into<String>) -> Self {
        Self { reason: reason.into(), ..Self::default() }
    }
}

/// A connection. It says goodbye when it is dropped.
pub struct Connection {
    events: Receiver<Event>,
    commands: Sender<String>,
}

impl Connection {
    /// Starts to connect. is_working is held as long as the connection does anything.
    pub fn new(host: &str, port: u16, address: String, is_working: Sender<()>) -> Self {
        let ((tell, events), (commands, orders)) = (mpsc::channel(), mpsc::channel());
        let host = host.to_string();
        thread::spawn(move || {
            let _is_working = is_working;
            if let Err(end) = work(&host, port, &address, &tell, &orders) { let _ = tell.send(Event::End(end)); }
        });
        Self { events, commands }
    }

    /// The next event, or None if there is none within ms.
    pub fn next(&self, ms: u64) -> Option<Event> {
        match self.events.recv_timeout(Duration::from_millis(ms)) {
            Ok(event) => Some(event),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(Event::End(End::new("the connection was lost"))),
        }
    }

    pub fn send(&self, text: String) {
        let _ = self.commands.send(text);                     // if it has ended, that is the next event
    }
}

fn is_timeout(kind: ErrorKind) -> bool {
    matches!(kind, ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

/// Runs until the connection ends, with an error, or until the other side of the channels is dropped.
fn work(host: &str, port: u16, address: &str, tell: &Sender<Event>, orders: &Receiver<String>) -> Result<(), End> {
    let tcp = connect(host, port)?;
    let handle = tcp.try_clone().map_err(|error| End::new(error.to_string()))?;
    let set_wait = |ms| handle.set_read_timeout(Some(Duration::from_millis(ms))).map_err(|error| End::new(error.to_string()));
    set_wait(CONNECT_LIST_MS)?;
    let _ = (handle.set_write_timeout(Some(Duration::from_millis(STALL_MS))), handle.set_nodelay(true));
    let config = WebSocketConfig::default().max_message_size(Some(MESSAGE_MAX));
    let (mut socket, _) = tungstenite::client_tls_with_config(address, tcp, Some(config), None).map_err(|error| match error {
        HandshakeError::Interrupted(_) => End::new("no answer"),
        HandshakeError::Failure(error) => refusal(error),
    })?;
    set_wait(POLL_MS)?;
    if tell.send(Event::Open).is_err() { return goodbye(socket, &set_wait); }
    loop {
        match socket.read() {
            Ok(Message::Binary(data)) => if tell.send(Event::Message(data.into())).is_err() { return goodbye(socket, &set_wait); },
            Ok(Message::Text(text)) => if tell.send(Event::Message(text.as_bytes().into())).is_err() { return goodbye(socket, &set_wait); },
            Ok(_) => {}
            Err(Error::Io(error)) if is_timeout(error.kind()) => {}
            Err(error) => return Err(lost(error)),
        }
        loop {
            match orders.try_recv() {
                Ok(text) => socket.send(Message::text(text)).map_err(lost)?,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return goodbye(socket, &set_wait),
            }
        }
    }
}

/// Closes the connection, and waits a little for the receiver to do the same.
fn goodbye(mut socket: WebSocket<MaybeTlsStream<TcpStream>>, set_wait: &dyn Fn(u64) -> Result<(), End>) -> Result<(), End> {
    set_wait(CLOSE_MS)?;
    if socket.close(None).is_ok() { let _ = socket.flush(); }
    Ok(())
}

fn connect(host: &str, port: u16) -> Result<TcpStream, End> {
    let addresses = (host, port).to_socket_addrs().map_err(|_| End { is_unknown_host: true, ..End::new("the address is unknown") })?;
    let mut end = End::new("the address is unknown");
    for address in addresses {
        match TcpStream::connect_timeout(&address, Duration::from_millis(CONNECT_LIST_MS)) {
            Ok(tcp) => return Ok(tcp),
            Err(error) => end = End::new(match error.kind() {
                ErrorKind::ConnectionRefused => "it refused the connection".into(),
                ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable => "there is no way to it".into(),
                kind if is_timeout(kind) => "no answer".into(),
                _ => error.to_string(),
            }),
        }
    }
    Err(end)
}

/// Why there is no WebSocket connection.
fn refusal(error: Error) -> End {
    match error {
        Error::Http(answer) => End {
            location: answer.headers().get("Location").filter(|_| answer.status().is_redirection()).and_then(|to| to.to_str().ok()).map(String::from),
            ..End::new(format!("it is no KiwiSDR, or not one for programs (HTTP {})", answer.status().as_u16()))
        },
        Error::Io(error) if is_timeout(error.kind()) => End::new("no answer"),
        Error::Io(error) => End::new(error.to_string()),
        Error::Protocol(_) | Error::HttpFormat(_) => End::new("it is no KiwiSDR"),
        error => End::new(error.to_string()),
    }
}

fn lost(error: Error) -> End {
    End::new(match error {
        Error::ConnectionClosed | Error::AlreadyClosed => "it closed the connection",
        Error::Capacity(_) => "it sent a message that is too long",
        _ => "the connection was lost",
    })
}
