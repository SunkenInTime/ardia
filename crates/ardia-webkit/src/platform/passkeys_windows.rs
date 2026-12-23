pub fn entitled() -> bool {
    true
}

pub fn access() -> Option<(bool, isize)> {
    Some((true, 0))
}

pub fn request(done: impl FnOnce() + Send + 'static) {
    done();
}
