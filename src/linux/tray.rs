//! The icon in the tray and its menu.
//!
//! The tray of a Linux desktop reads both from the app over the session's message bus: the
//! icon as a StatusNotifierItem and the menu as a `com.canonical.dbusmenu`. The tray draws
//! them and decides what a click does. KDE and most others open the window with a click and
//! the menu with the other button. GNOME shows the menu, and opens the window with a
//! double click.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Write as _};
use std::os::unix::fs::DirBuilderExt as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use async_channel::Sender;
use futures_lite::StreamExt as _;
use zbus::connection::Builder;
use zbus::fdo::{self, DBusProxy};
use zbus::proxy::CacheProperties;
use zbus::{Connection, ObjectPath, OwnedVariant, Variant, interface, proxy};

use super::Request;
use crate::APP_ID;

/// Where every tray looks for the icon of an app that names only itself.
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
/// The program that knows the icons, as the tray itself or for it.
const WATCHER: &str = "org.kde.StatusNotifierWatcher";

const ICON_NAME: &str = "dev.bluebabel.app-symbolic";
const ICON: &str = include_str!("../../packaging/linux/tray/dev.bluebabel.app-symbolic.svg");
/// Stands in for the app's icon. Common icon themes have it.
const THEME_ICON_NAME: &str = "audio-headphones-symbolic";

/// The app's place in the tray.
#[derive(Clone)]
pub(super) struct Tray {
    bus: Connection,
    /// Whether the watcher that runs has taken the icon.
    registered: Arc<AtomicBool>,
}

impl Tray {
    /// Lets the connection answer for the icon and its menu.
    pub(super) fn serve_with<'a>(builder: Builder<'a>, requests: Sender<Request>) -> Builder<'a> {
        let clicks = Clicks {
            requests,
            token: Arc::default(),
        };
        builder
            .serve_at(ITEM_PATH, Item::new(clicks.clone()))
            .serve_at(MENU_PATH, Menu(clicks))
    }

    pub(super) fn new(bus: Connection) -> Self {
        Self {
            bus,
            registered: Arc::default(),
        }
    }

    /// Adds the icon to the tray, and again to each tray that takes its place. It goes on
    /// until the connection ends.
    pub(super) async fn keep_registered(self) -> zbus::Result<()> {
        // Listening starts first, so no watcher appears unnoticed.
        let mut owners = DBusProxy::new(&self.bus)
            .await?
            .receive_name_owner_changed_with_args(&[(0, WATCHER)])
            .await?;
        let watcher = self.watcher().await?;
        let name = self.bus.unique_name().ok_or(zbus::Error::InvalidReply)?;
        loop {
            let registered = match watcher.register_status_notifier_item(name).await {
                Ok(()) => true,
                // A tray that is still starting takes the icon and answers later.
                Err(zbus::Error::InputOutput(error)) => error.kind() == io::ErrorKind::TimedOut,
                // No watcher runs.
                Err(_) => false,
            };
            self.registered.store(registered, Ordering::Release);
            if owners.next().await.is_none() {
                return Ok(());
            }
        }
    }

    /// Whether a tray shows the icon.
    pub(super) async fn is_shown(&self) -> bool {
        // A watcher can run without a tray to show what it knows.
        let has_tray = async {
            let watcher = self.watcher().await?;
            watcher.is_status_notifier_host_registered().await
        };
        self.registered.load(Ordering::Acquire) && has_tray.await.unwrap_or(false)
    }

    async fn watcher(&self) -> zbus::Result<WatcherProxy<'static>> {
        WatcherProxy::builder(&self.bus)
            .cache_properties(CacheProperties::No)
            .build()
            .await
    }
}

#[proxy(
    interface = "org.kde.StatusNotifierWatcher",
    default_service = "org.kde.StatusNotifierWatcher",
    default_path = "/StatusNotifierWatcher"
)]
trait Watcher {
    fn register_status_notifier_item(&self, service: &str) -> zbus::Result<()>;

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> zbus::Result<bool>;
}

/// What the user does with the icon and its menu.
#[derive(Clone)]
struct Clicks {
    requests: Sender<Request>,
    /// The tray hands over a token just before the click it belongs to.
    token: Arc<Mutex<Option<String>>>,
}

