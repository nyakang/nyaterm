//! Podman has its own JSON contracts; Docker's Go templates are not portable.
use super::{
    DOCKER_TIMEOUT, DockerContainer, DockerContainerDetails, DockerContainerStats, DockerImage,
    DockerNetwork, DockerService, DockerVolume, RemoteDockerOverview, parse_container_inspect_json,
    sh_quote,
};
use nyaterm_transport::ssh_execution::ensure_remote_command_success;
use serde_json::Value;

fn field<'a>(value: &'a Value, names: &[&str]) -> Option<&'a Value> {
    names.iter().find_map(|name| value.get(*name))
}
fn text(value: &Value, names: &[&str]) -> String {
    match field(value, names) {
        Some(Value::String(value)) => value.clone(),
        Some(Value::Number(value)) => value.to_string(),
        Some(Value::Array(values)) => values
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    }
}
fn required(value: &Value, names: &[&str]) -> anyhow::Result<String> {
    let result = text(value, names);
    anyhow::ensure!(
        !result.is_empty(),
        "Invalid Podman response: missing identifier"
    );
    Ok(result)
}
fn rows(raw: &str) -> anyhow::Result<Vec<Value>> {
    let value: Value =
        serde_json::from_str(raw).map_err(|_| anyhow::anyhow!("Invalid Podman JSON response"))?;
    match value {
        Value::Array(rows) => Ok(rows),
        Value::Null => Ok(Vec::new()),
        _ => anyhow::bail!("Invalid Podman list response"),
    }
}
fn percent(value: &Value, names: &[&str]) -> Option<f64> {
    let text = text(value, names);
    text.trim()
        .trim_end_matches('%')
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && *n >= 0.)
}

