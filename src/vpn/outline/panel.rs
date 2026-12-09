use super::backend::State;
use crate::vpn::dashboard::{ConnectionView, ProviderView};

pub fn render(view: &ProviderView, state: &State) {
    let (class, action) = match state {
        State::Disconnected => ("disconnected", "Connect Outline"),
        State::Connecting => ("connecting", "Cancel Outline connection"),
        State::Connected => ("connected", "Disconnect Outline"),
        State::Disconnecting => ("connecting", "Disconnecting Outline"),
        State::Error(_) => ("unknown", "Retry Outline"),
    };
    view.set_connection(ConnectionView {
        status: state.label(),
        class,
        action,
        enabled: *state != State::Disconnecting,
        transitioning: matches!(state, State::Connecting | State::Disconnecting),
    });
}