impl Clicks {
    fn keep_token(&self, token: String) {
        // KDE passes an empty one where it has none.
        let token = (!token.is_empty()).then_some(token);
        *self.token.lock().unwrap_or_else(PoisonError::into_inner) = token;
    }

    fn show_window(&self) {
        let token = self
            .token
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        self.request(Request::ShowWindow { token, taken: None });
    }

    fn request(&self, request: Request) {
        // The app is quitting when nothing receives it.
        let _ = self.requests.try_send(request);
    }
}

struct Item {
    clicks: Clicks,
    icon_name: &'static str,
    /// Where the tray finds the icon. Empty for the icons of the desktop's theme.
    icon_directory: String,
}

impl Item {
    fn new(clicks: Clicks) -> Self {
        let (icon_name, icon_directory) = match write_icon() {
            Ok(directory) => (ICON_NAME, directory),
            Err(error) => {
                let _ = writeln!(io::stderr(), "cannot write the tray icon: {error}");
                (THEME_ICON_NAME, String::new())
            }
        };
        Self {
            clicks,
            icon_name,
            icon_directory,
        }
    }
}

/// Writes the icon to a directory of the user's session, and returns the directory. A tray
/// gives an icon the colour of its text only when it can read the drawing from a file.
fn write_icon() -> io::Result<String> {
    let session = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|session| session.is_absolute())
        .ok_or(io::ErrorKind::NotFound)?;
    let directory = session.join("bluebabel");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&directory)?;
    fs::write(directory.join(format!("{ICON_NAME}.svg")), ICON)?;
    directory
        .into_os_string()
        .into_string()
        .map_err(|_| io::ErrorKind::InvalidFilename.into())
}

// With `spawn = false` calls are answered in the order they arrive, so a token is there
// before its click.
#[interface(name = "org.kde.StatusNotifierItem", spawn = false)]
impl Item {
    fn provide_xdg_activation_token(&self, token: String) {
        self.clicks.keep_token(token);
    }

    fn activate(&self, _x: i32, _y: i32) {
        self.clicks.show_window();
    }

    /// A tray that cannot show the menu asks the app to show one. The app has none of its
    /// own and shows its window instead.
    fn context_menu(&self, _x: i32, _y: i32) {
        self.clicks.show_window();
    }

    fn secondary_activate(&self, _x: i32, _y: i32) {}

    fn scroll(&self, _delta: i32, _orientation: &str) {}

    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        APP_ID
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        "BlueBabel"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        self.icon_name
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> &str {
        &self.icon_directory
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'static> {
        ObjectPath::from_static_str_unchecked(MENU_PATH)
    }
}

/// The entry that holds the others.
const ROOT: i32 = 0;
const OPEN: i32 = 1;
const QUIT: i32 = 2;

type Properties = HashMap<&'static str, OwnedVariant>;
/// An entry with its properties and the entries inside it.
type Entry = (i32, Properties, Vec<OwnedVariant>);

fn properties(id: i32) -> Option<Properties> {
    let (name, value) = match id {
        ROOT => ("children-display", "submenu"),
        OPEN => ("label", "Open BlueBabel"),
        QUIT => ("label", "Quit"),
        _ => return None,
    };
    Some(HashMap::from([(
        name,
        zbus::Str::from_static(value).into(),
    )]))
}

fn entry(id: i32, with_children: bool) -> Option<Entry> {
    let children: &[i32] = if id == ROOT && with_children {
        &[OPEN, QUIT]
    } else {
        &[]
    };
    let children = children
        .iter()
        .filter_map(|child| Variant::from(entry(*child, false)?).try_into().ok())
        .collect();
    Some((id, properties(id)?, children))
}

fn not_found() -> fdo::Error {
    fdo::Error::InvalidArgs("no such entry or property".into())
}

struct Menu(Clicks);

impl Menu {
    /// Returns whether the entry exists.
    fn handle(&self, id: i32, event: &str) -> bool {
        match (id, event) {
            (OPEN, "clicked") => self.0.show_window(),
            (QUIT, "clicked") => self.0.request(Request::Quit),
            _ => {}
        }
        (ROOT..=QUIT).contains(&id)
    }
}

