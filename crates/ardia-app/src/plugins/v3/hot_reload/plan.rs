use std::collections::BTreeSet;

use super::super::manifest::{MANIFEST_FILE, ManifestV3};

pub const RUNTIME_EXTENSIONS: &[&str] = &["ts", "tsx", "js", "jsx", "mjs", "cjs", "json"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Manifest,
    Runtime,
    PageAssets,
    Extension(String),
    Ignored,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub manifest: bool,
    pub runtime: bool,
    pub page_assets: bool,
    pub extensions: BTreeSet<String>,
    pub files: Vec<String>,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        !self.manifest && !self.runtime && !self.page_assets && self.extensions.is_empty()
    }

    pub fn restarts_runtime(&self) -> bool {
        self.manifest || self.runtime
    }
}

fn tidy(path: &str) -> &str {
    path.trim_start_matches("./").trim_end_matches('/')
}

fn beneath<'a>(relative: &'a str, folder: &str) -> Option<&'a str> {
    let folder = tidy(folder);
    let rest = relative
        .strip_prefix(folder)
        .filter(|_| !folder.is_empty())?;
    if rest.is_empty() {
        Some(rest)
    } else {
        rest.strip_prefix('/')
    }
}

fn hidden(relative: &str) -> bool {
    relative
        .split('/')
        .any(|part| part.is_empty() || part.starts_with('.'))
}

fn extension_of(relative: &str) -> Option<String> {
    let name = relative.rsplit('/').next()?;
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty()).then(|| extension.to_ascii_lowercase())
}

fn page_assets(manifest: &ManifestV3) -> impl Iterator<Item = &str> {
    let contributions = &manifest.contributions;
    let styles = contributions.styles.iter().flat_map(|decl| &decl.css);
    let scripts = contributions.scripts.iter().flat_map(|decl| &decl.js);
    styles.chain(scripts).map(|path| tidy(path))
}

fn extension_with<'a>(manifest: &'a ManifestV3, relative: &str) -> Option<&'a str> {
    let extensions = &manifest.contributions.extensions;
    let decl = extensions.iter().find(|decl| {
        beneath(relative, &decl.stored_as).is_some_and(|rest| rest.is_empty() || !hidden(rest))
    })?;
    Some(&decl.name)
}

fn respelled(manifest: &ManifestV3, relative: &str, changed: &[String]) -> bool {
    changed.iter().any(|other| {
        let other = tidy(other);
        other != relative
            && other.eq_ignore_ascii_case(relative)
            && extension_with(manifest, other).is_none()
    })
}

pub fn classify(manifest: &ManifestV3, relative: &str) -> Change {
    let relative = tidy(relative);
    if relative == MANIFEST_FILE {
        return Change::Manifest;
    }
    if let Some(name) = extension_with(manifest, relative) {
        return Change::Extension(name.to_owned());
    }
    if page_assets(manifest).any(|path| path == relative) {
        return Change::PageAssets;
    }
    if hidden(relative) {
        return Change::Ignored;
    }
    match extension_of(relative).as_deref() {
        Some("css") => Change::PageAssets,
        Some(extension) if RUNTIME_EXTENSIONS.contains(&extension) => Change::Runtime,
        _ => Change::Ignored,
    }
}

pub fn plan(manifest: &ManifestV3, changed: &[String]) -> Plan {
    let mut plan = Plan::default();
    for relative in changed {
        match classify(manifest, relative) {
            Change::Manifest => plan.manifest = true,
            Change::Runtime => plan.runtime = true,
            Change::PageAssets => plan.page_assets = true,
            Change::Extension(name) => {
                let relative = tidy(relative);
                plan.extensions.insert(name);
                plan.page_assets |=
                    page_assets(manifest).any(|path| path.eq_ignore_ascii_case(relative));
                plan.manifest |= respelled(manifest, relative, changed);
            }
            Change::Ignored => continue,
        }
        plan.files.push(relative.clone());
    }
    plan
}

