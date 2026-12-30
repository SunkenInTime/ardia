use std::collections::{HashMap, HashSet};
use std::path::Path;
use syn::visit::{self, Visit};
use syn::{Type, UseTree};

#[derive(Default)]
struct Index {
    module: String,
    file: String,
    function: String,
    blocks: usize,
    imports: HashMap<String, String>,
    globs: HashMap<String, Vec<String>>,
    fields: HashMap<String, Vec<Type>>,
    statics: Vec<Static>,
}

struct Static {
    file: String,
    module: String,
    name: String,
    ty: Type,
    mutable: bool,
}

fn qualify(module: &str, path: &str) -> String {
    let module = module.split("::#").next().unwrap();
    let (root, _) = module.split_once("::").unwrap_or((module, ""));
    let mut base = module;
    let mut rest = path;
    while let Some(tail) = rest.strip_prefix("super::") {
        base = base.rsplit_once("::").map_or(base, |(parent, _)| parent);
        rest = tail;
    }
    if let Some(tail) = rest.strip_prefix("crate::") {
        format!("{root}::{tail}")
    } else if let Some(tail) = rest.strip_prefix("self::") {
        format!("{base}::{tail}")
    } else if base != module || !rest.contains("::") {
        format!("{base}::{rest}")
    } else {
        rest.to_owned()
    }
}

impl Index {
    fn import(&mut self, prefix: &str, tree: &UseTree) {
        let (name, target) = match tree {
            UseTree::Path(p) => return self.import(&format!("{prefix}{}::", p.ident), &p.tree),
            UseTree::Group(group) => {
                for item in &group.items {
                    self.import(prefix, item);
                }
                return;
            }
            UseTree::Name(item) => (&item.ident, &item.ident),
            UseTree::Rename(item) => (&item.rename, &item.ident),
            UseTree::Glob(_) => {
                self.globs
                    .entry(self.module.clone())
                    .or_default()
                    .push(qualify(&self.module, prefix));
                return;
            }
        };
        self.imports.insert(
            format!("{}::{name}", self.module),
            qualify(&self.module, &format!("{prefix}{target}")),
        );
    }

    fn resolve(&self, module: &str, path: &syn::Path) -> String {
        let mut segments = path.segments.iter().map(|s| s.ident.to_string());
        let first = segments.next().unwrap();
        let mut scope = module;
        let mut name = loop {
            let local = format!("{scope}::{first}");
            if self.fields.contains_key(&local) {
                break local;
            }
            if let Some(import) = self.imports.get(&local) {
                break import.clone();
            }
            if let Some(found) = self
                .globs
                .get(scope)
                .into_iter()
                .flatten()
                .map(|prefix| format!("{prefix}{first}"))
                .find(|key| self.fields.contains_key(key))
            {
                break found;
            }
            let Some((parent, _)) = scope.rsplit_once("::#") else {
                break first;
            };
            scope = parent;
        };
        for segment in segments {
            name.push_str("::");
            name.push_str(&segment);
        }
        qualify(scope, &name)
    }
}

impl Visit<'_> for Index {
    fn visit_block(&mut self, block: &syn::Block) {
        let len = self.module.len();
        if block
            .stmts
            .iter()
            .any(|stmt| matches!(stmt, syn::Stmt::Item(_)))
        {
            self.blocks += 1;
            self.module.push_str(&format!("::#{}", self.blocks));
        }
        visit::visit_block(self, block);
        self.module.truncate(len);
    }

    fn visit_item_mod(&mut self, item: &syn::ItemMod) {
        let len = self.module.len();
        self.module.push_str(&format!("::{}", item.ident));
        visit::visit_item_mod(self, item);
        self.module.truncate(len);
    }

    fn visit_item_use(&mut self, item: &syn::ItemUse) {
        self.import("", &item.tree);
    }

    fn visit_item_struct(&mut self, item: &syn::ItemStruct) {
        self.fields
            .entry(format!("{}::{}", self.module, item.ident))
            .or_default()
            .extend(item.fields.iter().map(|field| field.ty.clone()));
    }

    fn visit_item_type(&mut self, item: &syn::ItemType) {
        self.fields
            .entry(format!("{}::{}", self.module, item.ident))
            .or_default()
            .push((*item.ty).clone());
    }

    fn visit_item_fn(&mut self, item: &syn::ItemFn) {
        let len = self.function.len();
        self.function.push_str(&format!("{}::", item.sig.ident));
        visit::visit_item_fn(self, item);
        self.function.truncate(len);
    }

    fn visit_item_static(&mut self, item: &syn::ItemStatic) {
        self.statics.push(Static {
            file: self.file.clone(),
            module: self.module.clone(),
            name: format!("{}{}", self.function, item.ident),
            ty: (*item.ty).clone(),
            mutable: matches!(item.mutability, syn::StaticMutability::Mut(_)),
        });
        visit::visit_item_static(self, item);
    }
}

