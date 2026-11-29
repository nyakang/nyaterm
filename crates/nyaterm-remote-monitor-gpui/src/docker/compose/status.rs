pub(crate) fn compose_status_label(status: &str) -> &'static str {
    let lower = status.trim().to_ascii_lowercase();
    if lower.is_empty() || lower == "-" {
        "—"
    } else if lower.contains("not created") {
        "not created"
    } else if lower.contains("restarting") {
        "restarting"
    } else if lower.contains("dead") {
        "dead"
    } else if lower.contains("running") || lower == "up" {
        "running"
    } else if lower.contains("exited") || lower.contains("stopped") || lower.contains("down") {
        "stopped"
    } else if lower.contains("created") {
        "created"
    } else if lower.contains("paused") {
        "paused"
    } else {
        "status"
    }
}

#[cfg(test)]
mod tests {
    use super::compose_status_label;

    #[test]
    fn compose_dots_distinguish_uncreated_stopped_and_unhealthy_services() {
        for (status, label) in [
            ("not created", "not created"),
            ("created(2)", "created"),
            ("running(2)", "running"),
            ("exited(2)", "stopped"),
            (" Restarting ", "restarting"),
            ("dead", "dead"),
            ("paused", "paused"),
        ] {
            assert_eq!(compose_status_label(status), label);
        }
    }
}
