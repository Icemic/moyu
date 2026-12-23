use std::fmt;

use crate::sync::Mutex;

/// Error returned when reading from or writing to a clipboard.
#[derive(Debug)]
pub enum ClipboardError {
    /// The current platform or runtime does not support clipboard access.
    Unsupported,
    /// The underlying platform clipboard call failed.
    Platform(anyhow::Error),
}

impl fmt::Display for ClipboardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => write!(f, "clipboard is not supported on this platform"),
            Self::Platform(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ClipboardError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Unsupported => None,
            Self::Platform(error) => Some(error.as_ref()),
        }
    }
}

pub type ClipboardResult<T> = Result<T, ClipboardError>;

/// System clipboard adapter.
///
/// On desktop targets this lazily initializes and holds an `arboard::Clipboard`
/// instance so clipboard ownership stays alive on Linux X11. Non-desktop targets
/// return [`ClipboardError::Unsupported`].
#[cfg(desktop)]
pub struct PlatformClipboard {
    inner: Mutex<Option<arboard::Clipboard>>,
}

#[cfg(desktop)]
impl PlatformClipboard {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(None),
        }
    }

    pub fn read_text(&self) -> ClipboardResult<Option<String>> {
        let mut guard = self.inner.lock();
        if guard.is_none() {
            let clipboard = arboard::Clipboard::new()
                .map_err(|error| ClipboardError::Platform(anyhow::Error::new(error)))?;
            *guard = Some(clipboard);
        }

        let clipboard = guard.as_mut().unwrap();
        match clipboard.get_text() {
            Ok(text) => Ok(Some(text)),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(error) => {
                *guard = None;
                Err(ClipboardError::Platform(anyhow::Error::new(error)))
            }
        }
    }

    pub fn write_text(&self, text: &str) -> ClipboardResult<()> {
        let mut guard = self.inner.lock();
        if guard.is_none() {
            let clipboard = arboard::Clipboard::new()
                .map_err(|error| ClipboardError::Platform(anyhow::Error::new(error)))?;
            *guard = Some(clipboard);
        }

        let clipboard = guard.as_mut().unwrap();
        if let Err(error) = clipboard.set_text(text.to_owned()) {
            *guard = None;
            return Err(ClipboardError::Platform(anyhow::Error::new(error)));
        }
        Ok(())
    }
}

#[cfg(not(desktop))]
pub struct PlatformClipboard;

#[cfg(not(desktop))]
impl PlatformClipboard {
    pub fn new() -> Self {
        Self
    }

    pub fn read_text(&self) -> ClipboardResult<Option<String>> {
        Err(ClipboardError::Unsupported)
    }

    pub fn write_text(&self, _text: &str) -> ClipboardResult<()> {
        Err(ClipboardError::Unsupported)
    }
}

impl Default for PlatformClipboard {
    fn default() -> Self {
        Self::new()
    }
}

/// In-memory clipboard used by headless runtimes and automated checks.
pub struct MemoryClipboard {
    text: Mutex<Option<String>>,
}

impl MemoryClipboard {
    pub fn new() -> Self {
        Self {
            text: Mutex::new(None),
        }
    }

    pub fn read_text(&self) -> ClipboardResult<Option<String>> {
        Ok(self.text.lock().clone())
    }

    pub fn write_text(&self, text: &str) -> ClipboardResult<()> {
        *self.text.lock() = Some(text.to_owned());
        Ok(())
    }
}

impl Default for MemoryClipboard {
    fn default() -> Self {
        Self::new()
    }
}
