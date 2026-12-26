//! Waybar menu geometry in output-local logical pixels. The pointer selects
//! the output and bar, never the horizontal position of a right-side menu.
use crate::common::{Result, fail};
use serde_json::Value;

pub(crate) const GAP: i32 = 8;
pub(crate) const INSET: i32 = 8;
pub(crate) const BATTERY_WIDTH: i32 = 290;
pub(crate) const CONNECTIVITY_WIDTH: i32 = 330;

pub(crate) struct Placement {
    pub screen: String,
    pub width: i32,
    pub height: i32,
    pub distance: i32,
    pub bottom: bool,
}

impl Placement {
    pub fn grid_margins(&self, width: i32, height: i32) -> [i32; 4] {
        let opposite = (self.height - height - self.distance).max(INSET);
        let (top, bottom) = if self.bottom {
            (opposite, self.distance)
        } else {
            (self.distance, opposite)
        };
        [self.left(width), INSET, top, bottom]
    }

    // Quickshell's existing IPC takes a left coordinate.
    pub fn left(&self, width: i32) -> i32 {
        (self.width - width - INSET).max(INSET)
    }
}

fn number(v: &Value, key: &str) -> Result<f64> {
    v[key]
        .as_f64()
        .ok_or_else(|| format!("Missing numeric {key}").into())
}
pub(crate) fn placement(monitors: &Value, cursor: &Value, layers: &Value) -> Result<Placement> {
    let (cx, cy) = (number(cursor, "x")?, number(cursor, "y")?);
    for m in monitors.as_array().ok_or("Invalid monitor list")? {
        let (x, y, scale) = (number(m, "x")?, number(m, "y")?, number(m, "scale")?);
        if scale <= 0.0 {
            return fail("Invalid monitor scale");
        }
        let (mut w, mut h) = (number(m, "width")?, number(m, "height")?);
        if m["transform"].as_i64().unwrap_or(0) % 2 != 0 {
            std::mem::swap(&mut w, &mut h);
        }
        if cx < x || cx >= x + w / scale || cy < y || cy >= y + h / scale {
            continue;
        }
        let name = m["name"].as_str().ok_or("Missing monitor name")?;
        let monitor_h = h / scale;
        let bar = layers[name]["levels"]
            .as_object()
            .into_iter()
            .flat_map(|o| o.values())
            .filter_map(Value::as_array)
            .flatten()
            .filter(|b| {
                b["namespace"] == "waybar"
                    && b["w"].as_f64().unwrap_or(0.) > b["h"].as_f64().unwrap_or(0.)
            })
            .filter_map(|b| Some((b["y"].as_f64()?, b["h"].as_f64()?)))
            .min_by(|(a, ah), (b, bh)| {
                (a + ah / 2. - cy)
                    .abs()
                    .total_cmp(&(b + bh / 2. - cy).abs())
            })
            .ok_or("No horizontal Waybar found on the clicked monitor")?;
        let bottom = bar.0 + bar.1 / 2. >= y + monitor_h / 2.;
        let distance = if bottom {
            y + monitor_h - bar.0
        } else {
            bar.0 - y + bar.1
        };
        return Ok(Placement {
            screen: name.into(),
            width: (w / scale).round() as i32,
            height: monitor_h.round() as i32,
            distance: distance.round() as i32 + GAP,
            bottom,
        });
    }
    fail("No monitor under the pointer")
}

#[cfg(test)]
mod placement_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn quick_settings_placement_respects_monitor_origin_rotation_scale_and_gap() {
        let monitors = json!([
            {"name":"left", "x":-1920, "y":100, "width":1920, "height":1080, "scale":1.0},
            {"name":"rotated", "x":0, "y":-200, "width":1200, "height":1920, "scale":1.5, "transform":1}
        ]);
        let layers = json!({
            "left":{"levels":{"2":[{"namespace":"waybar", "x":-1914, "y":103,"w":1908,"h":35}]}},
            "rotated":{"levels":{"2":[{"namespace":"waybar", "x":6, "y":-197,"w":1268,"h":35}]}}
        });
        for (x, y, screen, width) in [
            (-1900, 110, "left", 1920),
            (-20, 110, "left", 1920),
            (1270, -180, "rotated", 1280),
        ] {
            let p = placement(&monitors, &json!({"x":x,"y":y}), &layers).unwrap();
            assert_eq!(
                (p.screen.as_str(), p.distance, p.bottom),
                (screen, 46, false)
            );
            for menu in [CONNECTIVITY_WIDTH, BATTERY_WIDTH, 350, 380, 640] {
                assert_eq!(p.left(menu) + menu, width - 8);
            }
        }
        assert!(placement(&monitors, &json!({"x":2000,"y":2000}), &layers).is_err());
    }

    #[test]
    fn bottom_bar_on_fractionally_scaled_output() {
        let monitors = json!([{"name":"panel","x":0,"y":0,"width":1920,"height":1200,"scale":1.2}]);
        let layers =
            json!({"panel":{"levels":{"2":[{"namespace":"waybar","y":960,"w":1588,"h":37}]}}});
        let p = placement(&monitors, &json!({"x":1210,"y":970}), &layers).unwrap();
        assert_eq!(p.grid_margins(640, 360), [952, 8, 592, 48]);
        assert_eq!(
            (p.width, p.height, p.distance, p.bottom),
            (1600, 1000, 48, true)
        );
    }
}
