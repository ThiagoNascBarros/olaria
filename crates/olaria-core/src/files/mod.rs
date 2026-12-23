//! Files and folders of the "Soluções" tree: names, creating, renaming, copying, moving and the trash.

pub mod copy;
pub mod moving;
pub mod names;
pub mod ops;
pub mod trash;

pub use copy::{copy_into, copy_name, is_inside};
pub use moving::{ConflictChoice, MovePlan, move_to, plan_move};
pub use names::{FileNameError, validate_file_name, windows_warning};
pub use ops::{
    FileOpError, child_names, companions, create_folder, remap, rename, suggest_folder_name,
    suggest_folder_name_among,
};
pub use trash::{Trash, TrashOutcome, count_files, delete_permanently};
