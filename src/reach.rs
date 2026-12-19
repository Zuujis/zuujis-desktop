//! Whether the hub can be reached, so that a start without a network says so instead of staying blank.

use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

pub const HUB: &str = "zuujis.com:443";

pub fn reachable(address: &str) -> bool {
    let Ok(mut addresses) = address.to_socket_addrs() else {
        return false;
    };
    addresses.any(|address| TcpStream::connect_timeout(&address, Duration::from_secs(5)).is_ok())
}
