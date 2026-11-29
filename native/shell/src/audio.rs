//! Volume policy shared by the taskbar and Quick Settings. The host supplies the user's allowed maximum.
use serde_json::Value;

pub fn limit(state: &Value) -> f64 {
    state["maxVolume"].as_f64().filter(|n| n.is_finite() && *n >= 100.0 && *n <= 1000.0).unwrap_or(100.0).floor()
}

/// Keep an already amplified value visible even if amplification was disabled elsewhere meanwhile.
pub fn display_limit(state: &Value) -> f64 {
    limit(state).max(state["volume"].as_f64().filter(|n| n.is_finite()).unwrap_or(0.0).clamp(0.0, 1000.0).ceil())
}

/// Increasing an existing out-of-policy volume must never turn into a request to make it quieter.
pub fn stepped(state: &Value, delta: f64) -> Option<f64> {
    let current = state["volume"].as_f64().filter(|n| n.is_finite())?.round();
    if !delta.is_finite() || delta == 0.0 || (delta > 0.0 && current >= limit(state)) {
        return None;
    }
    let next = (current + delta).round().clamp(0.0, limit(state));
    (next != current).then_some(next)
}

pub fn slider_value(state: &Value, value: f64) -> Option<f64> {
    if !value.is_finite() || (value > limit(state) && state["volume"].as_f64().is_some_and(|v| v > limit(state) && value >= v)) {
        return None;
    }
    Some(value.round().clamp(0.0, limit(state)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn amplified_volume_moves_in_the_requested_direction() {
        let amplified = json!({"volume": 140, "maxVolume": 153.08});
        assert_eq!(stepped(&amplified, 2.0), Some(142.0));
        assert_eq!(stepped(&amplified, -2.0), Some(138.0));
        assert_eq!(stepped(&amplified, 50.0), Some(153.0));
        assert_eq!(stepped(&json!({"volume": 153, "maxVolume": 153.08}), 2.0), None);
        assert_eq!(stepped(&json!({"volume": 100, "maxVolume": 100}), 2.0), None);
        assert_eq!(stepped(&json!({"volume": 50}), 2.0), Some(52.0));
    }

    #[test]
    fn an_external_limit_change_does_not_make_an_up_scroll_decrease_volume() {
        let above = json!({"volume": 140, "maxVolume": 100});
        assert_eq!(display_limit(&above), 140.0);
        assert_eq!(stepped(&above, 2.0), None);
        assert_eq!(slider_value(&above, 142.0), None);
        assert_eq!(slider_value(&above, 120.0), Some(100.0));
        assert_eq!(slider_value(&above, 80.0), Some(80.0));
        assert_eq!(slider_value(&json!({"volume": 140, "maxVolume": 153.08}), 142.0), Some(142.0));
        assert_eq!(stepped(&above, -2.0), Some(100.0));
        assert_eq!(limit(&json!({"maxVolume": -1})), 100.0);
        assert_eq!(limit(&json!({"maxVolume": 100000})), 100.0);
    }
}
