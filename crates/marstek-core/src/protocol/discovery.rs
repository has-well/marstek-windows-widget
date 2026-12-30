//! Search for batteries on the home network.

use std::{
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

use if_addrs::{IfAddr, Ifv4Addr};
use serde_json::{Value, json};

use super::{FoundBattery, Search, client::is_timeout, reply};

const SEARCH_TIME: Duration = Duration::from_secs(6);
const SEND_INTERVAL: Duration = Duration::from_millis(1500);
const REQUESTS: usize = 3;
const TIME_FOR_OTHERS: Duration = Duration::from_millis(2500);

/// Asks every local network for batteries.
///
/// If one certain battery is wanted, the search ends as soon as it answers. Otherwise it waits a little longer for
/// the others. Blocks for up to six seconds.
pub fn find_batteries(search: &Search) -> Vec<FoundBattery> {
    let interfaces = if_addrs::get_if_addrs()
        .inspect_err(|error| log::warn!("Network adapters could not be listed: {error}"))
        .unwrap_or_default();
    let (sender, receiver) = mpsc::channel();
    for interface in interfaces {
        let IfAddr::V4(address) = &interface.addr else { continue };
        if interface.is_loopback() || address.ip.is_link_local() {
            continue;
        }
        let (address, search, sender) = (address.clone(), search.clone(), sender.clone());
        thread::spawn(move || {
            if let Err(error) = search_from(&address, &search, &sender) {
                log::info!("Search failed on one of the adapters: {error}");
            }
        });
    }
    drop(sender);
    collect(&receiver, search)
}

fn collect(receiver: &Receiver<FoundBattery>, search: &Search) -> Vec<FoundBattery> {
    let mut batteries: Vec<FoundBattery> = receiver.recv().into_iter().collect();
    if search.mac.is_empty() && !batteries.is_empty() {
        let deadline = Instant::now() + TIME_FOR_OTHERS;
        while let Ok(battery) = receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            // Every battery answers several requests, maybe through several adapters.
            if !batteries.iter().any(|known| known.device.has_mac(&battery.device.mac)) {
                batteries.push(battery);
            }
        }
        batteries.sort_by_key(|battery| battery.endpoint);
    }
    batteries
}

fn search_from(address: &Ifv4Addr, search: &Search, batteries: &Sender<FoundBattery>) -> io::Result<()> {
    let socket = UdpSocket::bind((address.ip, 0))?;
    socket.set_broadcast(true)?;
    let targets = [
        Ipv4Addr::BROADCAST,
        address.broadcast.unwrap_or(Ipv4Addr::BROADCAST),
        Ipv4Addr::BROADCAST,
    ];
    let request = json!({ "id": 1, "method": "Marstek.GetDevice", "params": { "ble_mac": "0" } }).to_string();

    let started = Instant::now();
    let mut sent = 0;
    let mut buffer = [0; 2048];
    loop {
        let now = started.elapsed();
        if now >= SEARCH_TIME {
            return Ok(());
        }
        let next_send = SEND_INTERVAL * u32::try_from(sent).unwrap_or(u32::MAX);
        if sent < REQUESTS && now >= next_send {
            if let Err(error) = socket.send_to(request.as_bytes(), (targets[sent], search.port)) {
                log::info!("A search request was not sent: {error}");
            }
            sent += 1;
            continue;
        }
        let wake_up = if sent < REQUESTS { next_send } else { SEARCH_TIME };
        socket.set_read_timeout(Some(wake_up.saturating_sub(now).max(Duration::from_millis(1))))?;
        match socket.recv_from(&mut buffer) {
            Ok((length, sender)) => {
                if let Some(battery) = recognize(&buffer[..length], sender, search)
                    && batteries.send(battery).is_err()
                {
                    return Ok(()); // the search is over
                }
            }
            // Windows reports a rejected packet of another device as an error of this socket.
            Err(error) if is_timeout(&error) || error.kind() == io::ErrorKind::ConnectionReset => {}
            Err(error) => return Err(error),
        }
    }
}

fn recognize(packet: &[u8], sender: SocketAddr, search: &Search) -> Option<FoundBattery> {
    let reply: Value = serde_json::from_slice(packet).ok()?;
    let device = reply::device(reply.get("result")?);
    let IpAddr::V4(address) = sender.ip() else { return None };
    let is_wanted = !device.mac.is_empty()
        && (search.mac.is_empty() || device.has_mac(&search.mac))
        && !search.known_macs.iter().any(|mac| device.has_mac(mac));
    is_wanted.then(|| FoundBattery {
        endpoint: SocketAddrV4::new(address, sender.port()),
        device,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search(mac: &str, known: &str) -> Search {
        Search {
            mac: mac.into(),
            known_macs: vec![known.into()],
            port: 30000,
        }
    }

    #[test]
    fn only_the_wanted_battery_is_recognized() {
        let packet = br#"{"id":1,"result":{"device":"VenusA","ver":151,"ble_mac":"AABBCC"}}"#;
        let sender: SocketAddr = "192.0.2.5:30000".parse().expect("an address");
        for (mac, known, expected) in [
            ("", "", true),
            ("aabbcc", "", true),
            ("ddeeff", "", false),
            ("", "aabbcc", false),
        ] {
            let found = recognize(packet, sender, &search(mac, known));
            assert_eq!(found.is_some(), expected, "wanted {mac}, known {known}");
        }
        let any = search("", "");
        assert_eq!(recognize(b"noise", sender, &any), None);
        assert_eq!(
            recognize(br#"{"id":1,"method":"Marstek.GetDevice"}"#, sender, &any),
            None
        );
    }

    #[test]
    fn every_battery_is_collected_once() {
        let (sender, receiver) = mpsc::channel();
        for (address, mac) in [
            ("192.0.2.9:30000", "bb"),
            ("192.0.2.5:30000", "aa"),
            ("192.0.2.9:30000", "BB"),
        ] {
            let packet = format!(r#"{{"id":1,"result":{{"device":"VenusE","ver":151,"ble_mac":"{mac}"}}}}"#);
            let address = address.parse().expect("an address");
            let battery = recognize(packet.as_bytes(), address, &search("", "")).expect("a battery");
            sender.send(battery).expect("a receiver");
        }
        drop(sender);
        let found = collect(&receiver, &search("", ""));
        let macs: Vec<&str> = found.iter().map(|battery| battery.device.mac.as_str()).collect();
        assert_eq!(macs, ["aa", "bb"]);
    }
}
