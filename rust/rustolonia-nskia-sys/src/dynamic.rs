//! Loading libnskia at run time (the `dynamic` feature).

use std::ffi::{c_void, CStr, OsString};
use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::OnceLock;

static LIBRARY: OnceLock<Result<libloading::Library, LoadError>> = OnceLock::new();

/// Why libnskia could not be used.
#[derive(Clone, Debug)]
pub enum LoadError {
    /// The library could not be opened.
    NotFound { path: PathBuf, reason: String },
    /// The library was built from other bindings.
    HashMismatch {
        library: String,
        bindings: &'static str,
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::NotFound { path, reason } => {
                write!(f, "cannot load {}: {reason}", path.display())
            }
            LoadError::HashMismatch { library, bindings } => write!(
                f,
                "libnskia has binding hash {library}, these bindings {bindings}"
            ),
        }
    }
}

impl std::error::Error for LoadError {}

/// The library file name of the platform.
fn file_name() -> &'static str {
    if cfg!(windows) {
        "libnskia.dll"
    } else if cfg!(target_os = "macos") {
        "libnskia.dylib"
    } else {
        "libnskia.so"
    }
}

/// Where [`load`] looks for libnskia: `NSKIA_LIBRARY`, else next to the
/// executable or in its parent directory (test executables live in
/// `deps/`), else the system search path.
pub fn library_path() -> PathBuf {
    if let Some(p) = std::env::var_os("NSKIA_LIBRARY").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    if let Ok(exe) = std::env::current_exe() {
        for dir in exe.ancestors().skip(1).take(2) {
            let candidate = dir.join(file_name());
            if candidate.exists() {
                return candidate;
            }
        }
    }
    PathBuf::from(OsString::from(file_name()))
}

fn open() -> Result<libloading::Library, LoadError> {
    let path = library_path();
    let not_found = |e: libloading::Error| LoadError::NotFound {
        path: path.clone(),
        reason: e.to_string(),
    };
    // SAFETY: loading runs the library's initializers, Skia's static
    // constructors, which have no preconditions.
    let lib = unsafe { libloading::Library::new(&path) }.map_err(not_found)?;
    // SAFETY: the thunk takes nothing and returns a static NUL-terminated
    // string.
    let hash = unsafe {
        let f: libloading::Symbol<unsafe extern "C" fn() -> *const std::ffi::c_char> =
            lib.get(b"nskia_binding_hash\0").map_err(not_found)?;
        CStr::from_ptr(f()).to_string_lossy().into_owned()
    };
    if hash != crate::BINDING_HASH {
        return Err(LoadError::HashMismatch {
            library: hash,
            bindings: crate::BINDING_HASH,
        });
    }
    Ok(lib)
}

/// Loads libnskia (once per process) and checks its binding hash. Every
/// thunk call needs a successful load first.
pub fn load() -> Result<(), LoadError> {
    LIBRARY
        .get_or_init(open)
        .as_ref()
        .map(|_| ())
        .map_err(Clone::clone)
}

/// A thunk resolved on first use.
pub struct Symbol {
    name: &'static str,
    ptr: AtomicPtr<c_void>,
}

impl Symbol {
    #[doc(hidden)]
    pub const fn new(name: &'static str) -> Symbol {
        Symbol {
            name,
            ptr: AtomicPtr::new(std::ptr::null_mut()),
        }
    }

    /// The thunk's address. Panics when libnskia cannot be loaded or lacks
    /// the thunk (one of a backend this platform's build leaves out).
    #[doc(hidden)]
    pub fn get(&self) -> *mut c_void {
        let p = self.ptr.load(Ordering::Acquire);
        if !p.is_null() {
            return p;
        }
        let name = self.name.trim_end_matches('\0');
        let lib = match LIBRARY.get_or_init(open) {
            Ok(lib) => lib,
            Err(e) => panic!("{name}: {e}"),
        };
        // SAFETY: only the address is read; the generated wrapper casts it
        // to the thunk's signature.
        let p = unsafe { lib.get::<*mut c_void>(self.name.as_bytes()) }
            .map(|s| *s)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        self.ptr.store(p, Ordering::Release);
        p
    }
}
