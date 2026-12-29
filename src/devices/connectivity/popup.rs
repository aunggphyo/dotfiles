//! Prepare the popup model from NetworkManager and BlueZ snapshots.
//! Keep the original arrays for D-Bus actions and preserve their row order.
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Request {
    pub kind: String,
    pub action: String,
    pub key: String,
    pub enabled: bool,
    pub id: u32,
    pub revision: u32,
}

// Capture the originating popup and focus policy before the device list changes.
pub(super) struct Ticket {
    pub id: u32,
    revision: u32,
    slot: String,
    dialog: bool,
}

impl Request {
    pub fn ticket(&self, state: &Value) -> Ticket {
        let target = if self.key.is_empty() {
            &self.action
        } else {
            &self.key
        };
        Ticket {
            id: self.id,
            revision: self.revision,
            slot: format!("{}:{target}", self.kind),
            dialog: self.kind == "network" && state["dialogs"][target] == true,
        }
    }
}

impl Ticket {
    pub fn finish(self, error: Option<String>) -> Value {
        json!({"id":self.id,"revision":self.revision,"slot":self.slot,
               "close":self.dialog && error.is_none(),"error":error})
    }
}

pub(super) fn prepare(kind: &str, mut data: Value) -> Value {
    if data.is_null() {
        return data;
    }
    if kind == "network" {
        let mut dialogs = json!({"hidden":true,"create":true,"information":true});
        let mut connected = json!({});
        for row in data["connected"].as_array_mut().into_iter().flatten() {
            row["status"] = json!("Connected");
            if let Some(key) = row["key"].as_str() {
                connected[key] = json!(true);
            }
        }
        for row in data["available"].as_array_mut().into_iter().flatten() {
            if row["secure"] == true
                && let Some(key) = row["key"].as_str()
            {
                dialogs[key] = json!(true);
            }
            row["status"] = if row["profile"].as_str().is_some_and(|s| !s.is_empty()) {
                json!("Saved")
            } else {
                json!(format!("{}%", row["signal"]))
            };
        }
        for row in data["vpn"].as_array_mut().into_iter().flatten() {
            row["status"] = if row["active"].as_str().is_some_and(|s| !s.is_empty()) {
                json!("Disconnect")
            } else {
                json!("Connect")
            };
        }
        let ethernet = data["ethernet"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        data["ethernetStatus"] =
            json!(if ethernet.iter().any(|iface| iface["connected"] == true) {
                "Connected"
            } else if ethernet.is_empty() {
                "Unavailable"
            } else {
                "Disconnected"
            });
        data["connectedKeys"] = connected;
        data["dialogs"] = dialogs;
    } else {
        let mut groups = [Vec::new(), Vec::new(), Vec::new()];
        let mut indices = json!({});
        let mut dialogs = json!({});
        for (index, row) in data["devices"]
            .as_array_mut()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let Some(key) = row["key"].as_str() else {
                continue;
            };
            indices[key] = json!(index);
            let (group, status, operation, label) = if row["connected"] == true {
                (0, "Connected", "disconnect", "Disconnect")
            } else if row["paired"] == true {
                (1, "Paired", "connect", "Connect")
            } else {
                dialogs[key] = json!(true);
                (2, "", "pair", "Pair")
            };
            groups[group].push(index);
            let detail = if status.is_empty() {
                "Unpaired"
            } else {
                status
            };
            row["info"] = match row["address"].as_str().filter(|s| !s.is_empty()) {
                Some(address) => json!(format!("{address} · {detail}")),
                None => json!(detail),
            };
            row["status"] = json!(status);
            row["operation"] = json!(operation);
            row["actionLabel"] = json!(label);
            row["glyph"] = json!(match row["icon"].as_str().unwrap_or_default() {
                "audio-headset" | "audio-headphones" => "headphones",
                "audio-speakers" | "audio-card" => "speaker",
                "input-keyboard" => "keyboard",
                "input-mouse" | "input-tablet" | "phone" | "computer" => "monitor",
                _ => "bluetooth",
            });
        }
        let [connected, paired, available] = groups;
        data["groups"] = json!({"connected":connected,"paired":paired,"available":available});
        data["indices"] = indices;
        data["dialogs"] = dialogs;
        data["powered"] = json!(
            data["adapters"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|a| a["powered"] == true)
        );
    }
    data
}
