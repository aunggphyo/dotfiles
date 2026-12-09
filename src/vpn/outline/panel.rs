use super::backend::State;
use crate::vpn::dashboard::{ConnectionView, ProviderView};

pub fn render(view: &ProviderView, state: &State) {
    let (status, detail, button_label, class, action) = match state {
        State::Disconnected => (
            "Disconnected",
            "Tunnel inactive · Click to connect",
            "CONNECT",
            "disconnected",
            "Connect Outline",
        ),
        State::Connecting => (
            "Connecting…",
            "Establishing tunnel · Click to cancel",
            "CANCEL",
            "connecting",
            "Cancel Outline connection",
        ),
        State::Connected => (
            "Connected",
            "Traffic routed via Shadowsocks",
            "DISCONNECT",
            "connected",
            "Disconnect Outline",
        ),
        State::Disconnecting => (
            "Disconnecting…",
            "Restoring routes and firewall",
            "WAIT",
            "connecting",
            "Disconnecting Outline",
        ),
        State::Error(_) => (
            "Needs attention",
            state.label(),
            "RETRY",
            "unknown",
            "Retry Outline",
        ),
    };
    view.set_connection(ConnectionView {
        status,
        detail,
        button_label,
        class,
        action,
        enabled: *state != State::Disconnecting,
        transitioning: matches!(state, State::Connecting | State::Disconnecting),
    });
}
