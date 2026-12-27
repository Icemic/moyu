//! Platform queries for OS-level appearance properties such as the user accent color.

/// Convert a Windows DWM ABGR `u32` color (`0xAABBGGRR`) into a lowercase `#rrggbb` string.
#[allow(dead_code)]
pub(crate) fn abgr_u32_to_hex(abgr: u32) -> String {
    let r = abgr & 0xff;
    let g = (abgr >> 8) & 0xff;
    let b = (abgr >> 16) & 0xff;
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Read the operating system accent color as a `#rrggbb` hex string when available.
///
/// Returns `None` on platforms where accent color querying is unsupported or unavailable.
pub fn read_system_accent_color() -> Option<String> {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use windows::Win32::Foundation::ERROR_SUCCESS;
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
        use windows::core::w;

        let mut value: u32 = 0;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"Software\Microsoft\Windows\DWM"),
                w!("AccentColor"),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut value).cast::<c_void>()),
                Some(&raw mut size),
            )
        };
        if status == ERROR_SUCCESS && size == std::mem::size_of::<u32>() as u32 {
            Some(abgr_u32_to_hex(value))
        } else {
            None
        }
    }

    // Pending macOS hardware verification: query `[NSColor controlAccentColor]` in sRGB.
    #[cfg(macos)]
    {
        None
    }

    #[cfg(not(any(windows, macos)))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_windows_dwm_abgr_to_hex() {
        assert_eq!(abgr_u32_to_hex(0xffd4_7800), "#0078d4");
        assert_eq!(abgr_u32_to_hex(0xff00_00ff), "#ff0000");
        assert_eq!(abgr_u32_to_hex(0xff00_ff00), "#00ff00");
        assert_eq!(abgr_u32_to_hex(0xffff_0000), "#0000ff");
    }
}
