//! One running instance of the app in a user's session.
//!
//! The instance owns the app's name on the session's message bus. Another launch finds
//! the name taken, asks the instance for its window and ends.

use std::collections::HashMap;
use std::io::{self, Write as _};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::Sender;
use zbus::connection::Builder;
use zbus::fdo::{self, RequestNameFlags, RequestNameReply};
use zbus::{Connection, OwnedVariant, Variant, interface};

use super::tray::Tray;
use super::{Desktop, Request};
use crate::APP_ID;

/// The path that goes with the app's name under the interface below.
const PATH: &str = "/dev/bluebabel/app";
/// How long one call to the bus or to another program on it may take.
const ANSWER_LIMIT: Duration = Duration::from_secs(2);
/// How long a launch goes on trying while the instance neither takes the request nor ends.
const CLAIM_LIMIT: Duration = Duration::from_secs(5);
/// The same for a launch that makes no request, and only waits for an instance to end.
const QUIT_LIMIT: Duration = Duration::from_secs(1);
const CLAIM_PAUSE: Duration = Duration::from_millis(50);

/// The variables with which a desktop lets a program it starts come to the front, and the
/// names under which one program passes them on to another.
const LAUNCH_VARIABLES: [(&str, &str); 2] = [
    ("XDG_ACTIVATION_TOKEN", "activation-token"),
    ("DESKTOP_STARTUP_ID", "desktop-startup-id"),
];

type PlatformData = HashMap<String, OwnedVariant>;

