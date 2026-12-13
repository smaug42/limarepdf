//! macOS: Finder's Open With, a double-click and a file dropped on the Dock icon send the app
//! an "open documents" Apple Event, which this turns into files for incoming.rs (BUG-28).
//!
//! The usual way in is the application delegate, but winit 0.30 keeps the delegate for itself
//! and panics if another replaces it (winit issues 4015 and 4260). So the event is taken from
//! the Apple Event manager instead: AppKit installs its own handler as launching finishes (one
//! that only opens files through a delegate or document controller, which this app has
//! neither of), and ours replaces it when launching is about to finish, where Apple says to,
//! before the first event is handled. Events can come during launch or long after it (with
//! the macOS 26 SDK, launch's own can come after it has finished), and every one is handed in.
//!
//! Quitting is taken the same way (#437). The Dock's Quit, logging out and shutting down send
//! a "quit application" Apple Event, and the app menu winit makes has Quit (⌘Q) call
//! `terminate:`: both would end the app at once, without asking about unsaved work, and its
//! recovery copies would go on the way out. Both are handed to the app's own Quit instead.

use crate::incoming::Incoming;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, AnyThread, MainThreadMarker};
use objc2_app_kit::NSApplication;
use objc2_foundation::{
    ns_string, NSAppleEventDescriptor, NSAppleEventManager, NSNotification, NSNotificationCenter,
    NSObject,
};
use std::path::PathBuf;

// Four-character codes from Apple's AppleEvents.h and AEDataModel.h.
/// kCoreEventClass
const CORE_EVENT_CLASS: u32 = u32::from_be_bytes(*b"aevt");
/// kAEOpenDocuments
const OPEN_DOCUMENTS: u32 = u32::from_be_bytes(*b"odoc");
/// kAEQuitApplication
const QUIT_APPLICATION: u32 = u32::from_be_bytes(*b"quit");
/// keyDirectObject: the event's files.
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
/// typeAEList
const LIST: u32 = u32::from_be_bytes(*b"list");

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Opener` doesn't implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "LimarePDFOpener"]
    struct Opener;

    impl Opener {
        #[unsafe(method(willFinishLaunching:))]
        fn will_finish_launching(&self, _note: &NSNotification) {
            let manager = NSAppleEventManager::sharedAppleEventManager();
            // SAFETY: `self` lives as long as the app (`listen`) and answers the selector, which
            // takes the event and its reply.
            let _: () = unsafe {
                msg_send![
                    &*manager,
                    setEventHandler: self,
                    andSelector: sel!(openDocuments:withReplyEvent:),
                    forEventClass: CORE_EVENT_CLASS,
                    andEventID: OPEN_DOCUMENTS
                ]
            };
            // SAFETY: as above; the selector takes the event and its reply.
            let _: () = unsafe {
                msg_send![
                    &*manager,
                    setEventHandler: self,
                    andSelector: sel!(quitApplication:withReplyEvent:),
                    forEventClass: CORE_EVENT_CLASS,
                    andEventID: QUIT_APPLICATION
                ]
            };
        }

        #[unsafe(method(openDocuments:withReplyEvent:))]
        fn open_documents(&self, event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            let (files, unread) = files_in(event);
            Incoming::system().hand_in(files, unread);
        }

        /// The Dock's Quit, logging out or shutting down.
        #[unsafe(method(quitApplication:withReplyEvent:))]
        fn quit_application(&self, _event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            Incoming::system().ask_quit();
        }

        /// The app menu's Quit, and ⌘Q, once [`route_quit`] has pointed it here.
        #[unsafe(method(quit:))]
        fn quit(&self, _sender: Option<&AnyObject>) {
            Incoming::system().ask_quit();
        }
    }
);

/// A new `Opener`, to live as long as the app: neither the notification centre, the Apple
/// Event manager nor a menu item keeps its handler alive.
fn opener() -> &'static Opener {
    // SAFETY: NSObject's init, on an `Opener`, which has no fields of its own.
    let opener: Retained<Opener> = unsafe { msg_send![super(Opener::alloc().set_ivars(())), init] };
    // SAFETY: never released, so it lives as long as the app.
    unsafe { &*Retained::into_raw(opener) }
}

/// Points the app menu's Quit, and ⌘Q with it, at the app's own Quit (#437), which asks about
/// unsaved work first. Called once the window exists: winit makes its menu as launching
/// finishes, before the window. Its Quit is found by what it does (`terminate:`), wherever it
/// is.
pub fn route_quit() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let items = |menu: &objc2_app_kit::NSMenu| {
        (0..menu.numberOfItems())
            .filter_map(|i| menu.itemAtIndex(i))
            .collect::<Vec<_>>()
    };
    let menu = NSApplication::sharedApplication(mtm).mainMenu();
    let quit: Vec<_> = (menu.as_deref().map(items).unwrap_or_default().into_iter())
        .filter_map(|item| item.submenu())
        .flat_map(|sub| items(&sub))
        .filter(|item| item.action() == Some(sel!(terminate:)))
        .collect();
    if quit.is_empty() {
        eprintln!("limarepdf: no Quit in the app menu to ask about unsaved work first");
        return;
    }
    let to: &AnyObject = opener();
    for item in quit {
        // SAFETY: `to` lives as long as the app and answers `quit:`, which takes the item.
        unsafe {
            item.setTarget(Some(to));
            item.setAction(Some(sel!(quit:)));
        }
    }
}

/// Listens for the files Finder sends. Called before the event loop starts, so that the one
/// sent as the app launches isn't missed.
pub fn listen() {
    // NSApplicationWillFinishLaunchingNotification's value: the constant is AppKit's.
    let name = ns_string!("NSApplicationWillFinishLaunchingNotification");
    // SAFETY: the opener answers the selector, which takes the notification.
    unsafe {
        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
            opener(),
            sel!(willFinishLaunching:),
            Some(name),
            None,
        );
    }
}

/// The files an "open documents" event names, and how many of its items aren't files on disk.
fn files_in(event: &NSAppleEventDescriptor) -> (Vec<PathBuf>, usize) {
    // SAFETY: the keyword is a four-character code, and the answer may be nil.
    let items: Option<Retained<NSAppleEventDescriptor>> =
        unsafe { msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT] };
    let Some(items) = items else {
        return (Vec::new(), 1);
    };
    // SAFETY: a descriptor's type is a four-character code.
    let kind: u32 = unsafe { msg_send![&*items, descriptorType] };
    // Finder sends a list; a single item is read as a list of one.
    let each: Vec<Option<Retained<NSAppleEventDescriptor>>> = if kind == LIST {
        (1..=items.numberOfItems())
            .map(|i| items.descriptorAtIndex(i))
            .collect()
    } else {
        vec![Some(items)]
    };
    let mut files = Vec::new();
    let mut unread = 0;
    for item in each {
        // A file URL, coerced from an alias or bookmark if need be.
        match item
            .and_then(|d| d.fileURLValue())
            .and_then(|u| u.to_file_path())
        {
            Some(p) => files.push(p),
            None => unread += 1,
        }
    }
    (files, unread)
}
