//! Marstek Local API: JSON messages over UDP on the home network.

mod client;
mod discovery;
mod reply;
mod service;

pub use client::{CallOutcome, CallPolicy, CallRecord, RpcClient};
pub use discovery::find_batteries;
pub use service::{Command, CommandJob, PollJob, PollReport, PollResult, Search, SystemInfo, execute, poll};

use std::net::SocketAddrV4;

use thiserror::Error;

use crate::battery::{Firmware, Model};

/// Why the battery could not be read or controlled.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BatteryError {
    /// Nothing came back in time.
    #[error("no reply")]
    NoReply,
    /// The battery received a damaged request.
    #[error("the battery could not read the request")]
    UnreadableRequest,
    /// The battery answered with an error.
    #[error("rejected: {0}")]
    Rejected(String),
    /// The address in the settings is not an IP address.
    #[error("invalid address")]
    InvalidAddress,
    /// The search found no battery.
    #[error("battery not found")]
    NotFound,
    /// The MAC address differs from the known one.
    #[error("a different battery answers at this address")]
    DifferentBattery,
    /// The reply has no state of charge.
    #[error("the reply has no state of charge")]
    MissingCharge,
}

/// What the battery tells about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Model.
    pub model: Model,
    /// Firmware version.
    pub firmware: Firmware,
    /// MAC address, the only stable identifier.
    pub mac: String,
}

impl DeviceInfo {
    /// Compares MAC addresses.
    pub fn has_mac(&self, mac: &str) -> bool {
        self.mac.eq_ignore_ascii_case(mac)
    }
}

/// A battery found on the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundBattery {
    /// Where it answers.
    pub endpoint: SocketAddrV4,
    /// What it is.
    pub device: DeviceInfo,
}
