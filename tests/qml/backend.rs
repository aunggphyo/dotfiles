//! Run as a child of the connectivity UI with a synthetic device model.
use super::*;
#[path = "../../src/devices/connectivity/popup.rs"]
mod popup;
#[test]
#[ignore = "invoked by the connectivity fixture"]
fn backend() {
    if env::var_os("ARCH_FAKE_RADIOS").is_none() {
        return;
    }
    sleep(350);
    let networks: Vec<_> = (0..40)
        .map(|i| {
            json!({
                "key":format!("net-{i}"), "name":format!("Network {i}"),
                "signal":82, "secure":i%2==0, "profile":null
            })
        })
        .collect();
    let devices: Vec<_> = (0..30)
        .map(|i| {
            json!({
                "key":format!("device-{i}"), "name":format!("Device {i}"),
                "paired":i<6, "connected":i<2, "battery":(i==0).then_some(73),
                "icon":"input-keyboard"
            })
        })
        .collect();
    let mut network = json!({
        "networking":true, "wifi":true, "hardware":true, "connected":[],
        "ethernet":[], "vpn":[], "available":networks
    });
    let bluetooth = json!({"adapters":[{"key":"/fixture","powered":true}],"devices":devices});
    let emit = |kind: &str, data: &Value, completed: Value| {
        println!(
            "{}",
            json!({"kind":kind,"data":popup::prepare(kind, data.clone()),"completed":completed})
        )
    };
    emit("network", &network, json!([]));
    emit("bluetooth", &bluetooth, json!([]));
    let mut refuse = true;
    let mut scan = None;
    for line in std::io::stdin().lock().lines() {
        let req = parse(&line.unwrap());
        let request: popup::Request = serde_json::from_value(req.clone()).unwrap();
        let state = if request.kind == "network" {
            &network
        } else {
            &bluetooth
        };
        let ticket = request.ticket(&popup::prepare(&request.kind, state.clone()));
        let mut done = ticket.finish(None);
        match req["action"].as_str().unwrap() {
            "wifi" => {
                sleep(200);
                if refuse {
                    done["error"] = json!("Fixture refused the request");
                    refuse = false;
                } else {
                    network["wifi"] = req["enabled"].clone();
                    network["available"] = if req["enabled"] == true {
                        json!(networks)
                    } else {
                        json!([])
                    };
                }
            }
            "hidden" => {
                sleep(120);
                emit("network", &network, json!([done]));
                continue;
            }
            "scan" => {
                assert!(scan.replace(done).is_none());
                continue;
            }
            "finishFixtureScan" => {
                done = scan.take().unwrap();
                network["available"][1]["signal"] = json!(21);
            }
            "discover" => {
                println!(
                    "{}",
                    json!({"discovering":req["enabled"],"completed":[done]})
                );
                continue;
            }
            _ => continue,
        }
        emit("network", &network, json!([done]));
    }
}

#[test]
fn connectivity_network_status_and_dialog_completion() {
    let data = popup::prepare(
        "network",
        json!({
            "connected":[{"key":"home"}],
            "available":[{"key":"office","profile":"/saved","secure":true},{"key":"guest","signal":62}],
            "ethernet":[{"connected":false},{"connected":true}],
            "vpn":[{"active":null},{"active":"/vpn"}]
        }),
    );
    assert_eq!(data["connectedKeys"]["home"], true);
    assert_eq!(data["available"][0]["status"], "Saved");
    assert_eq!(data["available"][1]["status"], "62%");
    assert_eq!(data["ethernetStatus"], "Connected");
    assert_eq!(data["vpn"][0]["status"], "Connect");
    assert_eq!(data["vpn"][1]["status"], "Disconnect");
    let req = popup::Request {
        kind: "network".into(),
        action: "connect".into(),
        key: "office".into(),
        id: 9,
        revision: 3,
        ..Default::default()
    };
    assert_eq!(
        req.ticket(&data).finish(None),
        json!({
            "slot":"network:office","id":9,"revision":3,"error":null,"close":true
        })
    );
    assert_eq!(
        req.ticket(&data).finish(Some("failed".into()))["close"],
        false
    );
}

#[test]
fn connectivity_bluetooth_actions_and_pairing_focus() {
    let data = popup::prepare(
        "bluetooth",
        json!({
            "adapters":[{"powered":false},{"powered":true}],
            "devices":[{"key":"A","paired":true,"connected":true,"icon":"audio-headphones"},
                       {"key":"B","paired":true,"address":"AB:CD"},{"key":"C"}]
        }),
    );
    assert_eq!(data["powered"], true);
    assert_eq!(
        data["groups"],
        json!({"connected":[0],"paired":[1],"available":[2]})
    );
    assert_eq!(data["devices"][0]["glyph"], "headphones");
    assert_eq!(data["devices"][0]["operation"], "disconnect");
    assert_eq!(data["devices"][1]["info"], "AB:CD · Paired");
    assert_eq!(data["devices"][2]["operation"], "pair");
    assert_eq!(data["dialogs"]["C"], true);
    let req = popup::Request {
        kind: "bluetooth".into(),
        action: "pair".into(),
        key: "C".into(),
        ..Default::default()
    };
    assert_eq!(req.ticket(&data).finish(None)["close"], false);
    assert!(popup::prepare("bluetooth", Value::Null).is_null());
}
