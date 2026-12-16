//! Reading order for the Overview grid and its projection in Waybar.
//! Workspace tiles flow left to right, top to bottom. Compare window
//! coordinates inside each workspace, independently of stacking and focus.

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) struct WindowOrder {
    outside_grid: bool,
    pub(crate) workspace: i64,
    y: i64,
    x: i64,
    stable_id: u64,
}

impl WindowOrder {
    pub(crate) fn new(workspace: i64, x: i64, y: i64, stable_id: &str, address: &str) -> Self {
        Self {
            outside_grid: workspace <= 0,
            workspace,
            y,
            x,
            stable_id: u64::from_str_radix(stable_id, 16).unwrap_or_else(|_| {
                u64::from_str_radix(address.trim_start_matches("0x"), 16).unwrap_or(0)
            }),
        }
    }
}
