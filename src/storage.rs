use crate::{AsyncClient, Config, Device, Duration, QoS};
use serde_json::json;
use std::{io, mem::MaybeUninit};

pub fn discovery(cfg: &Config) -> [(String, String); 2] {
    let n = &cfg.device_name;
    let id = &cfg.device_id;
    let prefix = &cfg.mqtt.auto_discovery_prefix;
    let entity = |kind: &str, suffix: &str, name: &str, mut fields: serde_json::Value| {
        let key = format!("{n}_storage_{suffix}");
        fields["device"] = json!(Device {
            identifiers: id,
            model: n,
            name: n
        });
        fields["unique_id"] = json!(key);
        fields["name"] = json!(name);
        fields["state_topic"] = json!(format!("{n}/storage/state"));
        fields["availability_topic"] = json!(format!("{n}/state"));
        fields["expire_after"] = json!(900);
        (
            format!("{prefix}/{kind}/{id}/{key}/config"),
            fields.to_string(),
        )
    };
    [
        entity(
            "sensor",
            "free",
            "System disk free",
            json!({
                "value_template": "{{ value_json.free_gib }}",
                "device_class": "data_size", "unit_of_measurement": "GiB", "state_class": "measurement"
            }),
        ),
        entity(
            "binary_sensor",
            "low",
            "System disk space low",
            json!({
                "value_template": "{{ value_json.low }}", "device_class": "problem"
            }),
        ),
    ]
}

fn state(available: u64, total: u64, block_size: u64) -> String {
    json!({
        "free_gib": available.saturating_mul(block_size) >> 30,
        "low": if available < total.div_ceil(10) { "ON" } else { "OFF" }
    })
    .to_string()
}

fn sample() -> io::Result<String> {
    let mut buf = MaybeUninit::uninit();
    // SAFETY: the path is NUL-terminated and the output is read only after success.
    let stats = unsafe {
        if libc::statvfs(c"/".as_ptr(), buf.as_mut_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
        buf.assume_init()
    };
    Ok(state(stats.f_bavail, stats.f_blocks, stats.f_frsize))
}

pub async fn report(client: AsyncClient, topic: String) {
    loop {
        match sample() {
            Ok(msg) => {
                if client
                    .publish(&topic, QoS::AtLeastOnce, false, msg)
                    .await
                    .is_err()
                {
                    return;
                }
            }
            Err(err) => eprintln!("Cannot read system disk space: {err}"),
        }
        tokio::time::sleep(Duration::from_mins(5)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn warns_below_ten_percent_and_reports_whole_gib() {
        let parse = |blocks| {
            serde_json::from_str::<serde_json::Value>(&state(blocks, 10_000_000, 4096)).unwrap()
        };
        assert_eq!(parse(999_999), json!({"free_gib": 3, "low":"ON"}));
        assert_eq!(parse(1_000_000)["low"], "OFF");
    }
}
