use super::*;

pub struct Root {
    dir: Dir,
    pub path: PathBuf,
    pub resolved: PathBuf,
}

fn base_and_parts(path: &Path) -> io::Result<(PathBuf, Vec<String>)> {
    let mut base = PathBuf::new();
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir if parts.is_empty() => base.push(component),
            Component::Normal(name) => parts.push(
                name.to_str()
                    .ok_or_else(|| unsafe_path(path.to_path_buf()))?
                    .to_string(),
            ),
            _ => return Err(unsafe_path(path.to_path_buf())),
        }
    }
    if base.as_os_str().is_empty() || !path.is_absolute() {
        return Err(unsafe_path(path.to_path_buf()));
    }
    Ok((base, parts))
}

impl Root {
    fn walk(path: &Path, create: bool) -> io::Result<Option<Root>> {
        let (base, parts) = base_and_parts(path)?;
        let base_access = match (parts.is_empty(), create) {
            (true, true) => Access::Write,
            (true, false) => Access::Read,
            (false, _) => Access::Traverse,
        };
        let mut dir = Dir {
            file: sys::open_base(&base, base_access)?,
            path: base,
        };
        let last = parts.len();
        for (index, part) in parts.iter().enumerate() {
            let access = if index + 1 == last {
                Access::Read
            } else {
                Access::Traverse
            };
            let next = match dir.child_with(part, access, false)? {
                Some(next) if create && index + 1 == last => {
                    dir.child_with(part, Access::Write, true)?.or(Some(next))
                }
                Some(next) => Some(next),
                None if create => dir.child_with(part, Access::Write, true)?,
                None => None,
            };
            let Some(next) = next else {
                return Ok(None);
            };
            dir = next;
        }
        let resolved = final_path(&dir.file)?;
        dir.path = path.to_path_buf();
        Ok(Some(Root {
            dir,
            path: path.to_path_buf(),
            resolved,
        }))
    }

    pub fn new(path: &Path) -> io::Result<Root> {
        Root::walk(path, false)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such folder"))
    }

    pub fn open_or_create(path: &Path) -> io::Result<Root> {
        Root::walk(path, true)?.ok_or_else(|| unsafe_path(path.to_path_buf()))
    }

    pub fn dir(&self) -> &Dir {
        &self.dir
    }

    pub fn folder(&self, parts: &[&str], create: bool) -> io::Result<Option<Dir>> {
        let mut current = Dir {
            file: self.dir.file.try_clone()?,
            path: self.path.clone(),
        };
        for part in parts {
            match current.child(part, create)? {
                Some(next) => current = next,
                None => return Ok(None),
            }
        }
        if !within(&final_path(&current.file)?, &self.resolved) {
            return Err(unsafe_path(current.path));
        }
        Ok(Some(current))
    }
}
