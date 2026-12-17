//! Files and folders of the "Soluções" tree: names, creating, renaming, copying, moving and the trash.

pub mod names;

pub use names::{FileNameError, validate_file_name, windows_warning};
