//! Tasks for the battery: one poll or one command.

use std::net::SocketAddrV4;

use serde_json::{Value, json};

use super::{BatteryError, CallPolicy, CallRecord, DeviceInfo, FoundBattery, RpcClient, discovery, reply};
use crate::{
    battery::{Firmware, Mode},
    clock::Now,
    reading::Reading,
};

/// Settings of the battery that are read from time to time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SystemInfo {
    /// Depth of discharge in percent.
    pub discharge_depth: Option<u8>,
    /// Whether the panel light is on.
    pub is_led_on: Option<bool>,
}

/// A change of the battery settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Operating mode.
    SetMode(Mode),
    /// Depth of discharge in percent.
    SetDischargeDepth(u8),
    /// Panel light.
    SetLed(bool),
}

impl Command {
    fn method(&self) -> &'static str {
        match self {
            Self::SetMode(_) => "ES.SetMode",
            Self::SetDischargeDepth(_) => "DOD.SET",
            Self::SetLed(_) => "Led.Ctrl",
        }
    }

    fn parameters(&self) -> Value {
        match self {
            Self::SetMode(mode) => {
                let section = format!("{}_cfg", mode.as_str().to_lowercase());
                json!({ "id": 0, "config": { "mode": mode.as_str(), section: { "enable": 1 } } })
            }
            Self::SetDischargeDepth(percent) => json!({ "id": 0, "value": percent }),
            Self::SetLed(is_on) => json!({ "id": 0, "state": u8::from(*is_on) }),
        }
    }
}

/// What to look for on the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Search {
    /// Only this battery, or any if empty.
    pub mac: String,
    /// Batteries that are not interesting because they are known already.
    pub known_macs: Vec<String>,
    /// UDP port of the API.
    pub port: u16,
}

/// One poll. Contains everything it needs, so it can run on another thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollJob {
    /// Look for the battery first.
    pub search: Option<Search>,
    /// Known address, or the error to report if the search finds nothing.
    pub endpoint: Result<SocketAddrV4, BatteryError>,
    /// Stop if another battery answers. Empty: any battery.
    pub expected_mac: String,
    /// Known firmware.
    pub firmware: Firmware,
    /// Ask for the model, the firmware and the settings.
    pub read_device: bool,
    /// Ask for the power of the solar inputs.
    pub read_solar: bool,
    /// Ask for the operating mode.
    pub read_mode: bool,
}

/// Values collected by one poll.
#[derive(Debug, Clone, PartialEq)]
pub struct PollResult {
    /// Main values.
    pub reading: Reading,
    /// Model and firmware, if they were asked for.
    pub device: Option<DeviceInfo>,
    /// Settings, if they were asked for and the battery supports it.
    pub system: Option<SystemInfo>,
}

/// Everything that is known after a poll.
#[derive(Debug, Clone, PartialEq)]
pub struct PollReport {
    /// What the search found. The first battery was polled, the others are new.
    pub found: Vec<FoundBattery>,
    /// Values or the reason why there are none.
    pub result: Result<PollResult, BatteryError>,
    /// All requests made.
    pub calls: Vec<CallRecord>,
}

/// One command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandJob {
    /// Address of the battery.
    pub endpoint: SocketAddrV4,
    /// What to change.
    pub command: Command,
}

/// Polls the battery. Blocks for up to about half a minute.
pub fn poll(client: &mut RpcClient, job: &PollJob, clock: impl Fn() -> Now) -> PollReport {
    let found = job.search.as_ref().map(discovery::find_batteries).unwrap_or_default();
    let result = read_all(client, job, found.first().cloned(), clock);
    PollReport {
        found,
        result,
        calls: client.take_records(),
    }
}

/// Sends a command. Blocks for up to six seconds.
pub fn execute(client: &mut RpcClient, job: &CommandJob) -> Result<(), BatteryError> {
    let CommandJob { endpoint, command } = job;
    let reply = client.call(*endpoint, command.method(), &command.parameters(), CallPolicy::COMMAND)?;
    if reply::number(&reply, "set_result") == Some(1.0) {
        Ok(())
    } else {
        Err(BatteryError::Rejected(String::new()))
    }
}

fn read_all(
    client: &mut RpcClient,
    job: &PollJob,
    found: Option<FoundBattery>,
    clock: impl Fn() -> Now,
) -> Result<PollResult, BatteryError> {
    let policy = |firmware: Firmware| {
        if firmware.has_full_api() {
            CallPolicy::PERSISTENT
        } else {
            CallPolicy::CAREFUL
        }
    };
    let no_parameters = json!({ "id": 0 });
    let (endpoint, device) = if let Some(found) = found {
        (found.endpoint, Some(found.device))
    } else {
        let endpoint = job.endpoint.clone()?;
        let device = if job.read_device {
            let parameters = json!({ "ble_mac": "0" });
            let reply = client.call(endpoint, "Marstek.GetDevice", &parameters, policy(job.firmware))?;
            Some(reply::device(&reply))
        } else {
            None
        };
        (endpoint, device)
    };
    if let Some(device) = &device
        && !device.mac.is_empty()
        && !job.expected_mac.is_empty()
        && !device.has_mac(&job.expected_mac)
    {
        return Err(BatteryError::DifferentBattery);
    }

    let firmware = device.as_ref().map_or(job.firmware, |device| device.firmware);
    let status = client.call(endpoint, "ES.GetStatus", &no_parameters, policy(firmware))?;
    let mut reading = reply::status(&status, clock())?;

    // The remaining values are optional: the reading is useful without them.
    if job.read_solar
        && let Ok(solar) = client.call(endpoint, "PV.GetStatus", &no_parameters, CallPolicy::CAREFUL)
    {
        reading.solar_watts = reply::solar_watts(&solar);
    }
    let mut system = None;
    if firmware.has_full_api() {
        if job.read_mode
            && let Ok(mode) = client.call(endpoint, "ES.GetMode", &no_parameters, CallPolicy::PERSISTENT)
        {
            reading.mode = Mode::parse(reply::text(&mode, "mode"));
        }
        if device.is_some()
            && let Ok(info) = client.call(endpoint, "Sys.GetInfo", &no_parameters, CallPolicy::PERSISTENT)
        {
            system = Some(reply::system(&info));
        }
    }
    Ok(PollResult {
        reading,
        device,
        system,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_match_the_documentation() {
        for (command, method, parameters) in [
            (
                Command::SetMode(Mode::Ups),
                "ES.SetMode",
                json!({"id":0,"config":{"mode":"UPS","ups_cfg":{"enable":1}}}),
            ),
            (
                Command::SetMode(Mode::Auto),
                "ES.SetMode",
                json!({"id":0,"config":{"mode":"Auto","auto_cfg":{"enable":1}}}),
            ),
            (Command::SetDischargeDepth(80), "DOD.SET", json!({"id":0,"value":80})),
            (Command::SetLed(false), "Led.Ctrl", json!({"id":0,"state":0})),
        ] {
            assert_eq!((command.method(), command.parameters()), (method, parameters));
        }
    }
}
