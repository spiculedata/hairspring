//! How a path is written in a notice: from the project folder. A notice goes into the pack, and whoever gets the pack has no
//! need to know where on this computer the project was.
use crate::mounts::resolve;
use crate::report::clean;
use std::path::{Component, Path, PathBuf};

/// `path` with every link in the folders above it followed, and itself not.
fn with_real_folder(path: &Path) -> Option<PathBuf> {
    Some(resolve(path.parent()?)?.join(path.file_name()?))
}

/// `path` as seen from `folder`. Both are full paths.
fn from(folder: &Path, path: &Path) -> PathBuf {
    let (mut above, mut below) = (folder.components().peekable(), path.components().peekable());
    while above.peek().is_some() && above.peek() == below.peek() {
        above.next();
        below.next();
    }
    above.map(|_| Component::ParentDir).chain(below).collect()
}

/// `path` for a notice: `./conf`, or `../other/file`. `project_dir` has no link in it.
pub(crate) fn near(project_dir: &Path, path: &Path) -> String {
    let real = with_real_folder(path).unwrap_or_else(|| path.to_path_buf());
    let inside = [path, &real]
        .into_iter()
        .find_map(|p| p.strip_prefix(project_dir).ok());
    let shown = match inside {
        Some(inside) => Path::new(".").join(inside),
        None if path.is_absolute() => from(project_dir, &real),
        None => path.to_path_buf(),
    };
    let shown = shown.display().to_string();
    match shown.strip_suffix('/').unwrap_or(&shown) {
        "." => "the project folder".into(),
        shown => clean(shown),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_shown_from_the_project_folder() {
        let near = |path: &str| near(Path::new("/no/project"), Path::new(path));
        assert_eq!(near("/no/project"), "the project folder");
        assert_eq!(near("/no/project/a/b"), "./a/b");
        assert_eq!(near("/no/other/b"), "../other/b");
        assert_eq!(near("/x"), "../../x");
        assert_eq!(near("a.env"), "a.env");
    }
}
