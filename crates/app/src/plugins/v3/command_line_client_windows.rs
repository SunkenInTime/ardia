use std::path::Path;

use crate::ipc::socket::{Pipe, own_pipe_name};

pub fn private_folder() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

pub fn copy_link(from: &Path, _to: &Path) {
    panic!(
        "the data folder holds a link on Windows: {}",
        from.display()
    );
}

pub struct Client(Pipe);

impl Client {
    pub fn connect(socket: &Path) -> Client {
        Client(Pipe::open(&own_pipe_name(socket).unwrap()).unwrap())
    }

    pub fn still_connected(&mut self) -> bool {
        !self.0.peer_left()
    }
}