/// The menu never changes, so it sends none of the interface's signals.
#[interface(name = "com.canonical.dbusmenu", spawn = false)]
impl Menu {
    /// Answers with every property, whichever are asked for.
    fn get_layout(
        &self,
        parent: i32,
        depth: i32,
        _names: Vec<String>,
    ) -> fdo::Result<(u32, Entry)> {
        const REVISION: u32 = 1;
        let entry = entry(parent, depth != 0).ok_or_else(not_found)?;
        Ok((REVISION, entry))
    }

    fn get_group_properties(&self, ids: Vec<i32>, _names: Vec<String>) -> Vec<(i32, Properties)> {
        let ids = if ids.is_empty() {
            vec![ROOT, OPEN, QUIT]
        } else {
            ids
        };
        ids.into_iter()
            .filter_map(|id| Some((id, properties(id)?)))
            .collect()
    }

    fn get_property(&self, id: i32, name: &str) -> fdo::Result<OwnedVariant> {
        properties(id)
            .and_then(|mut properties| properties.remove(name))
            .ok_or_else(not_found)
    }

    #[zbus(name = "Event")]
    fn on_event(&self, id: i32, event: &str, _data: OwnedVariant, _time: u32) {
        self.handle(id, event);
    }

    /// Returns the entries that do not exist.
    fn event_group(&self, events: Vec<(i32, String, OwnedVariant, u32)>) -> Vec<i32> {
        events
            .into_iter()
            .filter(|(id, event, ..)| !self.handle(*id, event))
            .map(|(id, ..)| id)
            .collect()
    }

    /// Returns whether the menu has changed.
    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    /// Returns the entries that have changed and those that do not exist.
    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        Default::default()
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu() -> (Menu, async_channel::Receiver<Request>) {
        let (requests, received) = async_channel::unbounded();
        let clicks = Clicks {
            requests,
            token: Arc::default(),
        };
        (Menu(clicks), received)
    }

    fn click(menu: &Menu, id: i32) {
        menu.on_event(id, "clicked", 0i32.into(), 0);
    }

    fn token(received: &async_channel::Receiver<Request>) -> Option<String> {
        match received.try_recv().unwrap() {
            Request::ShowWindow { token, taken: None } => token,
            _ => panic!("not a request for the window from the tray"),
        }
    }

    #[test]
    fn a_token_goes_with_the_click_that_follows_it() {
        let (menu, received) = menu();
        menu.0.keep_token("token".into());
        click(&menu, OPEN);
        assert_eq!(token(&received).as_deref(), Some("token"));
        click(&menu, OPEN);
        assert_eq!(token(&received), None);
        menu.0.keep_token(String::new());
        click(&menu, OPEN);
        assert_eq!(token(&received), None);
    }

    #[test]
    fn only_a_click_on_an_entry_does_something() {
        let (menu, received) = menu();
        click(&menu, ROOT);
        menu.on_event(QUIT, "opened", 0i32.into(), 0);
        assert!(received.is_empty());
        let clicked = |id| (id, "clicked".to_owned(), 0i32.into(), 0);
        assert_eq!(menu.event_group(vec![clicked(QUIT), clicked(7)]), [7]);
        assert!(matches!(received.try_recv(), Ok(Request::Quit)));
        assert!(received.is_empty());
    }

    #[test]
    fn the_menu_lists_its_entries_to_the_depth_asked_for() {
        let (menu, _received) = menu();
        for depth in [-1, 1] {
            let (_, (id, _, children)) = menu.get_layout(ROOT, depth, Vec::new()).unwrap();
            assert_eq!((id, children.len()), (ROOT, 2));
        }
        assert!(menu.get_layout(ROOT, 0, Vec::new()).unwrap().1.2.is_empty());
        assert!(menu.get_layout(7, -1, Vec::new()).is_err());
        assert_eq!(
            menu.get_group_properties(vec![OPEN, 7], Vec::new()).len(),
            1
        );
        assert_eq!(menu.get_group_properties(Vec::new(), Vec::new()).len(), 3);
    }
}
