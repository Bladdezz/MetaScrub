//! Native file bridge for MetaScrub on iOS and Android.
//!
//! Phones have no drag and drop, and Android's pickers hand out `content://`
//! URIs instead of paths. This plugin talks to the platform pickers and share
//! sheets and always works on plain files in the app's own cache directory, so
//! `metascrub-core` never has to know which platform it runs on.
//!
//! The plugin exposes a Rust API only (no JavaScript commands): the app calls
//! it from its own commands. On desktop it is not registered.

#[cfg(mobile)]
mod mobile;

mod error;
mod models;

pub use error::{Error, Result};
pub use models::*;

#[cfg(mobile)]
pub use mobile::MobileFiles;

#[cfg(mobile)]
use tauri::{
    plugin::{Builder, TauriPlugin},
    Manager, Runtime,
};

/// Access the plugin from an [`tauri::App`], [`tauri::AppHandle`] or window.
#[cfg(mobile)]
pub trait MobileFilesExt<R: Runtime> {
    fn mobile_files(&self) -> &MobileFiles<R>;
}

#[cfg(mobile)]
impl<R: Runtime, T: Manager<R>> MobileFilesExt<R> for T {
    fn mobile_files(&self) -> &MobileFiles<R> {
        self.state::<MobileFiles<R>>().inner()
    }
}

/// Initializes the plugin.
#[cfg(mobile)]
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("mobile-files")
        .setup(|app, api| {
            app.manage(mobile::init(app, api)?);
            Ok(())
        })
        .build()
}
