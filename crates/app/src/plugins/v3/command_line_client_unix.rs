use std::io::{ErrorKind, Read};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

pub struct Folder {
    _folder: tempfile::TempDir,
    path: PathBuf,
}

impl Folder {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

pub fn private_folder() -> Folder {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().canonicalize().unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    Folder {
        _folder: folder,
        path,
    }
}

pub fn copy_link(from: &Path, to: &Path) {
    symlink(std::fs::read_link(from).unwrap(), to).unwrap();
}

pub struct Client(UnixStream);

impl Client {
    pub fn connect(socket: &Path) -> Client {
        let stream = UnixStream::connect(socket).unwrap();
        stream.set_nonblocking(true).unwrap();
        Client(stream)
    }

    pub fn still_connected(&mut self) -> bool {
        self.0
            .read(&mut [0u8; 16])
            .is_err_and(|problem| problem.kind() == ErrorKind::WouldBlock)
    }
}