/// What the desktop gave this launch.
pub(crate) struct Launch(Vec<(&'static str, String)>);

impl Launch {
    /// Reads the environment. GPUI takes the token out of it as it creates the
    /// application, so this comes first.
    pub(crate) fn from_env() -> Self {
        Self(
            LAUNCH_VARIABLES
                .into_iter()
                .filter_map(|(variable, key)| Some((key, std::env::var(variable).ok()?)))
                .collect(),
        )
    }
}

pub(crate) enum Claim {
    /// This is the one instance. Without a message bus that gives the app its name it
    /// cannot tell and has no `Desktop`.
    First(Option<Desktop>),
    /// Another instance shows its window.
    Taken,
}

impl Launch {
    /// Makes this process the one instance of the app in the user's session, or asks the
    /// instance that runs for its window. A launch with options of its own does not do the
    /// latter, because the options would be lost.
    pub(crate) fn claim(self, has_options: bool) -> Result<Claim, String> {
        // GPUI runs without a display and draws nothing. Such an instance would keep the
        // later ones from showing a window.
        let is_set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
        if !["WAYLAND_DISPLAY", "DISPLAY"].into_iter().any(is_set) {
            return Err("BlueBabel needs a Wayland or X11 display".into());
        }
        zbus::block_on(self.claim_name(has_options))
    }

    async fn claim_name(self, has_options: bool) -> Result<Claim, String> {
        let (send, requests) = async_channel::unbounded();
        // The bus delivers calls as soon as the name is owned, so what answers them is
        // there before.
        let serving = async {
            let builder = Builder::session()
                .method_timeout(ANSWER_LIMIT)
                .serve_at(PATH, Application(send.clone()));
            Tray::serve_with(builder, send).build().await.ok()
        };
        // The builder's limit does not cover connecting.
        let (expire, expired) = async_channel::bounded::<()>(1);
        thread::spawn(move || {
            thread::sleep(ANSWER_LIMIT);
            drop(expire);
        });
        let limit = async {
            let _ = expired.recv().await;
            None
        };
        let Some(bus) = futures_lite::future::or(serving, limit).await else {
            return Ok(Claim::First(None));
        };
        let until = Instant::now() + if has_options { QUIT_LIMIT } else { CLAIM_LIMIT };
        loop {
            match bus
                .request_name_with_flags(APP_ID, RequestNameFlags::DO_NOT_QUEUE)
                .await
            {
                Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
                    let tray = Tray::new(bus);
                    return Ok(Claim::First(Some(Desktop { tray, requests })));
                }
                Ok(_) | Err(zbus::Error::NameTaken) => {}
                Err(error) => {
                    let _ = writeln!(io::stderr(), "cannot use the message bus: {error}");
                    return Ok(Claim::First(None));
                }
            }
            if !has_options && self.ask_for_window(&bus).await.is_ok() {
                return Ok(Claim::Taken);
            }
            // An instance that is quitting refuses the request until it has let go of the
            // name.
            if Instant::now() >= until {
                return Err(if has_options {
                    "BlueBabel is already running. Quit it before starting it with --trace-sessions"
                        .into()
                } else {
                    "BlueBabel is already running but does not respond".into()
                });
            }
            thread::sleep(CLAIM_PAUSE);
        }
    }

    async fn ask_for_window(&self, bus: &Connection) -> zbus::Result<()> {
        let data: HashMap<_, _> = self
            .0
            .iter()
            .map(|(key, value)| (*key, Variant::from(value.as_str())))
            .collect();
        bus.call_method(
            Some(APP_ID),
            PATH,
            Some("org.freedesktop.Application"),
            "Activate",
            &(data,),
        )
        .await?;
        Ok(())
    }
}

/// The interface through which a desktop or another launch starts an app that may be
/// running.
struct Application(Sender<Request>);

impl Application {
    /// Ends when the app has taken the request, and with an error when it is quitting.
    async fn show_window(&self, data: PlatformData) -> fdo::Result<()> {
        let quitting = || fdo::Error::Failed("the app is quitting".into());
        let (taken, answer) = async_channel::bounded(1);
        self.0
            .try_send(Request::ShowWindow {
                token: activation_token(&data),
                taken: Some(taken),
            })
            .map_err(|_| quitting())?;
        answer.recv().await.map_err(|_| quitting())
    }
}

#[interface(name = "org.freedesktop.Application")]
impl Application {
    async fn activate(&self, platform_data: PlatformData) -> fdo::Result<()> {
        self.show_window(platform_data).await
    }

    /// The app opens no files. A request to open some shows the window.
    async fn open(&self, _uris: Vec<String>, platform_data: PlatformData) -> fdo::Result<()> {
        self.show_window(platform_data).await
    }

    fn activate_action(
        &self,
        name: &str,
        _parameter: Vec<OwnedVariant>,
        _platform_data: PlatformData,
    ) -> fdo::Result<()> {
        Err(fdo::Error::InvalidArgs(format!("no action {name}")))
    }
}

/// The token for Wayland. A launcher passes the same value under both names.
fn activation_token(data: &PlatformData) -> Option<String> {
    LAUNCH_VARIABLES
        .iter()
        .find_map(|(_, key)| <&str>::try_from(data.get(*key)?).ok())
        .filter(|token| !token.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(entries: &[(&str, Variant<'static>)]) -> PlatformData {
        entries
            .iter()
            .map(|(key, value)| {
                let value = OwnedVariant::try_from(value.try_clone().unwrap()).unwrap();
                ((*key).to_owned(), value)
            })
            .collect()
    }

    #[test]
    fn the_path_follows_from_the_app_id() {
        assert_eq!(PATH, format!("/{}", APP_ID.replace('.', "/")));
    }

    #[test]
    fn a_launch_passes_on_the_token_the_desktop_gave_it() {
        let token = |entries: &[_]| activation_token(&data(entries));
        assert_eq!(token(&[]), None);
        assert_eq!(token(&[("activation-token", "".into())]), None);
        assert_eq!(token(&[("activation-token", 1u32.into())]), None);
        assert_eq!(
            token(&[
                ("desktop-startup-id", "id".into()),
                ("activation-token", "token".into()),
            ]),
            Some("token".into())
        );
        assert_eq!(
            token(&[("desktop-startup-id", "id".into())]),
            Some("id".into())
        );
    }
}
