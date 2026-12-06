//! COM initialisation for worker threads (multithreaded apartment).

use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

/// Initialises COM on the current thread and balances it on drop.
#[derive(Debug)]
pub(crate) struct ComApartment {
    usable: bool,
    owned: bool,
}

impl ComApartment {
    pub(crate) fn init() -> Self {
        // SAFETY: plain COM initialisation of the calling thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            // S_OK or S_FALSE: both must be balanced by CoUninitialize.
            Self { usable: true, owned: true }
        } else {
            // Already initialised in another mode: COM still works, but it is not ours to release.
            Self { usable: hr == RPC_E_CHANGED_MODE, owned: false }
        }
    }

    pub(crate) fn is_ok(&self) -> bool {
        self.usable
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: balances the successful CoInitializeEx in `init` on the same thread.
            unsafe { CoUninitialize() };
        }
    }
}
