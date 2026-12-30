//! The protocol against a simulated battery on a local UDP port.

use std::{
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use marstek_core::{
    battery::{Firmware, Mode},
    clock::Now,
    protocol::{
        BatteryError, CallOutcome, CallPolicy, Command, CommandJob, PollJob, RpcClient, SystemInfo, execute, poll,
    },
};
use serde_json::{Value, json};

const QUICK: CallPolicy = CallPolicy {
    timeout: Duration::from_millis(300),
    max_attempts: 2,
    retry_lost_replies: true,
};

/// Answers with the text returned by the closure: it gets the method, the id and the number of the request.
struct FakeBattery {
    endpoint: SocketAddrV4,
    requests: Arc<Mutex<Vec<Value>>>,
}

impl FakeBattery {
    fn start(answer: impl Fn(&str, &Value, usize) -> Option<Value> + Send + 'static) -> Self {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let Ok(SocketAddr::V4(endpoint)) = socket.local_addr() else {
            panic!("no address")
        };
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&requests);
        // The thread ends together with the test process.
        thread::spawn(move || {
            let mut buffer = [0; 2048];
            while let Ok((length, sender)) = socket.recv_from(&mut buffer) {
                let request: Value = serde_json::from_slice(&buffer[..length]).expect("a JSON request");
                let count = {
                    let mut log = log.lock().expect("the log");
                    log.push(request.clone());
                    log.len()
                };
                if let Some(reply) = answer(request["method"].as_str().expect("a method"), &request["id"], count) {
                    socket.send_to(reply.to_string().as_bytes(), sender).expect("a reply");
                }
            }
        });
        Self { endpoint, requests }
    }

    /// Answers every known method with a fixed result.
    fn with_results(result: impl Fn(&str) -> Option<Value> + Send + 'static) -> Self {
        Self::start(move |method, id, _| result(method).map(|result| json!({ "id": id, "src": "x", "result": result })))
    }

    fn requests(&self) -> Vec<Value> {
        self.requests.lock().expect("the log").clone()
    }

    fn poll_job(&self, expected_mac: &str) -> PollJob {
        PollJob {
            search: None,
            endpoint: Ok(self.endpoint),
            expected_mac: expected_mac.into(),
            firmware: Firmware::default(),
            read_device: true,
            read_solar: true,
            read_mode: true,
        }
    }
}

fn client() -> RpcClient {
    RpcClient::with_pause(Duration::ZERO)
}

#[test]
fn a_reply_with_the_same_id_is_returned() {
    let battery = FakeBattery::with_results(|_| Some(json!({ "mode": "UPS" })));
    let mut client = client();
    let result = client.call(battery.endpoint, "ES.GetMode", &json!({ "id": 0 }), QUICK);
    assert_eq!(result, Ok(json!({ "mode": "UPS" })));
    let requests = battery.requests();
    assert_eq!(
        (requests.len(), &requests[0]["method"], &requests[0]["params"]),
        (1, &json!("ES.GetMode"), &json!({ "id": 0 }))
    );
    assert!(requests[0]["id"].as_u64().is_some_and(|id| (1..=60_000).contains(&id)));
    let records = client.take_records();
    assert_eq!(
        (records.len(), records[0].method, records[0].outcome),
        (1, "ES.GetMode", CallOutcome::Answered)
    );
}

#[test]
fn a_damaged_request_is_repeated() {
    let battery = FakeBattery::start(|_, id, count| {
        Some(if count == 1 {
            json!({ "id": 0, "error": { "code": -32700, "message": "Parse error" } })
        } else {
            json!({ "id": id, "result": {} })
        })
    });
    assert_eq!(
        client().call(battery.endpoint, "ES.GetStatus", &json!({}), QUICK),
        Ok(json!({}))
    );
    assert_eq!(battery.requests().len(), 2);
}

#[test]
fn a_reply_to_another_request_is_ignored() {
    let battery = FakeBattery::start(|_, _, _| Some(json!({ "id": 60_001, "result": {} })));
    assert_eq!(
        client().call(battery.endpoint, "ES.GetStatus", &json!({}), QUICK),
        Err(BatteryError::NoReply)
    );
}

#[test]
fn a_lost_request_is_repeated_only_if_allowed() {
    for (retry_lost_replies, expected) in [(true, 2), (false, 1)] {
        let battery = FakeBattery::start(|_, _, _| None);
        let policy = CallPolicy {
            retry_lost_replies,
            ..QUICK
        };
        assert_eq!(
            client().call(battery.endpoint, "ES.GetStatus", &json!({}), policy),
            Err(BatteryError::NoReply)
        );
        assert_eq!(battery.requests().len(), expected);
    }
}

