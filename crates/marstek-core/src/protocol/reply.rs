//! Reading of replies. The firmware is not strict about types, so neither is this module.

use serde_json::{Map, Value};

use super::{BatteryError, DeviceInfo, SystemInfo};
use crate::{
    battery::{Firmware, Model},
    clock::Now,
    reading::Reading,
};

const PARSE_ERROR_CODE: f64 = -32700.0;
const SOLAR_INPUTS: u8 = 4;
/// Some firmware reports the power of the first input in tenths of a watt.
const MAX_CREDIBLE_RATIO: f64 = 5.0;
const UNSIGNED_RANGE: f64 = 65536.0;
const MAX_SIGNED: f64 = 32767.0;

/// Reads a number that may come as a number, a boolean or a string.
pub(super) fn number(object: &Value, name: &str) -> Option<f64> {
    match object.get(name)? {
        Value::Number(value) => value.as_f64(),
        Value::Bool(value) => Some(f64::from(u8::from(*value))),
        Value::String(value) => value.trim().parse().ok(),
        _ => None,
    }
}

/// Reads a text, empty if it is missing.
pub(super) fn text<'a>(object: &'a Value, name: &str) -> &'a str {
    object.get(name).and_then(Value::as_str).unwrap_or_default()
}

/// Takes the result out of a packet. `None` means that the packet is not the expected reply.
pub(super) fn read(packet: &[u8], id: u16, method: &str) -> Option<Result<Value, BatteryError>> {
    let mut reply: Map<String, Value> = serde_json::from_slice(packet).ok()?;
    let error = reply.remove("error").unwrap_or_default();
    // The firmware sometimes loses a part of the request and answers "Parse error" with id 0.
    if number(&error, "code") == Some(PARSE_ERROR_CODE) {
        return Some(Err(BatteryError::UnreadableRequest));
    }
    if reply.get("id").and_then(Value::as_u64) != Some(u64::from(id)) {
        return None;
    }
    Some(match reply.remove("result") {
        Some(result @ Value::Object(_)) => Ok(result),
        _ => Err(BatteryError::Rejected(format!("{method}: {}", text(&error, "message")))),
    })
}

/// Reads `ES.GetStatus`.
pub(super) fn status(status: &Value, now: Now) -> Result<Reading, BatteryError> {
    let value = |name| number(status, name).unwrap_or_default();
    let charge_percent = number(status, "bat_soc")
        .filter(|charge| (0.0..=100.0).contains(charge))
        .ok_or(BatteryError::MissingCharge)?;
    let mut load_watts = value("offgrid_power");
    if load_watts > MAX_SIGNED {
        load_watts -= UNSIGNED_RANGE; // a negative number sent as an unsigned one
    }
    Ok(Reading {
        time: now.local,
        charge_percent,
        capacity_wh: value("bat_cap"),
        solar_watts: value("pv_power").max(0.0),
        grid_watts: value("ongrid_power"),
        load_watts: load_watts.max(0.0),
        grid_import_total_wh: number(status, "total_grid_input_energy").filter(|total| *total >= 0.0),
        mode: None,
    })
}

/// Reads `PV.GetStatus`: the total power of all inputs.
pub(super) fn solar_watts(solar: &Value) -> f64 {
    let value = |name: &str| number(solar, name).unwrap_or_default();
    (1..=SOLAR_INPUTS)
        .map(|input| {
            let watts = value(&format!("pv{input}_power")).max(0.0);
            let measured = value("pv1_voltage") * value("pv1_current");
            let is_in_tenths = input == 1 && (measured <= 0.0 || watts / measured > MAX_CREDIBLE_RATIO);
            if is_in_tenths { watts / 10.0 } else { watts }
        })
        .sum()
}

/// Reads `Marstek.GetDevice`.
pub(super) fn device(device: &Value) -> DeviceInfo {
    DeviceInfo {
        model: Model::new(text(device, "device")),
        firmware: Firmware(number(device, "ver").unwrap_or_default() as u32),
        mac: text(device, "ble_mac").to_owned(),
    }
}

/// Reads `Sys.GetInfo`.
pub(super) fn system(system: &Value) -> SystemInfo {
    SystemInfo {
        discharge_depth: number(system, "dod")
            .filter(|depth| (30.0..=100.0).contains(depth))
            .map(|depth| depth as u8),
        is_led_on: number(system, "led_state")
            .filter(|led| *led >= 0.0)
            .map(|led| led > 0.0),
    }
}
