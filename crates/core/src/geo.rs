//! Distances. Good enough for "how far is it to walk", not for navigation.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub lat: f64,
    pub lon: f64,
}

/// Great-circle distance in kilometres.
pub fn distance_km(a: Point, b: Point) -> f64 {
    let (la, lb) = (a.lat.to_radians(), b.lat.to_radians());
    let (dla, dlo) = (lb - la, (b.lon - a.lon).to_radians());
    let h = (dla / 2.0).sin().powi(2) + la.cos() * lb.cos() * (dlo / 2.0).sin().powi(2);
    6371.0 * 2.0 * h.sqrt().asin()
}

/// Minutes on foot: 4.8 km/h along streets that are a third longer than the straight line.
pub fn walking_minutes(km: f64) -> i64 {
    (km * 1.3 / 4.8 * 60.0).round().max(1.0) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wuppertal_to_cologne() {
        let w = Point {
            lat: 51.2562,
            lon: 7.1508,
        };
        let c = Point {
            lat: 50.9413,
            lon: 6.9583,
        };
        assert!((distance_km(w, c) - 37.5).abs() < 1.0);
    }
}
