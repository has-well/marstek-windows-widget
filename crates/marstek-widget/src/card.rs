//! Card in the notification center with the state of the battery.

use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

use marstek_core::{display::CardDisplay, texts::Texts};
use windows::{
    Data::Xml::Dom::XmlDocument,
    UI::Notifications::{
        NotificationData, NotificationUpdateResult, ToastNotification, ToastNotificationManager, ToastNotifier,
    },
    core::{HSTRING, Result, h},
};
use windows_registry::CURRENT_USER;

use crate::paths::Paths;

const APP_ID: &str = "Marstek.Widget";
const APP_KEY: &str = r"Software\Classes\AppUserModelId";
const SCHEME_KEY: &str = r"Software\Classes\marstek-widget";
const ICON: &[u8] = include_bytes!("../assets/icon.png");
/// Windows gets an update at most once a minute, unless the headline has changed.
const UPDATE_INTERVAL: Duration = Duration::from_secs(58);
/// The card is shown again from time to time, so that it does not expire.
const RENEW_INTERVAL: Duration = Duration::from_hours(12);

/// The card.
#[derive(Debug)]
pub struct Card {
    app_id: HSTRING,
    is_test: bool,
    icon: PathBuf,
    notifier: Option<ToastNotifier>,
    shown_at: Option<Instant>,
    updated_at: Option<Instant>,
    title: String,
}

impl Card {
    /// A card that is not shown yet.
    pub fn new(paths: &Paths) -> Self {
        let app_id = if paths.is_test {
            format!("{APP_ID}.Test")
        } else {
            APP_ID.to_owned()
        };
        Self {
            app_id: app_id.into(),
            is_test: paths.is_test,
            icon: paths.icon.clone(),
            notifier: None,
            shown_at: None,
            updated_at: None,
            title: String::new(),
        }
    }

    /// Shows or updates the card.
    pub fn show(&mut self, display: &CardDisplay, texts: &Texts) {
        let is_recent = |time: Option<Instant>, interval| time.is_some_and(|time| time.elapsed() < interval);
        if display.title == self.title && is_recent(self.updated_at, UPDATE_INTERVAL) {
            return;
        }
        let is_new = !is_recent(self.shown_at, RENEW_INTERVAL);
        match self.send(display, texts, is_new) {
            Ok(is_shown) => {
                let now = Some(Instant::now());
                if is_shown {
                    self.shown_at = now;
                }
                self.updated_at = now;
                self.title.clone_from(&display.title);
            }
            Err(error) => log::warn!("The card was not updated: {error}"),
        }
    }

    /// Removes the card.
    pub fn remove(&mut self) {
        self.shown_at = None;
        self.updated_at = None;
        let removed = ToastNotificationManager::History()
            .and_then(|history| history.RemoveGroupedTagWithId(h!("status"), h!("status"), &self.app_id));
        if let Err(error) = removed {
            log::info!("The card was not removed: {error}");
        }
    }

    /// Returns whether a new card was shown. If the user has dismissed the old one, it returns with the next reading.
    fn send(&mut self, display: &CardDisplay, texts: &Texts, is_new: bool) -> Result<bool> {
        let notifier = match &self.notifier {
            Some(notifier) => notifier,
            None => self
                .notifier
                .insert(create_notifier(&self.app_id, self.is_test, &self.icon)?),
        };
        let data = create_data(display)?;
        let is_updated = !is_new
            && notifier.UpdateWithTagAndGroup(&data, h!("status"), h!("status"))?
                == NotificationUpdateResult::Succeeded;
        if !is_updated {
            notifier.Show(&create_toast(&data, texts)?)?;
        }
        Ok(!is_updated)
    }
}

/// Removes everything that was written to the registry for the card.
pub fn unregister() {
    for key in [format!(r"{APP_KEY}\{APP_ID}"), SCHEME_KEY.to_owned()] {
        if CURRENT_USER.open(&key).is_ok()
            && let Err(error) = CURRENT_USER.remove_tree(&key)
        {
            log::warn!("The registration of the card was not removed: {error}");
        }
    }
}

fn create_notifier(app_id: &HSTRING, is_test: bool, icon: &PathBuf) -> Result<ToastNotifier> {
    if !icon.exists()
        && let Err(error) = fs::write(icon, ICON)
    {
        log::info!("The icon of the card was not saved: {error}");
    }
    let app = CURRENT_USER.create(format!(r"{APP_KEY}\{}", app_id.to_string_lossy()))?;
    app.set_string("DisplayName", "Marstek")?;
    app.set_string("IconUri", icon.to_string_lossy())?;
    // A test copy must not take over the link of the installed widget.
    if !is_test && let Ok(executable) = std::env::current_exe() {
        let scheme = CURRENT_USER.create(SCHEME_KEY)?;
        scheme.set_string("", "URL:Marstek Widget")?;
        scheme.set_string("URL Protocol", "")?;
        let command = scheme.create(r"shell\open\command")?;
        command.set_string("", format!("\"{}\" \"%1\"", executable.display()))?;
    }
    ToastNotificationManager::CreateToastNotifierWithId(app_id)
}

fn create_data(display: &CardDisplay) -> Result<NotificationData> {
    let data = NotificationData::new()?;
    data.SetSequenceNumber(0)?;
    let values = data.Values()?;
    for (name, value) in [
        ("title", &display.title),
        ("line", &display.line),
        ("progressTitle", &display.progress_title),
        ("progress", &format!("{:.2}", display.progress)),
        ("progressText", &display.progress_text),
        ("status", &display.status),
    ] {
        values.Insert(&HSTRING::from(name), &HSTRING::from(value))?;
    }
    Ok(data)
}

fn create_toast(data: &NotificationData, texts: &Texts) -> Result<ToastNotification> {
    let content = XmlDocument::new()?;
    content.LoadXml(&HSTRING::from(format!(
        "<toast activationType='protocol' launch='marstek-widget:open'>
           <visual><binding template='ToastGeneric'>
             <text>{{title}}</text><text>{{line}}</text>
             <progress title='{{progressTitle}}' value='{{progress}}' valueStringOverride='{{progressText}}'
               status='{{status}}'/>
           </binding></visual>
           <actions><action content='{}' activationType='protocol' arguments='marstek-widget:open'/></actions>
           <audio silent='true'/>
         </toast>",
        texts.card_open
    )))?;
    let toast = ToastNotification::CreateToastNotification(&content)?;
    toast.SetTag(h!("status"))?;
    toast.SetGroup(h!("status"))?;
    toast.SetSuppressPopup(true)?;
    toast.SetExpiresOnReboot(true)?;
    toast.SetData(data)?;
    Ok(toast)
}
