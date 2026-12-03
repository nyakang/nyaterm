//! macOS platform integration.

use core_foundation::base::TCFType;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_foundation_sys::preferences::{
    CFPreferencesAppSynchronize, CFPreferencesSetAppValue, kCFPreferencesCurrentApplication,
};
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

/// Applies the font smoothing preference through the application-scoped
/// `AppleFontSmoothing` default.
///
/// GPUI reads this key once per process to decide whether CoreGraphics glyph
/// dilation (the stroke thickening macOS applies when font smoothing is on)
/// participates in rasterization; only an explicit `0` disables it. Writing
/// `0` therefore selects the thinner grayscale-antialiased rendering, while
/// removing the key restores the default behavior. The change is read on the
/// first glyph paint of a process, so it only takes effect after a restart.
pub(crate) fn apply_font_smoothing(enabled: bool) {
    let key = CFString::new("AppleFontSmoothing");
    unsafe {
        if enabled {
            let zero = CFNumber::from(0_i64);
            CFPreferencesSetAppValue(
                key.as_concrete_TypeRef(),
                zero.as_CFTypeRef(),
                kCFPreferencesCurrentApplication,
            );
        } else {
            CFPreferencesSetAppValue(
                key.as_concrete_TypeRef(),
                std::ptr::null(),
                kCFPreferencesCurrentApplication,
            );
        }
        // Flush immediately: the value is only consumed by the next process
        // launch, so losing it to a crash or forced quit would silently drop
        // the user's choice.
        CFPreferencesAppSynchronize(kCFPreferencesCurrentApplication);
    }
}
