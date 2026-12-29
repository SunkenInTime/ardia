use super::host::owner_of;
use super::manifest::ManifestV3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declared {
    pub plugin: String,
    pub command: String,
    pub title: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Resolved {
    Found(Declared),
    Unknown,
    Ambiguous(Vec<String>),
}

pub fn deliverable(_manifest: &ManifestV3) -> bool {
    true
}

pub fn listed(manifest: &ManifestV3) -> Vec<Declared> {
    if !deliverable(manifest) {
        return Vec::new();
    }
    let mut seen = std::collections::BTreeSet::new();
    manifest
        .commands
        .iter()
        .filter(|command| seen.insert(command.id.as_str()))
        .map(|command| Declared {
            plugin: manifest.id.clone(),
            command: command.id.clone(),
            title: command.title.clone(),
        })
        .collect()
}

pub fn qualified(plugin: &str, command: &str) -> String {
    format!("{}/{command}", owner_of(plugin))
}

pub fn resolve(declared: &[Declared], target: &str) -> Resolved {
    if let Some(found) = declared
        .iter()
        .find(|known| qualified(&known.plugin, &known.command) == target)
    {
        return Resolved::Found(found.clone());
    }
    let matching: Vec<&Declared> = declared
        .iter()
        .filter(|known| known.command == target)
        .collect();
    match matching.as_slice() {
        [] => Resolved::Unknown,
        [only] => Resolved::Found((*only).clone()),
        many => Resolved::Ambiguous(
            many.iter()
                .map(|known| qualified(&known.plugin, &known.command))
                .collect(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declared(plugin: &str, command: &str) -> Declared {
        Declared {
            plugin: plugin.into(),
            command: command.into(),
            title: command.to_uppercase(),
        }
    }

    #[test]
    fn bare_ids_resolve_to_their_one_plugin() {
        let all = vec![declared("a", "a.go"), declared("b", "b.go")];
        assert_eq!(
            resolve(&all, "b.go"),
            Resolved::Found(declared("b", "b.go"))
        );
        assert_eq!(resolve(&all, "c.go"), Resolved::Unknown);
        assert_eq!(resolve(&all, ""), Resolved::Unknown);
    }

    #[test]
    fn a_plugin_that_repeats_a_command_lists_it_once() {
        let manifest = super::super::manifest::parse(
            &serde_json::json!({
                "manifest": 3, "id": "demo", "name": "Demo", "version": "1.0.0", "main": "main.ts",
                "capabilities": { "chrome": true },
                "contributes": { "commands": [
                    { "id": "demo.run", "title": "Run" },
                    { "id": "demo.run", "title": "Run again" }
                ] }
            })
            .to_string(),
        )
        .unwrap_or_else(|problems| panic!("a valid manifest: {problems:?}"));
        let all = listed(&manifest);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].title, "Run");
        assert_eq!(resolve(&all, "demo.run"), Resolved::Found(all[0].clone()));
    }

    #[test]
    fn a_shared_id_needs_the_qualified_form() {
        let all = vec![declared("a", "run"), declared("b", "run")];
        assert_eq!(
            resolve(&all, "run"),
            Resolved::Ambiguous(vec!["plugin:a/run".into(), "plugin:b/run".into()])
        );
        assert_eq!(
            resolve(&all, "plugin:b/run"),
            Resolved::Found(declared("b", "run"))
        );
        assert_eq!(resolve(&all, "plugin:c/run"), Resolved::Unknown);
    }
}
