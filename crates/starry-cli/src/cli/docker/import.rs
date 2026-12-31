use std::process::Stdio;

use serde_json::{Map, Value, json};

pub struct Inventory {
    pub fragment: Value,
    pub ids: std::collections::BTreeMap<String, String>,
}

pub fn inspect(
    mut ssh: super::SshCommand,
    host: &str,
    selected: &[String],
) -> Result<Inventory, Box<dyn std::error::Error>> {
    let output = ssh
        .arg("ids=$(docker ps -aq) || exit; if [ -n \"$ids\" ]; then docker inspect --type container $ids; else printf '[]'; fi")
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()?;
    if !output.status.success() {
        return Err(format!("Failed to inspect containers: {}", output.status).into());
    }

    let containers: Vec<Value> = serde_json::from_slice(&output.stdout)?;
    let mut services = Map::new();
    let mut volumes = Map::new();
    let mut ids = std::collections::BTreeMap::new();
    for container in containers {
        let name = container["Name"]
            .as_str()
            .ok_or("Docker returned a container without a name")?
            .trim_start_matches('/');
        if !selected.is_empty() && !selected.iter().any(|entry| entry == name) {
            continue;
        }
        report_unsupported(&container, name);
        let id = container["Id"]
            .as_str()
            .ok_or("Docker returned a container without an ID")?;
        ids.insert(name.to_owned(), id.to_owned());
        let mut service = convert(&container, &mut volumes)?;
        service["x-starry"] = json!({"hosts": [host]});
        services.insert(name.to_owned(), service);
    }
    if let Some(name) = selected.iter().find(|name| !services.contains_key(*name)) {
        return Err(format!("Unknown container `{name}`").into());
    }
    let mut result = json!({ "services": services });
    if !volumes.is_empty() {
        result["volumes"] = Value::Object(volumes);
    }
    Ok(Inventory {
        fragment: result,
        ids,
    })
}

fn report_unsupported(container: &Value, name: &str) {
    let host = &container["HostConfig"];
    let network = host["NetworkMode"].as_str().unwrap_or_default();
    if !matches!(network, "" | "default" | "bridge") {
        eprintln!("Container {name}: custom network mode requires review");
    }
    if host["Privileged"] == true
        || ["Devices", "CapAdd", "SecurityOpt", "Tmpfs"]
            .iter()
            .any(|key| {
                host[*key].as_array().is_some_and(|v| !v.is_empty())
                    || host[*key].as_object().is_some_and(|v| !v.is_empty())
            })
    {
        eprintln!("Container {name}: device, security, or tmpfs settings require review");
    }
    for mount in container["Mounts"].as_array().into_iter().flatten() {
        if !matches!(mount["Type"].as_str(), Some("bind" | "volume")) {
            eprintln!("Container {name}: a mount type was omitted");
        }
    }
}

fn convert(container: &Value, volumes: &mut Map<String, Value>) -> Result<Value, &'static str> {
    let config = &container["Config"];
    let image = config["Image"]
        .as_str()
        .ok_or("Docker returned a container without an image")?;
    let mut service = json!({ "image": image });
    for (docker, compose) in [("User", "user"), ("WorkingDir", "working_dir")] {
        if let Some(value) = config[docker].as_str().filter(|value| !value.is_empty()) {
            service[compose] = json!(value.replace('$', "$$"));
        }
    }
    let health = &config["Healthcheck"];
    if let Some(test) = health["Test"].as_array() {
        let mut check = json!({
            "test": test.iter().filter_map(Value::as_str)
                .map(|part| part.replace('$', "$$")).collect::<Vec<_>>()
        });
        for (docker, compose) in [
            ("Interval", "interval"),
            ("Timeout", "timeout"),
            ("StartPeriod", "start_period"),
            ("StartInterval", "start_interval"),
        ] {
            if let Some(nanos) = health[docker].as_u64().filter(|n| *n > 0) {
                check[compose] = json!(format!("{nanos}ns"));
            }
        }
        if let Some(retries) = health["Retries"].as_u64().filter(|n| *n > 0) {
            check["retries"] = json!(retries);
        }
        service["healthcheck"] = check;
    }
    let restart = &container["HostConfig"]["RestartPolicy"];
    if let Some(policy) = restart["Name"]
        .as_str()
        .filter(|name| !name.is_empty() && *name != "no")
    {
        let retries = restart["MaximumRetryCount"].as_u64().unwrap_or_default();
        service["restart"] = if policy == "on-failure" && retries > 0 {
            json!(format!("{policy}:{retries}"))
        } else {
            json!(policy)
        };
    }
    for (docker, compose) in [("Cmd", "command"), ("Entrypoint", "entrypoint")] {
        if let Some(args) = config[docker].as_array() {
            service[compose] = json!(
                args.iter()
                    .filter_map(Value::as_str)
                    .map(|arg| arg.replace('$', "$$"))
                    .collect::<Vec<_>>()
            );
        }
    }
    let mut mounts = Vec::new();
    for mount in container["Mounts"].as_array().into_iter().flatten() {
        let kind = mount["Type"]
            .as_str()
            .ok_or("Docker returned a mount without a type")?;
        let source = match kind {
            "bind" => mount["Source"]
                .as_str()
                .ok_or("Bind mount has no source path")?,
            "volume" => {
                let name = mount["Name"].as_str().ok_or("Volume has no name")?;
                volumes.insert(name.to_owned(), json!({ "external": true }));
                name
            }
            _ => continue,
        };
        let target = mount["Destination"]
            .as_str()
            .ok_or("Mount has no destination")?;
        mounts.push(json!({
            "type": kind,
            "source": source.replace('$', "$$"),
            "target": target.replace('$', "$$"),
            "read_only": mount["RW"].as_bool() == Some(false)
        }));
    }
    if !mounts.is_empty() {
        service["volumes"] = json!(mounts);
    }

    let mut ports = Vec::new();
    if let Some(bindings) = container["HostConfig"]["PortBindings"].as_object() {
        for (port, hosts) in bindings {
            let (target, protocol) = port.split_once('/').ok_or("Invalid Docker port")?;
            let target = target.parse::<u16>().map_err(|_| "Invalid Docker port")?;
            for binding in hosts.as_array().into_iter().flatten() {
                let mut port = json!({ "target": target, "protocol": protocol });
                if let Some(published) = binding["HostPort"]
                    .as_str()
                    .filter(|value| !value.is_empty())
                {
                    port["published"] = json!(published);
                }
                if let Some(ip) = binding["HostIp"].as_str().filter(|value| !value.is_empty()) {
                    port["host_ip"] = json!(ip);
                }
                ports.push(port);
            }
        }
    }
    if !ports.is_empty() {
        service["ports"] = json!(ports);
    }
    Ok(service)
}
