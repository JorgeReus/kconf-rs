use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_yaml::{Mapping, Value};
use std::{fs, io::Write, path::Path};

pub struct Kubeconfig {
    path: std::path::PathBuf,
    data: Value,
}

impl Kubeconfig {
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let data = if path.exists() {
            let contents = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
            let value: Value = serde_yaml::from_slice(&contents)
                .with_context(|| format!("parsing kubeconfig {}", path.display()))?;
            match value {
                Value::Null => Value::Mapping(Mapping::new()),
                Value::Mapping(_) => value,
                _ => bail!(
                    "kubeconfig {} must have a YAML mapping at its root",
                    path.display()
                ),
            }
        } else {
            Value::Mapping(Mapping::new())
        };

        Ok(Self {
            path: path.to_owned(),
            data,
        })
    }

    pub fn save(&self) -> Result<()> {
        if let Some(parent) = self
            .path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)
                .with_context(|| format!("creating config directory {}", parent.display()))?;
        }
        let tmp = self
            .path
            .with_extension(format!("kconf.{}.tmp", std::process::id()));
        let mut file = fs::File::create(&tmp)
            .with_context(|| format!("creating temporary config {}", tmp.display()))?;
        serde_yaml::to_writer(&mut file, &self.data)
            .with_context(|| format!("serializing kubeconfig for {}", self.path.display()))?;
        file.flush()
            .with_context(|| format!("flushing temporary config {}", tmp.display()))?;
        fs::rename(&tmp, &self.path)
            .with_context(|| format!("replacing kubeconfig {}", self.path.display()))?;
        Ok(())
    }

    pub fn current_context(&self) -> Option<&str> {
        get(&self.data, "current-context")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
    }

    pub fn context_names(&self) -> Vec<String> {
        entries(&self.data, "contexts")
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    }

    pub fn add(&mut self, other: &Self, context_name: Option<&str>, force: bool) -> Result<()> {
        for field in ["clusters", "users", "contexts"] {
            let mut target = entries(&self.data, field);
            for (old_name, item) in entries(&other.data, field) {
                let name = if field == "contexts" {
                    context_name.unwrap_or(&old_name).to_owned()
                } else {
                    old_name
                };
                if let Some((_, existing)) =
                    target.iter_mut().find(|(existing, _)| existing == &name)
                {
                    ensure!(force, "{field} '{name}' already exists");
                    *existing = item;
                } else {
                    target.push((name, item));
                }
            }
            set_list(&mut self.data, field, target);
        }
        for key in ["apiVersion", "kind"] {
            if get(&self.data, key).is_none()
                && let Some(value) = get(&other.data, key)
            {
                put(&mut self.data, key, value.clone());
            }
        }
        Ok(())
    }

    pub fn remove_context(&mut self, name: &str) -> Result<()> {
        ensure_context(&self.data, name)?;
        let contexts = entries(&self.data, "contexts")
            .into_iter()
            .filter(|(existing, _)| existing != name)
            .collect();
        set_list(&mut self.data, "contexts", contexts);
        if self.current_context() == Some(name) {
            put(
                &mut self.data,
                "current-context",
                Value::String(String::new()),
            );
        }
        Ok(())
    }

    pub fn switch_context(&mut self, name: &str) -> Result<()> {
        ensure_context(&self.data, name)?;
        put(
            &mut self.data,
            "current-context",
            Value::String(name.to_owned()),
        );
        Ok(())
    }

    pub fn set_namespace(&mut self, context: &str, namespace: &str) -> Result<()> {
        ensure_context(&self.data, context)?;
        let mut list = entries(&self.data, "contexts");
        let item = &mut list
            .iter_mut()
            .find(|(name, _)| name == context)
            .expect("validated context")
            .1;
        let mapping = item
            .as_mapping_mut()
            .ok_or_else(|| anyhow!("invalid context entry '{context}'"))?;
        let context_data = mapping
            .entry(Value::String("context".into()))
            .or_insert_with(|| Value::Mapping(Mapping::new()));
        context_data
            .as_mapping_mut()
            .ok_or_else(|| anyhow!("invalid context data for '{context}'"))?
            .insert(
                Value::String("namespace".into()),
                Value::String(namespace.into()),
            );
        set_list(&mut self.data, "contexts", list);
        Ok(())
    }

    pub fn rename_context(&mut self, old: &str, new: &str) -> Result<()> {
        ensure_context(&self.data, old)?;
        if self.context_names().iter().any(|name| name == new) {
            bail!("context '{new}' already exists");
        }
        let mut list = entries(&self.data, "contexts");
        list.iter_mut()
            .find(|(name, _)| name == old)
            .expect("validated context")
            .0 = new.to_owned();
        set_list(&mut self.data, "contexts", list);
        if self.current_context() == Some(old) {
            put(
                &mut self.data,
                "current-context",
                Value::String(new.to_owned()),
            );
        }
        Ok(())
    }

    pub fn view_context(&self, name: &str) -> Result<Value> {
        ensure_context(&self.data, name)?;
        let context = entries(&self.data, "contexts")
            .into_iter()
            .find(|(existing, _)| existing == name)
            .expect("validated context")
            .1;
        let context_data = get(&context, "context")
            .ok_or_else(|| anyhow!("context '{name}' has no context data"))?;
        let cluster = get(context_data, "cluster")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("context '{name}' has no cluster"))?;
        let user = get(context_data, "user")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("context '{name}' has no user"))?;

        let mut output = Mapping::new();
        for key in ["apiVersion", "kind"] {
            if let Some(value) = get(&self.data, key) {
                output.insert(Value::String(key.into()), value.clone());
            }
        }
        for (field, name) in [("clusters", cluster), ("users", user)] {
            let entry = entries(&self.data, field)
                .into_iter()
                .find(|(existing, _)| existing == name)
                .map(|(_, value)| value)
                .ok_or_else(|| anyhow!("{field} '{name}' not found"))?;
            output.insert(Value::String(field.into()), Value::Sequence(vec![entry]));
        }
        output.insert(
            Value::String("contexts".into()),
            Value::Sequence(vec![context]),
        );
        output.insert(
            Value::String("current-context".into()),
            Value::String(name.into()),
        );
        Ok(Value::Mapping(output))
    }

    pub fn verify(&self) -> Result<()> {
        for (name, context) in entries(&self.data, "contexts") {
            let data = get(&context, "context")
                .ok_or_else(|| anyhow!("context '{name}' has no context data"))?;
            for (field, reference_key) in [("clusters", "cluster"), ("users", "user")] {
                let reference = get(data, reference_key)
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("context '{name}' has no {reference_key}"))?;
                if !entries(&self.data, field)
                    .iter()
                    .any(|(entry_name, _)| entry_name == reference)
                {
                    bail!("context '{name}' references missing {field} '{reference}'");
                }
            }
        }
        Ok(())
    }
}

fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_mapping()?.get(Value::String(key.into()))
}

fn put(value: &mut Value, key: &str, item: Value) {
    value
        .as_mapping_mut()
        .expect("config root is a mapping")
        .insert(Value::String(key.into()), item);
}

fn entries(value: &Value, key: &str) -> Vec<(String, Value)> {
    get(value, key)
        .and_then(Value::as_sequence)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some((get(entry, "name")?.as_str()?.to_owned(), entry.clone())))
        .collect()
}

fn ensure_context(value: &Value, name: &str) -> Result<()> {
    if entries(value, "contexts")
        .iter()
        .any(|(existing, _)| existing == name)
    {
        Ok(())
    } else {
        bail!("context '{name}' not found")
    }
}

fn set_list(value: &mut Value, key: &str, list: Vec<(String, Value)>) {
    let sequence = list
        .into_iter()
        .map(|(name, mut entry)| {
            entry
                .as_mapping_mut()
                .expect("kubeconfig entry is a mapping")
                .insert(Value::String("name".into()), Value::String(name));
            entry
        })
        .collect();
    put(value, key, Value::Sequence(sequence));
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = r#"
apiVersion: v1
kind: Config
current-context: dev
clusters:
- name: cluster
  cluster:
    server: https://127.0.0.1
users:
- name: user
  user:
    token: test-token
contexts:
- name: dev
  context:
    cluster: cluster
    user: user
- name: qa
  context:
    cluster: cluster
    user: user
"#;

    fn config() -> Kubeconfig {
        Kubeconfig {
            path: "unused".into(),
            data: serde_yaml::from_str(FIXTURE).unwrap(),
        }
    }

    #[test]
    fn switch_context_sets_current_context() {
        let mut config = config();

        config.switch_context("qa").unwrap();

        assert_eq!(config.current_context(), Some("qa"));
    }

    #[test]
    fn switch_context_rejects_unknown_context() {
        let mut config = config();

        assert!(config.switch_context("missing").is_err());
        assert_eq!(config.current_context(), Some("dev"));
    }

    #[test]
    fn add_imports_context_with_an_optional_new_name() {
        let mut config = config();
        let incoming = Kubeconfig {
            path: "incoming".into(),
            data: serde_yaml::from_str(
                r#"
apiVersion: v1
kind: Config
clusters:
- name: cluster-2
  cluster:
    server: https://127.0.0.2
users:
- name: user-2
  user:
    token: test-token-2
contexts:
- name: source
  context:
    cluster: cluster-2
    user: user-2
"#,
            )
            .unwrap(),
        };

        config.add(&incoming, Some("development"), false).unwrap();

        assert!(config.context_names().contains(&"development".to_owned()));
        let view = config.view_context("development").unwrap();
        assert_eq!(entries(&view, "clusters")[0].0, "cluster-2");
        assert_eq!(entries(&view, "users")[0].0, "user-2");
    }

    #[test]
    fn add_replaces_duplicate_entries_when_force_is_enabled() {
        let mut config = config();
        let incoming = Kubeconfig {
            path: "incoming".into(),
            data: serde_yaml::from_str(
                r#"
apiVersion: v1
kind: Config
clusters:
- name: cluster
  cluster:
    server: https://127.0.0.2
- name: cluster-2
  cluster:
    server: https://127.0.0.3
users:
- name: user
  user:
    token: replacement-token
- name: user-2
  user:
    token: added-token
contexts:
- name: dev
  context:
    cluster: cluster
    user: user
    namespace: imported
- name: staging
  context:
    cluster: cluster-2
    user: user-2
"#,
            )
            .unwrap(),
        };

        config.add(&incoming, None, true).unwrap();

        let cluster = entries(&config.data, "clusters")
            .into_iter()
            .find(|(name, _)| name == "cluster")
            .unwrap()
            .1;
        assert_eq!(
            get(get(&cluster, "cluster").unwrap(), "server").and_then(Value::as_str),
            Some("https://127.0.0.2")
        );
        let user = entries(&config.data, "users")
            .into_iter()
            .find(|(name, _)| name == "user")
            .unwrap()
            .1;
        assert_eq!(
            get(get(&user, "user").unwrap(), "token").and_then(Value::as_str),
            Some("replacement-token")
        );
        assert!(config.context_names().contains(&"staging".to_owned()));
        assert_eq!(config.current_context(), Some("dev"));
        assert_eq!(
            get(
                get(
                    &entries(&config.data, "contexts")
                        .into_iter()
                        .find(|(name, _)| name == "dev")
                        .unwrap()
                        .1,
                    "context"
                )
                .unwrap(),
                "namespace"
            )
            .and_then(Value::as_str),
            Some("imported")
        );
    }

    #[test]
    fn add_rejects_duplicate_entries_without_force() {
        let mut config = config();
        let incoming = Kubeconfig {
            path: "incoming".into(),
            data: serde_yaml::from_str(
                r#"
clusters:
- name: cluster
  cluster:
    server: https://127.0.0.2
"#,
            )
            .unwrap(),
        };

        let error = config.add(&incoming, None, false).unwrap_err();

        assert!(error.to_string().contains("already exists"));
        assert_eq!(config.current_context(), Some("dev"));
    }

    #[test]
    fn namespace_updates_only_the_selected_context() {
        let mut config = config();

        config.set_namespace("qa", "staging").unwrap();

        let contexts = entries(&config.data, "contexts");
        let qa = &contexts.iter().find(|(name, _)| name == "qa").unwrap().1;
        assert_eq!(
            get(get(qa, "context").unwrap(), "namespace").and_then(Value::as_str),
            Some("staging")
        );
        let dev = &contexts.iter().find(|(name, _)| name == "dev").unwrap().1;
        assert_eq!(get(get(dev, "context").unwrap(), "namespace"), None);
    }

    #[test]
    fn rename_updates_current_context() {
        let mut config = config();

        config.rename_context("dev", "development").unwrap();

        assert_eq!(config.current_context(), Some("development"));
        assert!(config.context_names().contains(&"development".to_owned()));
    }

    #[test]
    fn removing_current_context_clears_it_but_keeps_shared_data() {
        let mut config = config();

        config.remove_context("dev").unwrap();

        assert_eq!(config.current_context(), None);
        assert_eq!(config.context_names(), vec!["qa"]);
        assert_eq!(entries(&config.data, "clusters").len(), 1);
        assert_eq!(entries(&config.data, "users").len(), 1);
    }

    #[test]
    fn view_context_contains_only_its_referenced_entries() {
        let config = config();

        let view = config.view_context("qa").unwrap();

        assert_eq!(
            get(&view, "current-context").and_then(Value::as_str),
            Some("qa")
        );
        assert_eq!(entries(&view, "contexts").len(), 1);
        assert_eq!(entries(&view, "clusters").len(), 1);
        assert_eq!(entries(&view, "users").len(), 1);
    }

    #[test]
    fn verify_rejects_missing_cluster_references() {
        let mut config = config();
        let contexts = entries(&config.data, "contexts")
            .into_iter()
            .map(|(name, mut context)| {
                if name == "dev" {
                    put(
                        context
                            .as_mapping_mut()
                            .unwrap()
                            .get_mut(Value::String("context".into()))
                            .unwrap(),
                        "cluster",
                        Value::String("missing".into()),
                    );
                }
                (name, context)
            })
            .collect();
        set_list(&mut config.data, "contexts", contexts);

        assert!(
            config
                .verify()
                .unwrap_err()
                .to_string()
                .contains("missing clusters 'missing'")
        );
    }
}
