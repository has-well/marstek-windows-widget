//! Requests and replies.

use std::{
    io,
    net::{Ipv4Addr, SocketAddrV4, UdpSocket},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{BatteryError, reply};

/// How long to wait for a reply and what to do without one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallPolicy {
    /// Time to wait for one reply.
    pub timeout: Duration,
    /// Attempts in total.
    pub max_attempts: u32,
    /// Whether to repeat a request that got no reply.
    pub retry_lost_replies: bool,
}

impl CallPolicy {
    /// For firmware that copes with repeated requests.
    pub const PERSISTENT: Self = Self {
        timeout: Duration::from_secs(3),
        max_attempts: 3,
        retry_lost_replies: true,
    };
    /// For old firmware and optional values: requests in a row can make the battery stop answering.
    pub const CAREFUL: Self = Self {
        timeout: Duration::from_secs(4),
        max_attempts: 2,
        retry_lost_replies: false,
    };
    /// For commands: a lost reply does not mean that the command had no effect.
    pub const COMMAND: Self = Self {
        timeout: Duration::from_secs(6),
        max_attempts: 1,
        retry_lost_replies: false,
    };
}

/// How one request ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallOutcome {
    /// A useful reply.
    Answered,
    /// No reply in time.
    Lost,
    /// The battery answered with an error.
    Refused,
}

/// One request, for the diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallRecord {
    /// Name of the API method.
    pub method: &'static str,
    /// Time until the reply, or the whole time spent waiting.
    pub duration: Duration,
    /// How it ended.
    pub outcome: CallOutcome,
}

/// Sends requests one at a time, with a pause between them.
#[derive(Debug)]
pub struct RpcClient {
    pause: Duration,
    next_id: u16,
    last_request: Option<Instant>,
    records: Vec<CallRecord>,
}

impl Default for RpcClient {
    fn default() -> Self {
        Self::with_pause(Duration::from_millis(2500))
    }
}

impl RpcClient {
    /// The battery does not answer requests with a larger id.
    const MAX_ID: u16 = 60_000;
    const MAX_PACKET: usize = 8192;

    /// Creates a client with another pause between requests.
    pub fn with_pause(pause: Duration) -> Self {
        // Another first id after each start, so that a late reply to the previous run is not taken for a new one.
        let seed = std::time::SystemTime::UNIX_EPOCH
            .elapsed()
            .map_or(0, |time| time.subsec_micros());
        let next_id = u16::try_from(seed % u32::from(Self::MAX_ID)).unwrap_or_default() + 1;
        Self {
            pause,
            next_id,
            last_request: None,
            records: Vec::new(),
        }
    }

    /// Returns the requests made since the last call of this method.
    pub fn take_records(&mut self) -> Vec<CallRecord> {
        std::mem::take(&mut self.records)
    }

    /// Calls a method and waits for the result.
    pub fn call(
        &mut self,
        endpoint: SocketAddrV4,
        method: &'static str,
        parameters: &Value,
        policy: CallPolicy,
    ) -> Result<Value, BatteryError> {
        let mut attempt = 1;
        loop {
            self.wait_for_turn();
            let started = Instant::now();
            let result = self.send(endpoint, method, parameters, policy.timeout);
            let outcome = match &result {
                Ok(_) => CallOutcome::Answered,
                Err(BatteryError::NoReply) => CallOutcome::Lost,
                Err(_) => CallOutcome::Refused,
            };
            self.records.push(CallRecord {
                method,
                duration: started.elapsed(),
                outcome,
            });

            let can_retry = match &result {
                Err(BatteryError::UnreadableRequest) => true,
                Err(BatteryError::NoReply) => policy.retry_lost_replies,
                _ => false,
            };
            if !can_retry || attempt >= policy.max_attempts {
                return result;
            }
            attempt += 1;
        }
    }

    fn wait_for_turn(&mut self) {
        if let Some(last) = self.last_request {
            thread::sleep(self.pause.saturating_sub(last.elapsed()));
        }
        self.last_request = Some(Instant::now());
    }

    fn send(
        &mut self,
        endpoint: SocketAddrV4,
        method: &str,
        parameters: &Value,
        timeout: Duration,
    ) -> Result<Value, BatteryError> {
        let id = self.next_id;
        self.next_id = id % Self::MAX_ID + 1;
        let request = json!({ "id": id, "method": method, "params": parameters }).to_string();
        exchange(endpoint, request.as_bytes(), timeout, |packet| {
            reply::read(packet, id, method)
        })
        .unwrap_or_else(|error| {
            if !is_timeout(&error) {
                log::info!("{method}: {error}");
            }
            Err(BatteryError::NoReply)
        })
    }
}

/// Sends a packet and waits until `accept` recognizes the reply.
fn exchange<T>(
    endpoint: SocketAddrV4,
    request: &[u8],
    timeout: Duration,
    accept: impl Fn(&[u8]) -> Option<T>,
) -> io::Result<T> {
    let deadline = Instant::now() + timeout;
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.connect(endpoint)?;
    socket.send(request)?;
    let mut buffer = [0; RpcClient::MAX_PACKET];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        socket.set_read_timeout(Some(left))?;
        let length = socket.recv(&mut buffer)?;
        if let Some(result) = accept(&buffer[..length]) {
            return Ok(result);
        }
    }
}

/// Linux reports an expired read timeout as `WouldBlock`, Windows as `TimedOut`.
pub(super) fn is_timeout(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
}
