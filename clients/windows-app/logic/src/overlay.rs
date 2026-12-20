//! Where the on-screen companion draws. Capture and input use physical pixels
//! on the whole virtual desktop; each monitor's overlay window thinks in CSS
//! pixels of its own scale, so a point is converted per monitor (this is what
//! keeps it exact on a 150 % laptop beside a 100 % monitor).

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Monitor {
    /// Top-left on the virtual desktop and size, physical pixels.
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    /// 1.0, 1.25, 1.5, 2.0 …
    pub scale: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Located {
    pub monitor: usize,
    /// CSS pixels inside that monitor's overlay window.
    pub x: f64,
    pub y: f64,
}

/// The monitor holding the global physical point, and the point in its CSS pixels.
pub fn locate(x: f64, y: f64, monitors: &[Monitor]) -> Option<Located> {
    monitors.iter().enumerate().find_map(|(i, m)| {
        let (mx, my) = (m.x as f64, m.y as f64);
        let inside = x >= mx && y >= my && x < mx + m.w as f64 && y < my + m.h as f64;
        inside.then(|| Located {
            monitor: i,
            x: (x - mx) / m.scale,
            y: (y - my) / m.scale,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAPTOP: Monitor = Monitor {
        x: 0,
        y: 0,
        w: 2880,
        h: 1800,
        scale: 1.5,
    };
    const SIDE: Monitor = Monitor {
        x: 2880,
        y: -200,
        w: 1920,
        h: 1080,
        scale: 1.0,
    };
    const LEFT: Monitor = Monitor {
        x: -1920,
        y: 0,
        w: 1920,
        h: 1080,
        scale: 1.0,
    };

    #[test]
    fn scales_per_monitor() {
        let l = locate(1440.0, 900.0, &[LAPTOP, SIDE]).unwrap();
        assert_eq!((l.monitor, l.x, l.y), (0, 960.0, 600.0));
        let l = locate(2980.0, 100.0, &[LAPTOP, SIDE]).unwrap();
        assert_eq!((l.monitor, l.x, l.y), (1, 100.0, 300.0));
    }

    #[test]
    fn monitors_left_of_the_primary_have_negative_origins() {
        let l = locate(-1000.0, 500.0, &[LAPTOP, LEFT]).unwrap();
        assert_eq!((l.monitor, l.x, l.y), (1, 920.0, 500.0));
    }

    #[test]
    fn a_point_off_every_screen_is_not_drawn() {
        assert!(locate(9000.0, 9000.0, &[LAPTOP]).is_none());
        assert!(
            locate(2880.0, 0.0, &[LAPTOP]).is_none(),
            "the right edge belongs to the next monitor"
        );
    }
}
