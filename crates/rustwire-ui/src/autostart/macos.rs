use super::{Result, text};
use objc2_foundation::NSBundle;
use objc2_service_management::{SMAppService, SMAppServiceStatus as Status};

pub(super) fn sync(request: Option<bool>) -> Result<bool> {
    objc2::rc::autoreleasepool(|_| {
        if !objc2::available!(macos = 13.0)
            || NSBundle::mainBundle()
                .bundleIdentifier()
                .is_none_or(|id| id.to_string() != "com.rustwire.desktop")
        {
            return Err(text::login_unsupported());
        }
        // SAFETY: the API is available on macOS 13+. Only the calling app's
        // main bundle is addressed, never a helper or another application.
        unsafe {
            let app = SMAppService::mainAppService();
            let change = match (request, app.status()) {
                (Some(true), Status::NotRegistered) => app.registerAndReturnError(),
                (Some(false), Status::Enabled) => app.unregisterAndReturnError(),
                _ => Ok(()),
            };
            match app.status() {
                Status::RequiresApproval => Err(text::login_approval()),
                _ if change.is_err() => Err(text::login_write_error()),
                Status::Enabled => Ok(true),
                Status::NotRegistered => Ok(false),
                _ => Err(text::login_read_error()),
            }
        }
    })
}
