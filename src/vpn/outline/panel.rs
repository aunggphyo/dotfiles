use super::backend::State;
use crate::vpn::dashboard::{ConnectionView, ProviderView, VpnInfoCard};

pub fn render(view: &ProviderView, info: &VpnInfoCard, state: &State) {
    let (status, detail, button_label, class, action, show_detail) = match state {
        State::Disconnected => (
            "Disconnected",
            "",
            "CONNECT",
            "disconnected",
            "Connect Outline",
            false,
        ),
        State::Connecting => (
            "Connecting…",
            "",
            "CANCEL",
            "connecting",
            "Cancel Outline connection",
            false,
        ),
        State::Connected => (
            "Connected",
            "",
            "DISCONNECT",
            "connected",
            "Disconnect Outline",
            false,
        ),
        State::Disconnecting => (
            "Disconnecting…",
            "",
            "WAIT",
            "connecting",
            "Disconnecting Outline",
            false,
        ),
        State::Error(_) => (
            "Needs attention",
            state.label(),
            "RETRY",
            "unknown",
            "Retry Outline",
            true,
        ),
    };
    view.set_connection(ConnectionView {
        detail,
        button_label,
        class,
        action,
        enabled: *state != State::Disconnecting,
        transitioning: matches!(state, State::Connecting | State::Disconnecting),
        show_detail,
    });
    info.set_status(status, class, show_detail.then_some(detail));
}
