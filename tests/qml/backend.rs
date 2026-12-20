//! Run as a child of the connectivity UI with a synthetic device model.
use super::*;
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
    let emit = |kind: &str, data: &Value, completed: Value| {
        println!("{}", json!({"kind":kind,"data":data,"completed":completed}))
    };
    emit("network", &network, json!([]));
    emit(
        "bluetooth",
        &json!({"adapters":[{"key":"/fixture","powered":true}],"devices":devices}),
        json!([]),
    );
    let mut refuse = true;
    let mut scan = None;
    for line in std::io::stdin().lock().lines() {
        let req = parse(&line.unwrap());
        let mut done = json!({"id":req["id"]});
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
            "scan" => {
                assert!(scan.replace(done).is_none());
                continue;
            }
            "finishFixtureScan" => {
                done = scan.take().unwrap();
                network["available"][1]["signal"] = json!(21);
            }
            "discover" => {
                println!("{}", json!({"discovering":req["enabled"],"completed":[done]}));
                continue;
            }
            _ => continue,
        }
        emit("network", &network, json!([done]));
    }
}
