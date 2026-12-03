use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSRequestUserAttentionType};

pub(crate) fn request_critical_user_attention() -> Option<isize> {
    let marker = MainThreadMarker::new()?;
    Some(
        NSApplication::sharedApplication(marker)
            .requestUserAttention(NSRequestUserAttentionType::CriticalRequest),
    )
}

pub(crate) fn cancel_user_attention_request(request: isize) {
    if let Some(marker) = MainThreadMarker::new() {
        NSApplication::sharedApplication(marker).cancelUserAttentionRequest(request);
    }
}