struct Contents<'a> {
    index: &'a Index,
    module: String,
    seen: HashSet<String>,
    collection: bool,
    atomic: bool,
    mutable: bool,
    once: usize,
}

impl Visit<'_> for Contents<'_> {
    fn visit_type_path(&mut self, ty: &syn::TypePath) {
        let name = self.index.resolve(&self.module, &ty.path);
        let (module, kind) = name.rsplit_once("::").unwrap();
        match kind {
            "PerScope" | "PhantomData" => return,
            "HashMap" | "BTreeMap" | "BTreeSet" | "HashSet" | "VecDeque" | "Vec" => {
                self.collection = true
            }
            "Mutex" | "RwLock" | "RefCell" | "Cell" | "UnsafeCell" => self.mutable = true,
            "OnceLock" | "LazyLock" => self.once += 1,
            _ if kind.starts_with("Atomic") => self.atomic = true,
            _ => {
                if let Some(fields) = self.index.fields.get(&name)
                    && self.seen.insert(name.clone())
                {
                    let parent = std::mem::replace(&mut self.module, module.to_owned());
                    for field in fields {
                        self.visit_type(field);
                    }
                    self.module = parent;
                }
            }
        }
        visit::visit_type_path(self, ty);
    }

    fn visit_parenthesized_generic_arguments(&mut self, _: &syn::ParenthesizedGenericArguments) {}

    fn visit_type_bare_fn(&mut self, _: &syn::TypeBareFn) {}
}

pub(super) fn sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

pub(super) fn process_wide_collections(root: &Path) -> Vec<String> {
    let webkit = root.join("../../webkit/src");
    let state = root.join("../../state/src");
    let mut files = Vec::new();
    sources(root, &mut files);
    sources(&webkit, &mut files);
    if state.join("control_scope.rs").exists() {
        files.push(state.join("control_scope.rs"));
    }
    files.sort();
    let mut index = Index::default();
    for file in files {
        let (base, prefix, package) = if file.starts_with(&webkit) {
            (webkit.as_path(), "webkit-crate/", "webkit")
        } else if file.starts_with(&state) {
            (state.as_path(), "state/", "state")
        } else {
            (root, "", "app")
        };
        let relative = file
            .strip_prefix(base)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        index.file = format!("{prefix}{relative}");
        index.module = package.to_owned();
        for part in relative.trim_end_matches(".rs").split('/') {
            if !matches!(part, "lib" | "mod") {
                index.module.push_str("::");
                index.module.push_str(part);
            }
        }
        let text =
            std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        let parsed = syn::parse_file(&text).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        index.visit_file(&parsed);
    }
    let mut found = Vec::new();
    for item in &index.statics {
        let file = &item.file;
        let mut contents = Contents {
            index: &index,
            module: item.module.clone(),
            seen: HashSet::new(),
            collection: false,
            atomic: false,
            mutable: item.mutable,
            once: 0,
        };
        contents.visit_type(&item.ty);
        let control = file.starts_with("control_")
            || file == "state/control_scope.rs"
            || file == "ipc.rs"
            || file.starts_with("ipc/");
        let write_once = match &item.ty {
            Type::Path(path) => {
                let name = index.resolve(&item.module, &path.path);
                name.ends_with("::OnceLock") || name.ends_with("::LazyLock")
            }
            _ => false,
        };
        let immutable = write_once && contents.once == 1 && !contents.mutable && !contents.atomic;
        if (contents.collection && !immutable)
            || (contents.atomic && (control || !contents.seen.is_empty()))
        {
            found.push(format!("{file} {}", item.name));
        }
    }
    found.sort();
    found
}
