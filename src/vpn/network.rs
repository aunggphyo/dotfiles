//! The session service owns this state. Views can only read the current result.
use super::ip::PublicIp;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Outline,
    Express,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Phase {
    Down,
    Up(String),
    Connecting,
    Disconnecting,
    Unknown,
}

pub enum Event {
    Startup,
    Cancelled,
    Wifi(Vec<String>),
    WifiChanging,
    Vpn(Provider, Phase),
}
#[derive(Default)]
struct ProviderState {
    phase: Option<Phase>,
    last_stable: Option<Phase>,
}

#[derive(Default)]
pub struct NetworkStateManager {
    wifi: Option<Vec<String>>,
    wifi_changing: bool,
    outline: ProviderState,
    express: ProviderState,
    generation: u64,
    pending: bool,
    in_flight: Option<u64>,
    verified: Option<u64>,
    last_success: Option<PublicIp>,
    error: Option<String>,
    started: bool,
}

impl NetworkStateManager {
    pub fn observe(&mut self, event: Event) {
        match event {
            Event::Startup if !self.started => {
                self.started = true;
                self.pending = true;
            }
            Event::Startup => return,
            Event::Cancelled => self.pending = true,
            Event::WifiChanging => {
                if self.wifi_changing {
                    return;
                }
                self.wifi_changing = true;
            }
            Event::Wifi(ids) => {
                self.wifi_changing = false;
                let previous = self.wifi.replace(ids);
                if previous.is_none() || previous == self.wifi {
                    return;
                }
                self.pending = true;
            }
            Event::Vpn(provider, next) => {
                let state = match provider {
                    Provider::Outline => &mut self.outline,
                    Provider::Express => &mut self.express,
                };
                let previous = state.phase.replace(next.clone());
                if previous.as_ref() == Some(&next) {
                    return;
                }
                match next {
                    Phase::Down | Phase::Up(_) => {
                        let changed = state.last_stable.as_ref().map_or(
                            self.started
                                && previous == Some(Phase::Unknown)
                                && matches!(next, Phase::Up(_)),
                            |old| old != &next,
                        );
                        let completed = previous == Some(Phase::Disconnecting)
                            && next == Phase::Down
                            || previous == Some(Phase::Connecting) && matches!(next, Phase::Up(_));
                        state.last_stable = Some(next);
                        if changed || completed {
                            self.pending = true;
                        } else if !self.pending {
                            return;
                        }
                    }
                    Phase::Connecting | Phase::Disconnecting => {}
                    Phase::Unknown => {
                        // A failed attempt is not a successful network event.
                        if !matches!(
                            previous,
                            Some(Phase::Up(_) | Phase::Connecting | Phase::Disconnecting)
                        ) {
                            return;
                        }
                    }
                }
            }
        }
        // Invalidate older responses immediately. Only a qualifying event
        // queues a replacement; a failed VPN attempt cannot cause a retry.
        self.generation += 1;
        self.error = None;
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn current(&self) -> Option<&PublicIp> {
        self.verified
            .filter(|g| *g == self.generation)
            .and(self.last_success.as_ref())
    }
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    pub fn message(&self) -> &'static str {
        if self.pending || self.in_flight.is_some() {
            "Checking…"
        } else {
            "Unavailable"
        }
    }
    pub fn ticket(&self) -> Option<u64> {
        let settling = [&self.outline, &self.express]
            .iter()
            .any(|s| matches!(s.phase, Some(Phase::Connecting | Phase::Disconnecting)));
        (self.started
            && self.express.phase.is_some()
            && !self.wifi_changing
            && self.pending
            && !settling
            && self.in_flight.is_none())
        .then_some(self.generation)
    }
    pub fn begin(&mut self, ticket: u64) -> Option<bool> {
        if self.ticket() != Some(ticket) {
            return None;
        }
        self.pending = false;
        self.in_flight = Some(ticket);
        Some(matches!(self.outline.phase, Some(Phase::Up(_))))
    }
    pub fn finish(&mut self, ticket: u64, result: Result<PublicIp, String>) {
        if self.in_flight != Some(ticket) {
            return;
        }
        self.in_flight = None;
        if ticket == self.generation {
            match result {
                Ok(ip) => {
                    self.last_success = Some(ip);
                    self.verified = Some(ticket);
                }
                Err(e) => self.error = Some(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn response(ip: &str) -> PublicIp {
        serde_json::from_value(serde_json::json!({"ip":ip,"country_iso":"GB","asn_org":"Example"}))
            .unwrap()
    }
    // A mock response at the exact dispatch boundary used by the async service.
    fn settle(network: &mut NetworkStateManager) -> usize {
        let Some(ticket) = network.ticket() else {
            return 0;
        };
        assert!(network.begin(ticket).is_some());
        assert!(network.begin(ticket).is_none());
        network.finish(ticket, Ok(response("192.0.2.1")));
        assert!(network.ticket().is_none());
        1
    }
    fn startup() -> NetworkStateManager {
        let mut network = NetworkStateManager::default();
        network.observe(Event::Startup);
        network.observe(Event::Wifi(vec![]));
        network.observe(Event::Vpn(Provider::Express, Phase::Down));
        network.observe(Event::Vpn(Provider::Outline, Phase::Down));
        assert_eq!(settle(&mut network), 1);
        network
    }

    #[test]
    fn one_lookup_per_settled_network_event_for_either_provider() {
        for provider in [Provider::Express, Provider::Outline] {
            let mut network = startup();
            for (phase, calls) in [
                (Phase::Connecting, 0),
                (Phase::Up("session".into()), 1),
                (Phase::Up("session".into()), 0),
                (Phase::Disconnecting, 0),
                (Phase::Down, 1),
                (Phase::Connecting, 0),
                (Phase::Disconnecting, 0),
            ] {
                network.observe(Event::Vpn(provider, phase));
                assert_eq!(settle(&mut network), calls);
            }
            network.observe(Event::Vpn(provider, Phase::Down));
            network.observe(Event::Cancelled);
            assert_eq!(settle(&mut network), 1);
            for (wifi, calls) in [
                (vec!["wifi".into()], 1),
                (vec!["wifi".into()], 0),
                (vec![], 1),
            ] {
                network.observe(Event::Wifi(wifi));
                assert_eq!(settle(&mut network), calls);
            }
        }
    }

    #[test]
    fn overlapping_events_reject_stale_responses_and_debounce_tickets() {
        let mut network = startup();
        network.observe(Event::Wifi(vec!["a".into()]));
        let obsolete = network.ticket().unwrap();
        network.observe(Event::Wifi(vec!["b".into()]));
        assert_eq!(network.begin(obsolete), None);
        let in_flight = network.ticket().unwrap();
        assert_eq!(network.begin(in_flight), Some(false));
        network.observe(Event::Vpn(Provider::Outline, Phase::Connecting));
        network.observe(Event::Wifi(vec![]));
        network.observe(Event::Vpn(Provider::Outline, Phase::Up("new".into())));
        assert_eq!(network.ticket(), None);
        network.finish(in_flight, Ok(response("203.0.113.1")));
        assert!(network.current().is_none());
        assert_eq!(
            network.last_success.as_ref().unwrap().ip.to_string(),
            "192.0.2.1"
        );
        let current = network.ticket().unwrap();
        assert_eq!(network.begin(current), Some(true));
        network.finish(current, Err("timeout".into()));
        assert_eq!(network.message(), "Unavailable");
        assert_eq!(network.error(), Some("timeout"));
        assert!(network.current().is_none());
        assert!(network.last_success.is_some());
        assert_eq!(settle(&mut network), 0);
    }
    #[test]
    fn failed_connection_and_unchanged_status_do_not_fetch() {
        let mut network = startup();
        network.observe(Event::Vpn(Provider::Express, Phase::Connecting));
        network.observe(Event::Vpn(Provider::Express, Phase::Unknown));
        network.observe(Event::Vpn(Provider::Express, Phase::Down));
        assert_eq!(settle(&mut network), 0);
        assert!(network.current().is_none());
    }
}
