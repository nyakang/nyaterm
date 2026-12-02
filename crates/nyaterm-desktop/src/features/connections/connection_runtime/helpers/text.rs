pub(in crate::features::connections::connection_runtime) fn non_empty_or(
    value: String,
    fallback: &str,
) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

pub(in crate::features::connections::connection_runtime) fn non_empty_optional(
    value: &str,
) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}
