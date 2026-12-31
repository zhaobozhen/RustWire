use super::geo::{self, Location};
use crate::regions::{Country, Region};
use rustwire_collector::connections::{Connection, SocketState};
use rustwire_core::Bytes;
use std::{collections::HashMap, net::IpAddr};

/// A short-lived projection of matched sockets. No path, PID or endpoint
/// details are retained by the map once this snapshot has been grouped.
pub(super) struct Endpoint {
    ip: Option<IpAddr>,
    rate: Option<Bytes>,
}

impl From<&Connection> for Endpoint {
    fn from(c: &Connection) -> Self {
        let remote = if c.state == SocketState::Listen {
            None
        } else {
            c.key.remote
        };
        Self {
            ip: remote.map(|v| v.ip().to_canonical()),
            rate: c.bytes,
        }
    }
}

pub(super) struct Route {
    pub country: &'static Country,
    pub at: Location,
    pub sockets: usize,
    pub measured: usize,
    // Sum up to an entire snapshot of u64 rates without wrapping.
    pub rx: u128,
    pub tx: u128,
}

impl Route {
    pub fn moving(&self) -> bool {
        self.rx > 0 || self.tx > 0
    }
}

#[derive(Default)]
pub(super) struct Summary {
    pub routes: Vec<Route>,
    pub mapped: usize,
    pub lan: usize,
    pub loopback: usize,
    pub missing: usize,
    pub other: usize,
}

impl Summary {
    pub fn aggregate(filtered: Vec<Endpoint>) -> Self {
        let mut result = Summary::default();
        let mut regions = HashMap::new();
        let mut by_code = HashMap::new();
        for Endpoint { ip, rate } in filtered {
            let Some(ip) = ip else {
                result.missing += 1;
                continue;
            };
            match *regions.entry(ip).or_insert_with(|| Region::locate(ip)) {
                Region::Country(country) => {
                    let Some(at) = geo::lookup(country.code) else {
                        result.other += 1;
                        continue;
                    };
                    let route = by_code.entry(country.code).or_insert_with(|| Route {
                        country,
                        at,
                        sockets: 0,
                        measured: 0,
                        rx: 0,
                        tx: 0,
                    });
                    route.sockets += 1;
                    if let Some(bytes) = rate {
                        route.measured += 1;
                        route.rx += u128::from(bytes.rx);
                        route.tx += u128::from(bytes.tx);
                    }
                    result.mapped += 1;
                }
                Region::Lan => result.lan += 1,
                Region::Loopback => result.loopback += 1,
                _ => result.other += 1,
            }
        }
        result.routes = by_code.into_values().collect();
        result.routes.sort_unstable_by(|a, b| {
            (b.rx + b.tx)
                .cmp(&(a.rx + a.tx))
                .then_with(|| b.sockets.cmp(&a.sockets))
                .then_with(|| a.country.code.cmp(b.country.code))
        });
        result
    }

    pub fn total(&self) -> usize {
        self.mapped + self.lan + self.loopback + self.missing + self.other
    }

    pub fn route(&self, code: &str) -> Option<&Route> {
        self.routes.iter().find(|route| route.country.code == code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint(raw: &str, rate: Option<(u64, u64)>) -> Endpoint {
        Endpoint {
            ip: raw.parse().ok(),
            rate: rate.map(|(rx, tx)| Bytes { rx, tx }),
        }
    }

    #[test]
    fn each_matching_socket_counts_once_and_special_addresses_stay_off_the_map() {
        let summary = Summary::aggregate(vec![
            endpoint("8.8.8.8", Some((12, 0))),
            endpoint("::ffff:8.8.8.8", Some((0, 90))),
            endpoint("8.8.8.8", None),
            endpoint("127.0.0.1", None),
            endpoint("fd01::1", Some((8000, 6000))),
            endpoint("100.64.0.1", None),
            endpoint("203.0.113.4", None),
            endpoint("", None),
        ]);
        assert_eq!(
            (
                summary.total(),
                summary.mapped,
                summary.lan,
                summary.loopback,
                summary.other,
                summary.missing
            ),
            (8, 3, 1, 1, 2, 1)
        );
        let us = summary.route("US").unwrap();
        assert_eq!((us.sockets, us.measured, us.rx, us.tx), (3, 2, 12, 90));
    }

    #[test]
    fn no_motion_without_a_positive_measurement() {
        for rate in [None, Some((0, 0))] {
            let result = Summary::aggregate(vec![endpoint("8.8.8.8", rate)]);
            let route = &result.routes[0];
            assert!(!route.moving());
            assert_eq!(route.measured, usize::from(rate.is_some()));
        }
        let result = Summary::aggregate(vec![
            endpoint("8.8.8.8", Some((u64::MAX, 0))),
            endpoint("8.8.8.8", Some((1, 0))),
        ]);
        assert_eq!(result.routes[0].rx, u128::from(u64::MAX) + 1);
    }
}
