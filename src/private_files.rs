//! Owner-only storage for vocabulary, settings and usage data on Linux.
use std::fs::{DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

// Only tighten permissions on voicer's own directories, never their XDG parents.
fn prepare_dir(dir: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let handle = File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(dir)?;
    handle.set_permissions(Permissions::from_mode(0o700))
}

// Cover upgrades even when the user never edits an existing dictionary or settings file.
fn restrict_existing(dir: &Path, names: &[&str]) -> io::Result<()> {
    if !dir.try_exists()? {
        return Ok(());
    }
    prepare_dir(dir)?;
    for name in names {
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(dir.join(name))
        {
            Ok(file) => file,
            Err(e)
                if e.kind() == io::ErrorKind::NotFound || e.raw_os_error() == Some(libc::ELOOP) =>
            {
                continue;
            }
            Err(e) => return Err(e),
        };
        let meta = file.metadata()?;
        if meta.is_file() && meta.nlink() == 1 && meta.mode() & 0o077 != 0 {
            file.set_permissions(Permissions::from_mode(meta.mode() & 0o600))?;
        }
    }
    Ok(())
}

pub fn secure_existing() {
    for (base, names) in [
        (
            dirs::config_dir(),
            &["dictionary.txt", "config.toml", "config.toml.bak"][..],
        ),
        (dirs::state_dir(), &["settings.toml", "stats.tsv"][..]),
    ] {
        if let Some(base) = base
            && let Err(e) = restrict_existing(&base.join("voicer"), names)
        {
            eprintln!("could not restrict voicer data permissions: {e}");
        }
    }
}

/// Stage a 0600 file beside the destination so replacement is atomic. Never replace
/// a symlink (for example a dictionary managed by a dotfiles tool).
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    let dir = path.parent().expect("voicer data file has a parent");
    prepare_dir(dir)?;
    if path.is_symlink() {
        return Err(io::Error::other("refusing to replace a symbolic link"));
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(text.as_bytes())?;
    tmp.persist(path)?;
    Ok(())
}

pub fn create_dictionary(path: &Path, template: &str) -> io::Result<()> {
    let dir = path.parent().expect("dictionary has a parent");
    prepare_dir(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(template.as_bytes())?;
    match tmp.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e.error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().mode() & 0o777
    }

    #[test]
    fn creates_private_files_without_overwriting_an_existing_dictionary() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("voicer");
        let path = dir.join("dictionary.txt");
        create_dictionary(&path, "original").unwrap();
        create_dictionary(&path, "template").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "original");
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&path), 0o600);
        write(&path, "updated").unwrap();
        assert_eq!(mode(&path), 0o600);
        assert_eq!(fs::read_to_string(&path).unwrap(), "updated");
    }

    #[test]
    fn upgrades_only_private_data_and_does_not_follow_links() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("voicer");
        fs::create_dir(&dir).unwrap();
        let settings = dir.join("settings.toml");
        let outside = root.path().join("outside");
        for path in [&settings, &outside] {
            fs::write(path, "original").unwrap();
            fs::set_permissions(path, Permissions::from_mode(0o644)).unwrap();
        }
        let link = dir.join("stats.tsv");
        symlink(&outside, &link).unwrap();
        restrict_existing(&dir, &["settings.toml", "stats.tsv"]).unwrap();
        assert_eq!(mode(&settings), 0o600);
        assert_eq!(mode(&dir), 0o700);
        assert!(write(&link, "updated").is_err());
        assert_eq!(mode(&outside), 0o644);
        assert_eq!(fs::read_to_string(&outside).unwrap(), "original");
    }
}