pub fn unparsed(changed: &[String]) -> Plan {
    let mut plan = Plan::default();
    for relative in changed {
        let relative = tidy(relative);
        if !hidden(relative) {
            plan.manifest = true;
            plan.files.push(relative.to_owned());
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kitchen_sink() -> ManifestV3 {
        let text = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../extras/plugins/kitchen-sink/plugin.json"),
        )
        .unwrap();
        super::super::super::manifest::parse(&text).expect("the kitchen sink parses")
    }

    #[test]
    fn every_kind_of_plugin_file_maps_to_its_own_reload() {
        let manifest = kitchen_sink();
        assert_eq!(classify(&manifest, "plugin.json"), Change::Manifest);
        assert_eq!(classify(&manifest, "src/panel.tsx"), Change::Runtime);
        assert_eq!(classify(&manifest, "./src/main.ts"), Change::Runtime);
        assert_eq!(classify(&manifest, "src/worker.ts"), Change::Runtime);
        assert_eq!(classify(&manifest, "styles/page.css"), Change::PageAssets);
        assert_eq!(classify(&manifest, "scripts/inject.js"), Change::PageAssets);
        assert_eq!(
            classify(&manifest, "ext/background.js"),
            Change::Extension("companion".into())
        );
        assert_eq!(
            classify(&manifest, "ext/manifest.json"),
            Change::Extension("companion".into())
        );
        assert_eq!(classify(&manifest, "README.md"), Change::Ignored);
        assert_eq!(classify(&manifest, "src/.panel.tsx.swp"), Change::Ignored);
        assert_eq!(classify(&manifest, "extras/x.ts"), Change::Runtime);
    }

    #[test]
    fn a_plan_merges_a_burst_of_edits() {
        let manifest = kitchen_sink();
        let changed = vec![
            "styles/page.css".to_owned(),
            "ext/content.js".to_owned(),
            "README.md".to_owned(),
        ];
        let plan = plan(&manifest, &changed);
        assert!(!plan.restarts_runtime());
        assert!(plan.page_assets);
        assert_eq!(
            plan.extensions.iter().cloned().collect::<Vec<_>>(),
            vec!["companion".to_owned()]
        );
        assert_eq!(plan.files, vec!["styles/page.css", "ext/content.js"]);
        assert!(super::plan(&manifest, &["notes.txt".to_owned()]).is_empty());
        assert!(super::plan(&manifest, &["src/panel.tsx".to_owned()]).restarts_runtime());
    }

    #[test]
    fn a_page_asset_inside_an_extension_refreshes_both() {
        let mut manifest = kitchen_sink();
        manifest.contributions.styles[0].css = vec!["Ext/page.css".into()];
        manifest.contributions.scripts[0].js = vec!["ext/.page/inject.js".into()];
        for (file, page_assets, extension) in [
            ("ext/page.css", true, true),
            ("ext/other.css", false, true),
            ("ext/.page/inject.js", true, false),
            ("ext/.page/other.js", false, false),
        ] {
            let plan = plan(&manifest, &[file.to_owned()]);
            let found = (plan.page_assets, plan.extensions.contains("companion"));
            assert_eq!(found, (page_assets, extension), "{file}");
            assert!(!plan.restarts_runtime(), "{file}");
        }
    }

    #[test]
    fn an_extension_renamed_only_in_case_is_looked_up_again() {
        let mut manifest = kitchen_sink();
        for (stored_as, changed, again) in [
            (".Ext", [".Ext/icon.png", ".ext/icon.png"], true),
            ("Tool.crx", ["Tool.crx", "tool.crx"], true),
            (".Ext", [".Ext/Icon.png", ".Ext/icon.png"], false),
            (".Ext", [".Ext/icon.png", ".ext/other.png"], false),
            (".Ext", [".ext/Icon.png", ".ext/icon.png"], false),
        ] {
            manifest.contributions.extensions[0].stored_as = stored_as.into();
            let plan = plan(&manifest, &changed.map(str::to_owned));
            assert_eq!(plan.restarts_runtime(), again, "{changed:?}");
        }
    }

    #[test]
    fn a_plugin_whose_manifest_does_not_parse_restarts_on_any_visible_save() {
        let plan = unparsed(&[
            "plugin.json".to_owned(),
            "src/.main.ts.swp".to_owned(),
            "styles/page.css".to_owned(),
        ]);
        assert!(plan.restarts_runtime());
        assert_eq!(plan.files, vec!["plugin.json", "styles/page.css"]);
        assert!(unparsed(&[".git/HEAD".to_owned()]).is_empty());
    }

    #[test]
    fn a_folder_named_like_an_extension_prefix_is_not_inside_it() {
        assert_eq!(beneath("ext/a.js", "ext"), Some("a.js"));
        assert_eq!(beneath("ext/a.js", "./ext/"), Some("a.js"));
        assert_eq!(beneath("tool.crx", "tool.crx"), Some(""));
        assert_eq!(beneath("extra/a.js", "ext"), None);
        assert_eq!(beneath("a.js", ""), None);
    }

    #[test]
    fn an_extension_is_followed_under_the_name_its_folder_has() {
        let mut manifest = kitchen_sink();
        manifest.contributions.extensions[0].stored_as = ".Ext".into();
        manifest.contributions.styles[0].css = vec![".styles/page.css".into()];
        assert_eq!(classify(&manifest, ".styles/page.css"), Change::PageAssets);
        assert_eq!(classify(&manifest, ".styles/other.css"), Change::Ignored);
        let companion = Change::Extension("companion".into());
        for file in [".Ext/background.js", ".Ext/icons/16.png"] {
            assert_eq!(classify(&manifest, file), companion, "{file}");
        }
        for file in [".Ext/.background.js.swp", ".Ext/.git/HEAD", ".ext/icon.png"] {
            assert_eq!(classify(&manifest, file), Change::Ignored, "{file}");
        }
    }
}
