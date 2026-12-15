//! 坐标空间换算。
//!
//! 为什么需要它：驱动给的截图可能被降采样（DSH 的 `screenshotRequestTarget`），
//! 而点击吃的是**原生**坐标。中间不做换算，模型看着 1568px 宽的图算出来的
//! 坐标点下去会系统性偏移。DSH 为此专门保留了"请求图"的尺寸元数据；
//! 这里把同一条规则落成一个纯函数。

use crate::types::Point;

/// 一张图相对原生坐标空间的缩放关系。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Scale {
    /// 图宽 / 原生宽。
    pub x: f64,
    /// 图高 / 原生高。
    pub y: f64,
}

impl Scale {
    pub const IDENTITY: Scale = Scale { x: 1.0, y: 1.0 };

    pub fn new(image: (u32, u32), native: (u32, u32)) -> Self {
        if native.0 == 0 || native.1 == 0 {
            return Scale::IDENTITY;
        }
        Scale {
            x: f64::from(image.0) / f64::from(native.0),
            y: f64::from(image.1) / f64::from(native.1),
        }
    }
}

/// 图上的点 → 原生空间的点。四舍五入而不是截断：截断会整体偏左上半像素，
/// 在密集的工具栏上刚好把点击推到隔壁按钮。
pub fn image_to_native(p: Point, scale: Scale) -> Point {
    let f = |v: i32, s: f64| -> i32 {
        if s <= 0.0 {
            return v;
        }
        (f64::from(v) / s).round() as i32
    };
    Point {
        x: f(p.x, scale.x),
        y: f(p.y, scale.y),
    }
}

/// 原生空间的点 → 图上的点。
pub fn native_to_image(p: Point, scale: Scale) -> Point {
    Point {
        x: (f64::from(p.x) * scale.x).round() as i32,
        y: (f64::from(p.y) * scale.y).round() as i32,
    }
}

/// `relative: true` 时，x/y 是 0–999 的相对值，按 DSH 的规则夹取后再落到窗口内。
pub fn relative_to_window(rx: i32, ry: i32, width: i32, height: i32) -> Point {
    let rx = rx.clamp(0, 999);
    let ry = ry.clamp(0, 999);
    if width <= 0 || height <= 0 {
        return Point { x: 0, y: 0 };
    }
    Point {
        x: (rx as f64 / 999.0 * f64::from(width - 1)).round() as i32,
        y: (ry as f64 / 999.0 * f64::from(height - 1)).round() as i32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_round_trips() {
        let p = Point { x: 640, y: 360 };
        assert_eq!(image_to_native(p, Scale::IDENTITY), p);
        assert_eq!(native_to_image(p, Scale::IDENTITY), p);
    }

    #[test]
    fn half_scale_doubles_coordinates() {
        let s = Scale::new((1280, 720), (2560, 1440));
        assert_eq!(
            image_to_native(Point { x: 100, y: 50 }, s),
            Point { x: 200, y: 100 }
        );
        assert_eq!(
            native_to_image(Point { x: 200, y: 100 }, s),
            Point { x: 100, y: 50 }
        );
    }

    #[test]
    fn zero_native_space_degrades_to_identity_instead_of_nan() {
        let s = Scale::new((100, 100), (0, 0));
        assert_eq!(s, Scale::IDENTITY);
        assert_eq!(
            image_to_native(Point { x: 7, y: 7 }, s),
            Point { x: 7, y: 7 }
        );
    }

    #[test]
    fn relative_999_is_bottom_right_corner() {
        assert_eq!(relative_to_window(0, 0, 800, 600), Point { x: 0, y: 0 });
        assert_eq!(
            relative_to_window(999, 999, 800, 600),
            Point { x: 799, y: 599 }
        );
        assert_eq!(
            relative_to_window(500, 500, 800, 600),
            Point { x: 400, y: 300 }
        );
        // 越界夹取，不是环绕
        assert_eq!(
            relative_to_window(-5, 5000, 800, 600),
            Point { x: 0, y: 599 }
        );
    }
}
