use super::{
    express::{backend::Connection, state::VpnManager},
    network::Provider,
    outline::backend as outline,
};
use gtk4::glib;
use std::{rc::Rc, time::Duration};

pub fn operate_selected(
    c: &Rc<VpnManager>,
    selected: Provider,
    cancel: bool,
    report: impl Fn(&str) + 'static,
) {
    if c.switching.get() {
        return;
    }
    let state = outline::status().unwrap_or_else(|e| outline::State::Error(e.to_string()));
    let express = c.model.borrow().connection;
    if selected == Provider::Outline {
        match &state {
            outline::State::Connecting => {
                if let Err(e) = outline::cancel() {
                    report(&e.to_string());
                }
                return;
            }
            outline::State::Disconnecting => return,
            outline::State::Connected if !cancel => {
                if let Err(e) = outline::disconnect() {
                    report(&e.to_string());
                }
                return;
            }
            outline::State::Connected => return,
            outline::State::Disconnected | outline::State::Error(_) => {}
        }
        if cancel {
            return;
        }
        if express != Connection::Disconnected {
            switch_provider(c.clone(), report, Provider::Outline);
        } else if let Err(e) = if matches!(state, outline::State::Error(_)) {
            outline::toggle()
        } else {
            outline::connect()
        } {
            report(&e.to_string());
        }
    } else {
        if c.can_cancel() {
            c.cancel();
            return;
        }
        if matches!(
            express,
            Connection::Disconnecting | Connection::Reconnecting | Connection::Connecting
        ) {
            return;
        }
        if matches!(express, Connection::Connected | Connection::Interrupted) {
            if !cancel {
                c.operate(None);
            }
            return;
        }
        if cancel || express != Connection::Disconnected {
            return;
        }
        if state != outline::State::Disconnected {
            switch_provider(c.clone(), report, Provider::Express);
        } else {
            c.operate(None);
        }
    }
}

fn switch_provider(c: Rc<VpnManager>, report: impl Fn(&str) + 'static, target: Provider) {
    if c.switching.replace(true) {
        return;
    }
    glib::MainContext::default().spawn_local(async move {
        let result = async {
            if c.model.borrow().connection == Connection::Unknown {
                c.refresh();
                wait_until(|| c.model.borrow().connection != Connection::Unknown).await?;
            }
            match target {
                Provider::Outline => {
                    match outline::status().map_err(|e| e.to_string())? {
                        outline::State::Connecting => {
                            outline::cancel().map_err(|e| e.to_string())?
                        }
                        outline::State::Connected | outline::State::Error(_) => {
                            outline::disconnect().map_err(|e| e.to_string())?
                        }
                        outline::State::Disconnecting | outline::State::Disconnected => {}
                    }
                    wait_until(|| {
                        outline::status().is_ok_and(|s| s == outline::State::Disconnected)
                    })
                    .await?;
                    if c.can_cancel() {
                        c.cancel();
                    } else if c.model.borrow().connection != Connection::Disconnected {
                        c.operate(None);
                    }
                    wait_until(|| {
                        c.model.borrow().connection == Connection::Disconnected && !c.busy.get()
                    })
                    .await?;
                    outline::connect().map_err(|e| e.to_string())
                }
                Provider::Express => {
                    let state = c.model.borrow().connection;
                    if c.can_cancel() {
                        c.cancel();
                    } else if state != Connection::Disconnected {
                        c.operate(None);
                    }
                    wait_until(|| {
                        c.model.borrow().connection == Connection::Disconnected && !c.busy.get()
                    })
                    .await?;
                    match outline::status().map_err(|e| e.to_string())? {
                        outline::State::Connecting => {
                            outline::cancel().map_err(|e| e.to_string())?
                        }
                        outline::State::Connected | outline::State::Error(_) => {
                            outline::disconnect().map_err(|e| e.to_string())?
                        }
                        outline::State::Disconnecting | outline::State::Disconnected => {}
                    }
                    wait_until(|| {
                        outline::status().is_ok_and(|s| s == outline::State::Disconnected)
                    })
                    .await?;
                    c.operate(None);
                    Ok(())
                }
            }
        }
        .await;
        if let Err(error) = result {
            report(&error);
        }
        c.switching.set(false);
        c.schedule_lookup();
        c.publish();
    });
}

async fn wait_until(mut ready: impl FnMut() -> bool) -> Result<(), String> {
    for _ in 0..450 {
        if ready() {
            return Ok(());
        }
        glib::timeout_future(Duration::from_millis(200)).await;
    }
    Err(
        "Timed out waiting for the other VPN to disconnect; the selected VPN was not started."
            .into(),
    )
}