pub(super) fn parse_containers(raw: &str) -> anyhow::Result<Vec<DockerContainer>> {
    rows(raw)?
        .iter()
        .map(|v| {
            let ports = field(v, &["Ports", "ports"])
                .and_then(Value::as_array)
                .map(|ports| {
                    ports
                        .iter()
                        .map(|p| {
                            let host = text(p, &["host_ip", "HostIP"]);
                            let public = text(p, &["host_port", "PublicPort"]);
                            let private = text(p, &["container_port", "PrivatePort"]);
                            let protocol = text(p, &["protocol", "Type"]);
                            if public.is_empty() {
                                format!("{private}/{protocol}")
                            } else {
                                format!("{host}:{public}->{private}/{protocol}")
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            Ok(DockerContainer {
                id: required(v, &["Id", "ID", "id"])?,
                name: text(v, &["Names", "Name", "names"]),
                image: text(v, &["Image", "image"]),
                status: text(v, &["Status", "status"]),
                state: text(v, &["State", "state"]),
                ports,
                created_at: text(v, &["CreatedAt", "Created", "created"]),
                size: v
                    .pointer("/Size/rwSize")
                    .map(|v| format!("{v} B"))
                    .unwrap_or_default(),
                stats: None,
            })
        })
        .collect()
}
pub(super) fn parse_images(raw: &str) -> anyhow::Result<Vec<DockerImage>> {
    let mut result = Vec::new();
    for v in rows(raw)? {
        let id = required(&v, &["Id", "ID", "id"])?;
        let names = field(&v, &["Names", "RepoTags"])
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let names = if names.is_empty() {
            vec![Value::String("<none>:<none>".into())]
        } else {
            names
        };
        for name in names {
            let name = name.as_str().unwrap_or("<none>:<none>");
            let (repository, tag) = name
                .rsplit_once(':')
                .filter(|(_, tag)| !tag.contains('/'))
                .unwrap_or((name, "<none>"));
            result.push(DockerImage {
                id: id.clone(),
                repository: repository.into(),
                tag: tag.into(),
                size: text(&v, &["Size", "size"]),
                created_since: text(&v, &["CreatedAt", "Created", "created"]),
            });
        }
    }
    Ok(result)
}
pub(super) fn parse_volumes(raw: &str) -> anyhow::Result<Vec<DockerVolume>> {
    rows(raw)?
        .iter()
        .map(|v| {
            Ok(DockerVolume {
                name: required(v, &["Name", "name"])?,
                driver: text(v, &["Driver", "driver"]),
            })
        })
        .collect()
}
pub(super) fn parse_networks(raw: &str) -> anyhow::Result<Vec<DockerNetwork>> {
    rows(raw)?
        .iter()
        .map(|v| {
            Ok(DockerNetwork {
                id: required(v, &["id", "ID", "Id", "name", "Name"])?,
                name: text(v, &["name", "Name"]),
                driver: text(v, &["driver", "Driver"]),
                scope: String::new(),
            })
        })
        .collect()
}
pub(super) fn parse_stats(raw: &str) -> anyhow::Result<Option<DockerContainerStats>> {
    let rows = rows(raw)?;
    Ok(rows.first().map(|v| DockerContainerStats {
        cpu_percent: percent(v, &["cpu_percent", "CPUPerc", "CPU", "cpu"]),
        memory_percent: percent(v, &["mem_percent", "MemPerc", "MemPercent"]),
        memory_usage: text(v, &["mem_usage", "MemUsage", "MemUsageBytes"]),
        net_io: text(v, &["net_io", "NetIO"]),
        block_io: text(v, &["block_io", "BlockIO"]),
        pids: text(v, &["pids", "PIDs", "PIDS"]),
    }))
}
impl DockerService {
    fn podman_json(&self, arguments: &str) -> anyhow::Result<String> {
        let output = ensure_remote_command_success(
            self.podman_exec(arguments, DOCKER_TIMEOUT)?,
            "Podman operation failed",
        )?;
        Ok(output.stdout)
    }
    pub(super) fn podman_overview(&self) -> anyhow::Result<RemoteDockerOverview> {
        let version = self.podman_json("version --format json")?;
        let version: Value = serde_json::from_str(&version)
            .map_err(|_| anyhow::anyhow!("Invalid Podman version response"))?;
        let version = version
            .pointer("/Server/Version")
            .or_else(|| version.pointer("/Client/Version"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        Ok(RemoteDockerOverview {
            runtime: self.runtime.clone(),
            available: true,
            version,
            containers: parse_containers(&self.podman_json("ps -a --no-trunc --format json")?)?,
            ..Default::default()
        })
    }
    pub(super) fn podman_images(&self) -> anyhow::Result<Vec<DockerImage>> {
        parse_images(&self.podman_json("images --no-trunc --format json")?)
    }
    pub(super) fn podman_volumes(&self) -> anyhow::Result<Vec<DockerVolume>> {
        parse_volumes(&self.podman_json("volume ls --format json")?)
    }
    pub(super) fn podman_networks(&self) -> anyhow::Result<Vec<DockerNetwork>> {
        parse_networks(&self.podman_json("network ls --format json")?)
    }
    pub(super) fn podman_stats(&self, id: &str) -> anyhow::Result<Option<DockerContainerStats>> {
        let output = self.podman_exec(
            &format!(
                "stats --no-stream --no-reset --format json {}",
                sh_quote(id)
            ),
            DOCKER_TIMEOUT,
        )?;
        // Stats may be unavailable for stopped containers or rootless cgroup v1.
        if !super::remote_command_succeeded(&output) {
            return Ok(None);
        }
        parse_stats(&output.stdout)
    }
    pub(super) fn podman_details(&self, id: &str) -> anyhow::Result<DockerContainerDetails> {
        let raw = self.podman_json(&format!("inspect {}", sh_quote(id)))?;
        let values = rows(&raw)?;
        anyhow::ensure!(
            values.first().is_some_and(Value::is_object),
            "Invalid Podman inspect response"
        );
        let mut details = parse_container_inspect_json(&raw);
        details.stats = self.podman_stats(id)?;
        Ok(details)
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_containers, parse_images, parse_networks, parse_stats, parse_volumes};
    #[test]
    fn podman_lists_preserve_identity_and_port_mapping() {
        let rows = parse_containers(r#"[{"Id":"abc","Names":["web"],"Image":"nginx","State":"running","Ports":[{"host_ip":"127.0.0.1","host_port":8080,"container_port":80,"protocol":"tcp"}]}]"#).unwrap();
        assert_eq!(rows[0].id, "abc");
        assert_eq!(rows[0].name, "web");
        assert_eq!(rows[0].ports, "127.0.0.1:8080->80/tcp");
        assert!(parse_containers("error").is_err());
        assert!(parse_containers("[{}]").is_err());
        assert!(parse_containers("[]").unwrap().is_empty());
    }
    #[test]
    fn podman_resources_use_native_fields() {
        let images =
            parse_images(r#"[{"Id":"abc","Names":["localhost:5000/app:v1","app:v2"]}]"#).unwrap();
        assert_eq!(images.len(), 2);
        assert_eq!(images[0].repository, "localhost:5000/app");
        assert_eq!(images[0].tag, "v1");
        assert_eq!(
            parse_networks(r#"[{"name":"podman","id":"net","driver":"bridge"}]"#).unwrap()[0].id,
            "net"
        );
        assert_eq!(
            parse_volumes(r#"[{"Name":"data","Driver":"local"}]"#).unwrap()[0].name,
            "data"
        );
    }
    #[test]
    fn missing_statistics_are_not_reported_as_zero() {
        let stats = parse_stats(
            r#"[{"cpu_percent":"1.25%","mem_percent":"--","mem_usage":"10MiB / 1GiB"}]"#,
        )
        .unwrap()
        .unwrap();
        assert_eq!(stats.cpu_percent, Some(1.25));
        assert_eq!(stats.memory_percent, None);
        assert!(parse_stats("[]").unwrap().is_none());
        assert!(parse_stats("not json").is_err());
    }
}
