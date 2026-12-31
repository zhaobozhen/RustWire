use crate::Bytes;
use std::net::SocketAddr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i64)]
pub enum TrafficKind {
    External = 1,
    Loopback = 2,
    Unknown = 3,
}

impl TrafficKind {
    pub const ALL: [Self; 3] = [Self::External, Self::Loopback, Self::Unknown];

    pub fn label(self) -> &'static str {
        match self {
            Self::External => "外部连接",
            Self::Loopback => "本机回环",
            Self::Unknown => "远端未知",
        }
    }

    pub fn identify(local: SocketAddr, remote: Option<SocketAddr>) -> Self {
        if local.ip().to_canonical().is_loopback()
            || remote.is_some_and(|peer| peer.ip().to_canonical().is_loopback())
        {
            Self::Loopback
        } else if remote.is_some_and(|peer| !peer.ip().is_unspecified()) {
            Self::External
        } else {
            Self::Unknown
        }
    }
}

#[derive(Clone, Debug)]
pub struct Delta {
    pub path: String,
    pub kind: TrafficKind,
    pub peer: Option<SocketAddr>,
    pub protocol: u8,
    pub bytes: Bytes,
}

#[derive(Clone, Debug)]
pub struct ObservationInterval {
    pub start_us: i64,
    pub end_us: i64,
    pub elapsed_us: i64,
    pub deltas: Vec<Delta>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_and_unknown_peers_are_not_external() {
        let any = "0.0.0.0:333".parse().unwrap();
        assert_eq!(TrafficKind::identify(any, None), TrafficKind::Unknown);
        for address in ["127.0.0.1:80", "[::1]:80", "[::ffff:127.0.0.1]:80"] {
            let peer = address.parse().unwrap();
            assert_eq!(
                TrafficKind::identify(any, Some(peer)),
                TrafficKind::Loopback
            );
            assert_eq!(TrafficKind::identify(peer, None), TrafficKind::Loopback);
        }
        assert_eq!(
            TrafficKind::identify(any, Some("192.0.2.12:443".parse().unwrap())),
            TrafficKind::External
        );
    }
}
