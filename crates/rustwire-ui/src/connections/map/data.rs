use super::geo::{self, Location};
use crate::regions::{Country, Region};
use rustwire_collector::connections::{Connection, Snapshot, SocketState};
use rustwire_core::Bytes;
use std::{collections::HashMap, net::IpAddr, sync::Arc};

/// Group only confirmed addresses with their measured rates.
struct Endpoint {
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
    pub members: Vec<usize>,
    pub measured: usize,
    pub median_rtt_us: Option<u32>,
    // Sum up to an entire snapshot of u64 rates without wrapping.
    pub rx: u128,
    pub tx: u128,
}

impl Route {
    pub fn sockets(&self) -> usize {
        self.members.len()
    }

    pub fn moving(&self) -> bool {
        self.rx > 0 || self.tx > 0
    }
}

fn median(mut samples: Vec<u32>) -> Option<u32> {
    if samples.is_empty() {
        return None;
    }
    samples.sort_unstable();
    let n = samples.len();
    Some(samples[(n - 1) / 2].midpoint(samples[n / 2]))
}

#[derive(Default)]
pub(super) struct Summary {
    // Indices are always resolved against this same immutable snapshot.
    // Never look up a popup row in a newer, possibly reordered table.
    pub table: Arc<Snapshot>,
    pub routes: Vec<Route>,
    pub mapped: usize,
    pub lan: usize,
    pub loopback: usize,
    pub missing: usize,
    pub other: usize,
}

impl Summary {
    pub fn from_rows(table: Arc<Snapshot>, matching: Vec<usize>) -> Self {
        let mut summary = Self::group(
            matching
                .into_iter()
                .map(|index| (index, Endpoint::from(&table.rows[index]))),
        );
        for route in &mut summary.routes {
            // One vote per measured TCP socket, independent of byte counts.
            route.median_rtt_us = median(
                route
                    .members
                    .iter()
                    .filter_map(|&i| table.rows[i].tcp_rtt_us())
                    .collect(),
            );
            route.members.sort_unstable_by(|&a, &b| {
                let a = &table.rows[a];
                let b = &table.rows[b];
                // Keep order stable while counters fluctuate under the pointer.
                a.app_name()
                    .cmp(b.app_name())
                    .then_with(|| a.key.remote.cmp(&b.key.remote))
                    .then_with(|| a.key.pid.cmp(&b.key.pid))
                    .then_with(|| a.key.protocol.cmp(&b.key.protocol))
                    .then_with(|| a.key.local.cmp(&b.key.local))
            });
        }
        summary.table = table;
        summary
    }

    #[cfg(test)]
    fn aggregate(filtered: Vec<Endpoint>) -> Self {
        Self::group(filtered.into_iter().enumerate())
    }

    fn group(filtered: impl Iterator<Item = (usize, Endpoint)>) -> Self {
        let mut result = Summary::default();
        let mut regions = HashMap::new();
        let mut by_code = HashMap::new();
        for (index, Endpoint { ip, rate }) in filtered {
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
                        members: Vec::new(),
                        measured: 0,
                        median_rtt_us: None,
                        rx: 0,
                        tx: 0,
                    });
                    route.members.push(index);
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
                .then_with(|| b.sockets().cmp(&a.sockets()))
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

    #[test]
    fn median_handles_unmeasured_even_and_extreme_samples() {
        assert_eq!(median(vec![]), None);
        assert_eq!(median(vec![28_000]), Some(28_000));
        assert_eq!(median(vec![283_000, 28_000, 126_000]), Some(126_000));
        assert_eq!(median(vec![120_000, 30_000]), Some(75_000));
        assert_eq!(median(vec![u32::MAX - 3, u32::MAX - 1]), Some(u32::MAX - 2));
    }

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
        assert_eq!((us.sockets(), us.measured, us.rx, us.tx), (3, 2, 12, 90));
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
