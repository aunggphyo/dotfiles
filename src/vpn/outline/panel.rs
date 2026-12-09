use super::backend::State;
use crate::vpn::dashboard::{ConnectionView, ProviderView};
use std::time::SystemTime;

pub fn render(view: &ProviderView, state: &State, session: Option<SystemTime>) {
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
        cancellable: *state == State::Connecting,
        elapsed: session.and_then(|s| s.elapsed().ok()),
    });
}
