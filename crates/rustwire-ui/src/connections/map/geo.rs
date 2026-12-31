//! Equirectangular world, east-positive longitude and north-positive latitude.
use crate::skin::WorldInk;
use gpui::RenderImage;
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Location {
    pub lon: f32,
    pub lat: f32,
}

impl Location {
    pub fn normalized(self) -> (f32, f32) {
        ((self.lon + 180.) / 360., (90. - self.lat) / 180.)
    }

    pub fn from_map(x: f32, y: f32) -> Self {
        Self {
            lon: x * 360. - 180.,
            lat: 90. - y * 180.,
        }
    }
}

static PLACES: LazyLock<HashMap<&'static str, Location>> = LazyLock::new(|| {
    include_str!("places.tsv")
        .lines()
        .filter_map(|line| {
            let mut columns = line.split('\t');
            let name = columns.next()?;
            let lon = columns.next()?.parse().ok()?;
            let lat = columns.next()?.parse().ok()?;
            Some((name, Location { lon, lat }))
        })
        .collect()
});

pub(super) fn lookup(name: &str) -> Option<Location> {
    PLACES.get(name).copied()
}

// A time zone is a visual origin only. Never request Location Services, an
// external IP, or a route lookup. Unknown zones require a user-set origin.
pub(super) fn system_origin() -> Option<Location> {
    let name = iana_time_zone::get_timezone().ok()?;
    lookup(&name)
}

// US Naval Observatory, "Computing Approximate Solar Coordinates".
// https://aa.usno.navy.mil/faq/sun_approx
// Combine declination and the equation of time with UTC instead of using
// civil time or an assumed fixed 12-hour night.
fn sun(utc: i64) -> Location {
    let days = utc as f64 / 86400. - 10957.5;
    let anomaly = (357.529 + 0.98560028 * days).to_radians();
    let mean = 280.459 + 0.98564736 * days;
    let ecliptic = (mean + 1.915 * anomaly.sin() + 0.020 * (2. * anomaly).sin()).to_radians();
    let tilt = (23.439 - 0.00000036 * days).to_radians();
    let ra = (tilt.cos() * ecliptic.sin())
        .atan2(ecliptic.cos())
        .to_degrees();
    let lat = (tilt.sin() * ecliptic.sin()).asin().to_degrees();
    let lon = (360. - utc.rem_euclid(86400) as f64 / 240. - (mean - ra)).rem_euclid(360.) - 180.;
    Location {
        lon: lon as f32,
        lat: lat as f32,
    }
}

fn smooth(value: f32) -> f32 {
    let t = value.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn color(sine: f32, ink: &WorldInk) -> [u8; 4] {
    // The visual twilight band is centered on the geometric horizon.
    let (a, b, t) = if sine < 0. {
        (ink.night, ink.twilight, smooth((sine + 0.22) / 0.22))
    } else {
        (ink.twilight, ink.day, smooth(sine / 0.16))
    };
    let channel = |i: usize| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8;
    [channel(2), channel(1), channel(0), 255]
}

// A low-frequency layer, separate from the high-resolution coastlines.
// Precompute the longitude term once per column, including at polar night.
pub(super) fn daylight(utc: i64, ink: &WorldInk) -> Arc<RenderImage> {
    const WIDTH: u32 = 720;
    const HEIGHT: u32 = WIDTH / 2;
    let sun = sun(utc);
    let (sin_d, cos_d) = sun.lat.to_radians().sin_cos();
    let columns = (0..WIDTH)
        .map(|x| {
            let lon = (x as f32 + 0.5) * 360. / WIDTH as f32 - 180.;
            cos_d * (lon - sun.lon).to_radians().cos()
        })
        .collect::<Vec<_>>();
    let mut pixels = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    for y in 0..HEIGHT {
        let lat = 90. - (y as f32 + 0.5) * 180. / HEIGHT as f32;
        let (sin_lat, cos_lat) = lat.to_radians().sin_cos();
        let base = sin_lat * sin_d;
        for &term in &columns {
            pixels.extend_from_slice(&color(base + cos_lat * term, ink));
        }
    }
    let image = image::RgbaImage::from_raw(WIDTH, HEIGHT, pixels).unwrap();
    Arc::new(RenderImage::new([image::Frame::new(image)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countries_and_zone_references_share_one_projection() {
        assert_eq!(PLACES.keys().filter(|key| key.len() == 2).count(), 250);
        assert_eq!(PLACES.len(), include_str!("places.tsv").lines().count());
        for p in PLACES.values() {
            let (x, y) = p.normalized();
            assert!((0. ..=1.).contains(&x) && (0. ..=1.).contains(&y));
            let q = Location::from_map(x, y);
            assert!((q.lat - p.lat).abs() < 0.0001 && (q.lon - p.lon).abs() < 0.0001);
        }
        assert!(lookup("Asia/Shanghai").unwrap().lon > 120.);
        assert!(lookup("US").unwrap().lon < -90.);
        assert_eq!(lookup("Etc/Unknown"), None);
    }

    fn at(iso: &str) -> i64 {
        chrono::DateTime::parse_from_rfc3339(iso)
            .unwrap()
            .timestamp()
    }

    #[test]
    fn solar_longitude_wraps_and_declination_tracks_the_seasons() {
        let noon = sun(at("2026-03-20T12:00:00Z"));
        assert!(noon.lat.abs() < 0.3 && noon.lon.abs() < 3.);
        let midnight = sun(at("2026-03-21T00:00:00Z"));
        assert!(midnight.lon.abs() > 177.);
        let summer = sun(at("2026-06-21T12:00:00Z"));
        let winter = sun(at("2026-12-21T12:00:00Z"));
        assert!((summer.lat - 23.44).abs() < 0.1);
        assert!((winter.lat + 23.44).abs() < 0.1);
        assert!(summer.lon.abs() < 1. && winter.lon.abs() < 1.);
    }

    #[test]
    fn winter_polar_night_and_dateline_have_no_projection_seam() {
        let ink = WorldInk::new(true);
        let frame = daylight(at("2026-12-21T12:00:00Z"), &ink);
        let data = frame.as_bytes(0).unwrap();
        let rows = data.as_chunks::<{ 720 * 4 }>().0;
        for x in [0, 128, 360, 719] {
            assert_eq!(rows[0][4 * x..4 * x + 4], color(-1., &ink));
            assert_eq!(rows[359][4 * x..4 * x + 4], color(1., &ink));
        }
        for row in rows {
            assert!(
                row[..4]
                    .iter()
                    .zip(&row[row.len() - 4..])
                    .all(|(a, b)| a.abs_diff(*b) <= 3)
            );
        }
    }
}