#[test]
fn an_unknown_method_is_not_repeated() {
    let battery = FakeBattery::start(|_, id, _| {
        Some(json!({ "id": id, "error": { "code": -32601, "message": "Method not found" } }))
    });
    let result = client().call(battery.endpoint, "Sys.GetInfo", &json!({}), QUICK);
    assert_eq!(
        result,
        Err(BatteryError::Rejected("Sys.GetInfo: Method not found".into()))
    );
    assert_eq!(battery.requests().len(), 1);
}

#[test]
fn a_poll_collects_all_values() {
    let battery = FakeBattery::with_results(|method| match method {
        "Marstek.GetDevice" => Some(json!({ "device": "VenusA", "ver": 151, "ble_mac": "AABBCC" })),
        "ES.GetStatus" => Some(json!({
            "bat_soc": 70, "bat_cap": 2080, "offgrid_power": 84, "ongrid_power": -1212, "pv_power": 0,
            "total_grid_input_energy": 1314
        })),
        "PV.GetStatus" => Some(json!({ "pv1_power": 1000, "pv1_voltage": 40, "pv1_current": 2.5, "pv2_power": 50 })),
        "ES.GetMode" => Some(json!({ "mode": "UPS" })),
        "Sys.GetInfo" => Some(json!({ "dod": 88, "led_state": 1 })),
        _ => None,
    });
    let report = poll(&mut client(), &battery.poll_job("aabbcc"), Now::current);
    let result = report.result.expect("a result");
    let reading = result.reading;
    assert_eq!(
        (reading.charge_percent, reading.capacity_wh, reading.load_watts),
        (70.0, 2080.0, 84.0)
    );
    assert_eq!(
        (reading.grid_watts, reading.grid_import_total_wh),
        (-1212.0, Some(1314.0))
    );
    assert_eq!(reading.solar_watts, 150.0, "the first input comes in tenths of a watt");
    assert_eq!(reading.mode, Some(Mode::Ups));
    assert_eq!(
        result.system,
        Some(SystemInfo {
            discharge_depth: Some(88),
            is_led_on: Some(true)
        })
    );
    assert_eq!(result.device.expect("a device").firmware, Firmware(151));
    assert_eq!(report.calls.len(), 5);
}

#[test]
fn a_poll_succeeds_without_optional_values() {
    let battery = FakeBattery::with_results(|method| match method {
        "Marstek.GetDevice" => Some(json!({ "device": "VenusA", "ver": 148, "ble_mac": "AABBCC" })),
        "ES.GetStatus" => Some(json!({ "bat_soc": 70, "offgrid_power": 65526 })),
        _ => None,
    });
    let job = PollJob {
        read_solar: false,
        ..battery.poll_job("")
    };
    let result = poll(&mut client(), &job, Now::current).result.expect("a result");
    assert_eq!(
        result.reading.load_watts, 0.0,
        "65526 is -10 sent as an unsigned number"
    );
    assert_eq!((result.system, result.reading.mode), (None, None));
    assert_eq!(battery.requests().len(), 2, "old firmware is not asked for more");
}

#[test]
fn a_poll_tells_what_went_wrong() {
    for (mac, status, expected) in [
        ("other", json!({ "bat_soc": 70 }), BatteryError::DifferentBattery),
        ("aabbcc", json!({ "bat_soc": null }), BatteryError::MissingCharge),
        ("aabbcc", json!({ "bat_soc": 170 }), BatteryError::MissingCharge),
    ] {
        let battery = FakeBattery::with_results(move |method| {
            Some(if method == "Marstek.GetDevice" {
                json!({ "device": "VenusA", "ver": 151, "ble_mac": mac })
            } else {
                status.clone()
            })
        });
        assert_eq!(
            poll(&mut client(), &battery.poll_job("aabbcc"), Now::current).result,
            Err(expected)
        );
    }
}

#[test]
fn the_result_of_a_command_is_reported() {
    for (reply, expected) in [
        (json!({ "set_result": true }), Ok(())),
        (
            json!({ "set_result": false }),
            Err(BatteryError::Rejected(String::new())),
        ),
    ] {
        let battery = FakeBattery::with_results(move |_| Some(reply.clone()));
        let job = CommandJob {
            endpoint: battery.endpoint,
            command: Command::SetLed(true),
        };
        assert_eq!(execute(&mut client(), &job), expected);
        assert_eq!(battery.requests()[0]["params"], json!({ "id": 0, "state": 1 }));
    }
}
