use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, AllocAnyThread};
use objc2_foundation::{NSBundle, NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification, UNNotificationPresentationOptions, UNNotificationRequest,
    UNNotificationResponse, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

const PREFIX: &str = "miku:";

type ClickHandler = Box<dyn Fn(String) + Send + Sync>;
static ON_CLICK: OnceLock<ClickHandler> = OnceLock::new();
static NATIVE: AtomicBool = AtomicBool::new(false);

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "MikuNotificationDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            handler: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            handler.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(&self, _center: &UNUserNotificationCenter, response: &UNNotificationResponse, handler: &DynBlock<dyn Fn()>) {
            let id = response.notification().request().identifier().to_string();
            if let Some(sid) = session_of(&id) {
                if let Some(f) = ON_CLICK.get() {
                    f(sid);
                }
            }
            handler.call(());
        }
    }
);

fn session_of(identifier: &str) -> Option<String> {
    identifier.strip_prefix(PREFIX).and_then(|s| s.split('|').next()).filter(|s| !s.is_empty()).map(str::to_string)
}

pub fn init(on_click: impl Fn(String) + Send + Sync + 'static) {
    let _ = ON_CLICK.set(Box::new(on_click));
    if NSBundle::mainBundle().bundleIdentifier().is_none() {
        return;
    }
    let center = UNUserNotificationCenter::currentNotificationCenter();
    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(), init] };
    center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    std::mem::forget(delegate);
    let done = RcBlock::new(|_granted: Bool, _err: *mut NSError| {});
    center.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound, &done);
    NATIVE.store(true, Ordering::SeqCst);
}

fn native(title: &str, body: &str, sid: &str) {
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(title));
    content.setBody(&NSString::from_str(body));
    let id = format!("{PREFIX}{sid}|{}", uuid::Uuid::new_v4());
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(&id), &content, None);
    UNUserNotificationCenter::currentNotificationCenter().addNotificationRequest_withCompletionHandler(&request, None);
}

fn applescript_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

pub fn send(title: &str, body: &str, sid: &str, sound: bool, show: bool) {
    let (title, body, sid) = (title.to_string(), if body.is_empty() { " ".to_string() } else { body.to_string() }, sid.to_string());
    std::thread::spawn(move || {
        if show {
            if NATIVE.load(Ordering::SeqCst) {
                native(&title, &body, &sid);
            } else {
                let script = format!("display notification {} with title {}", applescript_str(&body), applescript_str(&title));
                let _ = Command::new("osascript").arg("-e").arg(script).status();
            }
        }
        if sound {
            let _ = Command::new("afplay").arg("/System/Library/Sounds/Glass.aiff").status();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_session_from_identifier() {
        assert_eq!(session_of("miku:abc-123|f00").as_deref(), Some("abc-123"));
        assert_eq!(session_of("other").as_deref(), None);
        assert_eq!(session_of("miku:|x").as_deref(), None);
    }
}
